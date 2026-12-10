//! Strona okna: połączenie z procesem sterującym (uruchamia go, gdy nie działa)
//! i bieżący stan maszyny aktualizowany w tle.

use crate::grbl::Status;
use crate::ports::PortInfo;
use crate::proto::*;
use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// Stan widziany przez okno.
#[derive(Debug, Default, Clone)]
pub struct Snapshot {
    /// Połączenie z procesem sterującym działa.
    pub alive: bool,
    pub sender_version: String,
    pub sender_pid: u32,
    pub conn: ConnState,
    pub status: Status,
    pub job: Option<JobInfo>,
    /// Wczytany w procesie sterującym program (zamrożona kopia).
    pub program: Option<(String, std::sync::Arc<Vec<String>>)>,
    pub console: VecDeque<ConsoleLine>,
    /// Ostatnia lista portów (po [`Request::ListPorts`]).
    pub ports: Option<Vec<PortInfo>>,
    /// Ostatni pomiar sondą: pozycja maszynowa i czy dotknęła.
    pub probe: Option<([f64; 3], bool)>,
    /// Wynik ostatniej procedury pomiaru Z (okno pokazuje go i czyści).
    pub probe_result: Option<ProbeResult>,
    /// Numer ostatniego alarmu (z konsoli), do opisu w oknie.
    pub last_alarm: Option<u32>,
    /// Ostatnia odmowa (okno pokazuje ją i czyści).
    pub refused: Option<Refusal>,
    /// Rośnie przy każdej zmianie.
    pub seq: u64,
}

const CONSOLE_KEEP: usize = 500;

impl Snapshot {
    fn apply(&mut self, ev: Event) {
        self.seq += 1;
        match ev {
            Event::Hello { version, pid } => {
                self.alive = true;
                self.sender_version = version;
                self.sender_pid = pid;
            }
            Event::Ports { ports } => self.ports = Some(ports),
            Event::Conn { conn } => self.conn = conn,
            Event::Status { status } => self.status = status,
            Event::Console { line } => {
                if line.kind == LineKind::Alarm {
                    self.last_alarm = line.text.strip_prefix("ALARM:").and_then(|c| c.trim().parse().ok());
                }
                if self.console.len() >= CONSOLE_KEEP {
                    self.console.pop_front();
                }
                self.console.push_back(line);
            }
            Event::ConsoleHistory { lines } => self.console = lines.into(),
            Event::Job { job } => self.job = job,
            Event::JobProgram { name, lines } => self.program = Some((name, std::sync::Arc::new(lines))),
            Event::Probe { pos, ok } => self.probe = Some((pos, ok)),
            Event::ProbeResult { result } => self.probe_result = Some(result),
            Event::Refused { reason } => self.refused = Some(reason),
            Event::Bye => self.alive = false,
        }
    }
}

pub struct Client {
    writer: Mutex<UnixStream>,
    state: Arc<Mutex<Snapshot>>,
}

/// Program do uruchomienia procesu sterującego: plik AppImage (ma własny,
/// niezależny od okna katalog) albo bieżący program.
pub fn sender_exe() -> Option<PathBuf> {
    std::env::var_os("APPIMAGE").map(PathBuf::from).or_else(|| std::env::current_exe().ok())
}

impl Client {
    /// Łączy się z działającym procesem sterującym. `notify` jest wołane w tle
    /// po każdej zmianie stanu (np. odświeżenie okna).
    pub fn connect(path: &Path, notify: impl Fn() + Send + 'static) -> io::Result<Client> {
        let stream = UnixStream::connect(path)?;
        let reader = stream.try_clone()?;
        let state = Arc::new(Mutex::new(Snapshot::default()));
        let st = state.clone();
        std::thread::Builder::new().name("millwise-sender-client".into()).spawn(move || {
            for line in BufReader::new(reader).lines() {
                let Ok(line) = line else { break };
                match serde_json::from_str::<Event>(&line) {
                    Ok(ev) => {
                        st.lock().unwrap().apply(ev);
                        notify();
                    }
                    Err(e) => log::warn!("nieznany komunikat procesu sterującego: {e}"),
                }
            }
            let mut s = st.lock().unwrap();
            s.alive = false;
            s.seq += 1;
            drop(s);
            notify();
        })?;
        Ok(Client { writer: Mutex::new(stream), state })
    }

    /// Łączy się, a gdy proces sterujący nie działa — uruchamia `exe --sender`
    /// (w osobnej grupie procesów, żeby przeżył zamknięcie okna i terminala).
    pub fn connect_or_spawn(path: &Path, exe: &Path, notify: impl Fn() + Send + Clone + 'static) -> io::Result<Client> {
        if let Ok(c) = Client::connect(path, notify.clone()) {
            return Ok(c);
        }
        let log = path.with_extension("log");
        let stderr = std::fs::File::create(&log).map(Stdio::from).unwrap_or_else(|_| Stdio::null());
        let mut child = Command::new(exe)
            .arg("--sender")
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr)
            .process_group(0)
            .spawn()?;
        // odbiera kod wyjścia, żeby po procesie nie został zombie
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        let mut last = io::Error::other("proces sterujący nie odpowiada");
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(30));
            match Client::connect(path, notify.clone()) {
                Ok(c) => return Ok(c),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    pub fn send(&self, req: &Request) -> io::Result<()> {
        let mut s = serde_json::to_string(req).map_err(io::Error::other)?;
        s.push('\n');
        self.writer.lock().unwrap().write_all(s.as_bytes())
    }

    /// Bieżący stan (krótko trzymać — wątek w tle czeka na tę blokadę).
    pub fn state(&self) -> MutexGuard<'_, Snapshot> {
        self.state.lock().unwrap()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // wątek czytający trzyma kopię gniazda — bez tego proces sterujący
        // nie zauważyłby, że okno odeszło
        if let Ok(s) = self.writer.lock() {
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
    }
}
