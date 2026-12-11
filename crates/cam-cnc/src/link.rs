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

/// Otwiera port (`/dev/ttyUSB0`, `/dev/serial/by-id/...`) albo symulator (`sim:grbl`).
/// Port otwierany jest na wyłączność — drugi program go nie dostanie.
pub fn open(address: &str, baud: u32) -> Result<Box<dyn Link>, ConnError> {
    if address.starts_with("sim:") {
        return crate::sim::SimController::from_address(address)
            .map(|s| Box::new(s) as Box<dyn Link>)
            .ok_or(ConnError::NotFound);
    }
    let timeout = Duration::from_millis(10);
    let port = serialport::new(address, baud).timeout(timeout).open().map_err(|e| conn_error(&e))?;
    Ok(Box::new(SerialLink { port, timeout }))
}
