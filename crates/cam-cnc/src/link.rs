//! Połączenie ze sterownikiem: port szeregowy USB albo symulator.

use crate::proto::ConnError;
use std::io::{self, Read, Write};
use std::time::Duration;

pub trait Link: Send {
    fn write_bytes(&mut self, data: &[u8]) -> io::Result<()>;
    /// Czyta to, co przyszło, czekając najwyżej `timeout`. `Ok(0)` = nic nie przyszło.
    fn read_bytes(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<usize>;
    /// Restart płytki ESP32 do zwykłej pracy (jak esptool: RTS = reset, DTR = GPIO0).
    fn reset_esp32(&mut self) {}
}

pub struct SerialLink {
    port: Box<dyn serialport::SerialPort>,
    timeout: Duration,
}

impl Link for SerialLink {
    fn write_bytes(&mut self, data: &[u8]) -> io::Result<()> {
        self.port.write_all(data)?;
        self.port.flush()
    }

    fn reset_esp32(&mut self) {
        let _ = self.port.write_data_terminal_ready(false);
        let _ = self.port.write_request_to_send(true);
        std::thread::sleep(Duration::from_millis(100));
        let _ = self.port.write_request_to_send(false);
    }

    fn read_bytes(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<usize> {
        if timeout != self.timeout {
            self.port.set_timeout(timeout).map_err(io::Error::from)?;
            self.timeout = timeout;
        }
        match self.port.read(buf) {
            Ok(0) => Err(io::Error::new(io::ErrorKind::BrokenPipe, "port zamknięty")),
            Ok(n) => Ok(n),
            Err(e) if e.kind() == io::ErrorKind::TimedOut || e.kind() == io::ErrorKind::WouldBlock => Ok(0),
            Err(e) => Err(e),
        }
    }
}

fn conn_error(e: &serialport::Error) -> ConnError {
    use serialport::ErrorKind as K;
    match e.kind() {
        K::NoDevice => ConnError::NotFound,
        K::Io(io::ErrorKind::NotFound) => ConnError::NotFound,
        K::Io(io::ErrorKind::PermissionDenied) => ConnError::NoAccess,
        _ => {
            let d = e.description.to_lowercase();
            if d.contains("permission") {
                ConnError::NoAccess
            } else if d.contains("busy") || d.contains("resource") {
                ConnError::Busy
            } else if d.contains("no such") || d.contains("not found") {
                ConnError::NotFound
            } else {
                ConnError::Io(e.description.clone())
            }
        }
    }
}

/// Inny proces, który ma ten plik urządzenia otwarty: nazwa programu.
/// Widać tylko procesy tego samego użytkownika — i to wystarcza (programy
/// do sterowania maszyną, np. gSender, uruchamia ten sam użytkownik).
pub fn port_user(device: &std::path::Path) -> Option<String> {
    // testy z wirtualnym portem (socat trzyma jego drugą stronę)
    if std::env::var_os("MILLWISE_IGNORE_PORT_USERS").is_some() {
        return None;
    }
    let target = std::fs::canonicalize(device).ok()?;
    let me = std::process::id().to_string();
    for entry in std::fs::read_dir("/proc").ok()?.flatten() {
        let pid = entry.file_name().to_string_lossy().into_owned();
        if !pid.bytes().all(|b| b.is_ascii_digit()) || pid == me {
            continue;
        }
        let Ok(fds) = std::fs::read_dir(entry.path().join("fd")) else { continue };
        for fd in fds.flatten() {
            if std::fs::read_link(fd.path()).is_ok_and(|l| l == target) {
                let name = std::fs::read_to_string(entry.path().join("comm")).unwrap_or_default();
                return Some(format!("{} (pid {pid})", name.trim()));
            }
        }
    }
    None
}

/// Co zrobić z liniami DTR i RTS po otwarciu portu (diagnostyka porównuje sposoby).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lines {
    /// Jak pyserial (Kerfly, Vintyl, gSender): DTR i RTS włączone, bufor wejściowy pusty.
    Pyserial,
    /// Bez zmian — tak, jak zostawi je jądro.
    Leave,
    /// Obie wyłączone (płytki ESP32: zwykła praca bez resetu).
    Off,
}

/// Otwiera prawdziwy port z wybranym ustawieniem linii DTR/RTS.
pub fn open_serial(address: &str, baud: u32, lines: Lines) -> Result<Box<dyn Link>, ConnError> {
    let timeout = Duration::from_millis(10);
    let mut port = serialport::new(address, baud).timeout(timeout).open().map_err(|e| conn_error(&e))?;
    match lines {
        Lines::Pyserial => {
            let _ = port.write_data_terminal_ready(true);
            let _ = port.write_request_to_send(true);
            let _ = port.clear(serialport::ClearBuffer::Input);
        }
        Lines::Leave => {}
        Lines::Off => {
            let _ = port.write_data_terminal_ready(false);
            let _ = port.write_request_to_send(false);
        }
    }
    Ok(Box::new(SerialLink { port, timeout }))
}

/// Otwiera port (`/dev/ttyUSB0`, `/dev/serial/by-id/...`) albo symulator (`sim:grbl`).
/// Port otwierany jest na wyłączność — drugi program go nie dostanie.
pub fn open(address: &str, baud: u32) -> Result<Box<dyn Link>, ConnError> {
    if address.starts_with("sim:") {
        return crate::sim::SimController::from_address(address)
            .map(|s| Box::new(s) as Box<dyn Link>)
            .ok_or(ConnError::NotFound);
    }
    // inny program z otwartym portem (np. pyserial bez blokady) zabierałby odpowiedzi sterownika
    if let Some(user) = port_user(std::path::Path::new(address)) {
        return Err(ConnError::InUse(user));
    }
    // jak pyserial (gSender, Vintyl i inne programy, które łączą się z tymi płytkami):
    // DTR i RTS jawnie włączone (biblioteka zostawia je, jak ustawi jądro)
    open_serial(address, baud, Lines::Pyserial)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_another_program_that_holds_the_device_open() {
        let path = std::env::temp_dir().join(format!("millwise-port-user-{}", std::process::id()));
        std::fs::write(&path, b"x").unwrap();
        assert_eq!(port_user(&path), None);
        // inny proces trzyma plik otwarty (jak program sterujący z otwartym portem)
        let mut child = std::process::Command::new("sleep").arg("5").stdin(std::fs::File::open(&path).unwrap()).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(100));
        let found = port_user(&path);
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_file(&path);
        assert!(found.as_deref().is_some_and(|f| f.starts_with("sleep")), "{found:?}");
    }
}
