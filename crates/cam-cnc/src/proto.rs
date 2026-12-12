//! Komunikaty między oknem Millwise a procesem sterującym (JSON, jedna linia
//! na komunikat, przez gniazdo uniksowe).

use crate::grbl::Status;
use crate::ports::PortInfo;
use serde::{Deserialize, Serialize};

/// Okno → proces sterujący.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Request {
    ListPorts,
    /// `auto_tool_change`: maszyna sama zmienia narzędzie (M6 idzie do sterownika);
    /// inaczej M6 i M0 zatrzymują program na ręczną zmianę.
    Connect { port: String, baud: u32, auto_tool_change: bool },
    Disconnect,
    /// Linia z konsoli albo polecenie ręczne (zero, bazowanie, sonda...).
    Command { line: String },
    /// Bajt czasu rzeczywistego (korekty, raport stanu). Reset działa jak `Stop`.
    Realtime { byte: u8 },
    /// Ruch ręczny o podany odcinek [mm] z posuwem [mm/min].
    Jog { x: f64, y: f64, z: f64, feed: f64 },
    /// Ruch ciągły w kierunku (x, y, z ∈ −1…1), dopóki okno ponawia to żądanie
    /// (co ~150 ms). Bez ponowienia przez 0,6 s ruch staje sam.
    JogContinuous { x: f64, y: f64, z: f64, feed: f64 },
    /// Zatrzymaj ruch ręczny (także ciągły).
    JogCancel,
    /// Pomiar Z sondą (płytką): szybki, cofnięcie, wolny; opcjonalnie zero Z.
    ProbeZ(ProbeParams),
    /// Zamrożona kopia programu do wykonania.
    LoadJob { name: String, lines: Vec<String> },
    /// Start od linii (0 = od początku).
    Start { from: usize },
    /// Start od linii z wstępem, który odtwarza stan maszyny sprzed niej
    /// (zob. [`crate::gcode::resume_preamble`]).
    StartAt { from: usize, preamble: Vec<String> },
    /// Sprawdź wczytany program w sterowniku bez ruchu (`$C`).
    Check,
    Hold,
    /// Wznów po wstrzymaniu, po pauzie (zmiana narzędzia) albo po błędzie.
    Resume,
    Stop,
    /// Zakończ proces sterujący (odmówi, gdy program pracuje).
    Shutdown,
}

/// Proces sterujący → okno.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Event {
    Hello { version: String, pid: u32 },
    Ports { ports: Vec<PortInfo> },
    Conn { conn: ConnState },
    Status { status: Status },
    Console { line: ConsoleLine },
    /// Ostatnie linie konsoli — dla okna, które właśnie się podłączyło.
    ConsoleHistory { lines: Vec<ConsoleLine> },
    Job { job: Option<JobInfo> },
    /// Treść wczytanego programu (po wczytaniu i dla okna, które się podłącza).
    JobProgram { name: String, lines: Vec<String> },
    Probe { pos: [f64; 3], ok: bool },
    /// Wynik procedury [`Request::ProbeZ`].
    ProbeResult { result: ProbeResult },
    Refused { reason: Refusal },
    /// Proces sterujący kończy pracę.
    Bye,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub enum ConnState {
    #[default]
    Disconnected,
    Connecting { port: String },
    Connected { port: String, baud: u32, firmware: Firmware },
    Failed { port: String, error: ConnError },
    /// Połączenie zerwane (np. wyjęty kabel).
    Lost { port: String, error: String },
}

impl ConnState {
    pub fn is_connected(&self) -> bool {
        matches!(self, ConnState::Connected { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Firmware {
    pub fluidnc: bool,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ConnError {
    /// Brak uprawnień (grupa dialout).
    NoAccess,
    NotFound,
    /// Port zajęty przez inny program.
    Busy,
    /// Port ma otwarty inny program (nazwa procesu, np. „vintyl”) — czytałby
    /// odpowiedzi sterownika zamiast nas.
    InUse(String),
    /// Port otwarty, ale sterownik nie odpowiada.
    NoResponse,
    Io(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineKind {
    /// Wysłane do sterownika.
    Sent,
    Received,
    Error,
    Alarm,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConsoleLine {
    pub kind: LineKind,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PauseReason {
    /// `M0` / `M1` w programie — u Millwise to ręczna zmiana narzędzia.
    Program,
    /// `M6` na maszynie bez automatycznej zmiany narzędzia.
    ToolChange,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PauseInfo {
    pub reason: PauseReason,
    /// Numer narzędzia z linii lub komentarza nad nią.
    pub tool: Option<u32>,
    /// Komentarz przy pauzie, np. "Zmien narzedzie na T2: Frez 3 mm".
    pub note: String,
    /// Linia programu z pauzą (od 0).
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum JobState {
    /// Wczytany, nie uruchomiony.
    Ready,
    Running,
    /// Wstrzymany przyciskiem (feed hold).
    Holding,
    /// Pauza z programu — czeka, aż maszyna wykona wysłane linie.
    Pausing(PauseInfo),
    /// Pauza z programu — maszyna stoi, można ruszać ręcznie, mierzyć sondą.
    Paused(PauseInfo),
    /// Zatrzymywanie: hamowanie przed resetem sterownika.
    Stopping,
    Stopped,
    Done,
    /// Sterownik odrzucił linię programu (maszyna wstrzymana).
    Error { line: usize, code: u32 },
    Alarm { code: u32 },
    /// Zerwane połączenie w trakcie pracy.
    Lost,
    /// Koniec sprawdzania programu (`$C`): linie odrzucone przez sterownik i kody błędów.
    Checked { errors: Vec<(usize, u32)> },
}

impl JobState {
    /// Program jest w toku — nie wolno rozłączyć ani zmienić maszyny.
    pub fn is_active(&self) -> bool {
        matches!(
            self,
            JobState::Running | JobState::Holding | JobState::Pausing(_) | JobState::Paused(_) | JobState::Stopping | JobState::Error { .. }
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobInfo {
    pub name: String,
    pub total: usize,
    /// Wysłane linie (następna do wysłania).
    pub sent: usize,
    /// Linie potwierdzone przez sterownik (w planerze lub wykonane).
    pub done: usize,
    pub state: JobState,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProbeParams {
    /// Najdalszy zjazd w dół [mm]; dalej pomiar kończy się błędem.
    pub max_travel: f64,
    /// Posuw szybkiego i wolnego (dokładnego) pomiaru [mm/min].
    pub feed: f64,
    pub slow_feed: f64,
    /// Grubość płytki [mm].
    pub plate: f64,
    /// Ustaw zero Z na powierzchni pod płytką w układzie P (1 = G54…); `None` = tylko zmierz.
    pub set_zero: Option<u8>,
    /// Odjazd w górę po pomiarze [mm].
    pub retract: f64,
    /// Cofnięcie przed drugim, dokładnym pomiarem [mm].
    #[serde(default = "default_backoff")]
    pub backoff: f64,
    /// Szybki dojazd (G0) przed pomiarem do tego Z w układzie przedmiotu; `None` = od razu szukaj.
    #[serde(default)]
    pub approach: Option<f64>,
}

fn default_backoff() -> f64 {
    2.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ProbeResult {
    /// Z maszynowe dotknięcia płytki (wolny pomiar) i różnica między pomiarami [mm].
    Touched { z: f64, spread: f64, zero_set: bool },
    /// Sonda nie dotknęła płytki na całej drodze.
    Missed,
    /// Sterownik odrzucił polecenie (np. sonda zwarta przed startem).
    Failed { code: u32 },
    /// Przerwane (alarm, stop, zerwane połączenie).
    Aborted,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Refusal {
    NotConnected,
    /// Program pracuje — polecenie niedozwolone.
    Busy,
    AlreadyConnected { port: String },
    NoJob,
    /// Maszyna nie stoi (ruch, wstrzymanie, alarm) — polecenie wymaga stanu Idle.
    NotIdle,
}
