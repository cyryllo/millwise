//! Silnik sterowania: jedno połączenie ze sterownikiem, wysyłanie programu,
//! polecenia ręczne, pauzy na zmianę narzędzia, wstrzymanie i bezpieczny stop.
//! Nie zna gniazd ani okna — dostaje [`Request`], oddaje [`Event`].

use crate::grbl::{self, MachineState, PauseKind, Response, Status, rt};
use crate::link::{self, Link};
use crate::ports;
use crate::proto::*;
use crate::stream::{Origin, Streamer};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Łączenie: po tylu sekundach ciszy wysyłamy reset (płytka, która nie
/// restartuje się po otwarciu portu, przywita się po nim); płytki z ESP32
/// (FluidNC) po resecie startują kilka sekund (konfiguracja, Wi-Fi), więc
/// czekamy długo; w trakcie co sekundę pytamy o stan.
const WELCOME_WAIT: Duration = Duration::from_millis(3000);
const CONNECT_GIVE_UP: Duration = Duration::from_millis(15000);
const CONNECT_POLL: Duration = Duration::from_millis(1000);
/// Dalej cisza po resecie sterownika: restart płytki ESP32 liniami RTS/DTR
/// (jak esptool) — płytka mogła utknąć w trybie programowania albo w resecie.
const ESP_RESET_WAIT: Duration = Duration::from_millis(6000);
/// Najdłuższe hamowanie przed resetem przy „Stop”.
const STOP_BRAKE: Duration = Duration::from_secs(3);
const CONSOLE_KEEP: usize = 500;
const JOB_EMIT: Duration = Duration::from_millis(250);
/// Ruch ciągły staje, gdy okno nie potwierdzi trzymania przycisku przez ten czas.
const JOG_KEEPALIVE: Duration = Duration::from_millis(600);
/// Długość odcinka ruchu ciągłego [s ruchu] i ile odcinków naraz w sterowniku.
const JOG_CHUNK_S: f64 = 0.12;
const JOG_AHEAD: usize = 2;
/// Cofnięcie między szybkim a wolnym pomiarem sondą [mm].
const PROBE_BACKOFF: f64 = 2.0;

struct ContJog {
    dir: [f64; 3],
    feed: f64,
    until: Instant,
}

struct ProbeRun {
    p: ProbeParams,
    /// 1 = szybki pomiar, 2 = wolny.
    step: u8,
    first: f64,
}

struct Connecting {
    port: String,
    baud: u32,
    started: Instant,
    reset_sent: bool,
    last_poll: Instant,
    /// Coś już przyszło z portu (płytka żyje, może jeszcze startować).
    heard: bool,
    /// Płytka ESP32 w trybie programowania została już zrestartowana.
    esp_reset: bool,
}

struct Job {
    name: String,
    lines: Vec<String>,
    next: usize,
    done: usize,
    state: JobState,
    run_started: Option<Instant>,
    elapsed: Duration,
    /// Sprawdzanie w trybie `$C`: błędy zbierane, pauzy pomijane.
    checking: bool,
    check_errors: Vec<(usize, u32)>,
}

impl Job {
    fn info(&self) -> JobInfo {
        let run = self.run_started.map_or(Duration::ZERO, |t| t.elapsed());
        JobInfo {
            name: self.name.clone(),
            total: self.lines.len(),
            sent: self.next,
            done: self.done,
            state: self.state.clone(),
            elapsed_ms: (self.elapsed + run).as_millis() as u64,
        }
    }

    /// Koniec liczenia czasu pracy (stop, alarm, koniec programu).
    fn halt_clock(&mut self) {
        if let Some(t) = self.run_started.take() {
            self.elapsed += t.elapsed();
        }
    }

    /// Opis pauzy: numer narzędzia i komentarz z linii pauzy albo z linii nad nią.
    fn pause_info(&self, idx: usize, kind: PauseKind) -> PauseInfo {
        let reason = match kind {
            PauseKind::Program => PauseReason::Program,
            PauseKind::ToolChange => PauseReason::ToolChange,
        };
        let own = &self.lines[idx];
        let mut tool = grbl::tool_number(&grbl::clean_line(own).unwrap_or_default());
        let mut note = grbl::comment_text(own).unwrap_or_default();
        for back in (idx.saturating_sub(3)..idx).rev() {
            if let Some(c) = grbl::comment_text(&self.lines[back]) {
                if tool.is_none() {
                    tool = grbl::tool_number(&c);
                }
                if note.is_empty() {
                    note = c;
                }
                if tool.is_some() {
                    break;
                }
            }
        }
        PauseInfo { reason, tool, note, line: idx }
    }
}

pub struct Engine {
    link: Option<Box<dyn Link>>,
    conn: ConnState,
    connecting: Option<Connecting>,
    auto_tool_change: bool,
    rx: Vec<u8>,
    streamer: Streamer,
    manual: VecDeque<String>,
    status: Status,
    last_wco: Option<[f64; 3]>,
    /// Kolejne raporty „Idle” po ostatnim `ok` — dopiero dwa znaczą, że maszyna naprawdę stoi.
    idle_reports: u32,
    last_poll: Instant,
    pub poll_interval: Duration,
    job: Option<Job>,
    stop_since: Option<Instant>,
    console: VecDeque<ConsoleLine>,
    out: Vec<Event>,
    job_emitted: Instant,
    cont_jog: Option<ContJog>,
    /// Wysłane, jeszcze niepotwierdzone odcinki ruchu ciągłego.
    jog_inflight: usize,
    probe: Option<ProbeRun>,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

fn num(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_string() }
}

impl Engine {
    pub fn new() -> Self {
        Engine {
            link: None,
            conn: ConnState::Disconnected,
            connecting: None,
            auto_tool_change: false,
            rx: Vec::new(),
            streamer: Streamer::new(grbl::RX_BUFFER),
            manual: VecDeque::new(),
            status: Status::default(),
            last_wco: None,
            idle_reports: 0,
            last_poll: Instant::now(),
            poll_interval: Duration::from_millis(200),
            job: None,
            stop_since: None,
            console: VecDeque::new(),
            out: Vec::new(),
            job_emitted: Instant::now(),
            cont_jog: None,
            jog_inflight: 0,
            probe: None,
        }
    }

    pub fn is_connected(&self) -> bool {
        self.conn.is_connected()
    }

    pub fn has_link(&self) -> bool {
        self.link.is_some()
    }

    /// Program w toku — nie wolno rozłączyć ani zakończyć procesu.
    pub fn job_active(&self) -> bool {
        self.job.as_ref().is_some_and(|j| j.state.is_active())
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    pub fn job_info(&self) -> Option<JobInfo> {
        self.job.as_ref().map(Job::info)
    }

    pub fn conn(&self) -> &ConnState {
        &self.conn
    }

    /// Zdarzenia od ostatniego wywołania.
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.out)
    }

    /// Pełny stan — dla okna, które właśnie się podłączyło.
    pub fn snapshot(&self) -> Vec<Event> {
        let mut v = vec![
            Event::Conn { conn: self.conn.clone() },
            Event::Status { status: self.status.clone() },
        ];
        if let Some(j) = &self.job {
            v.push(Event::JobProgram { name: j.name.clone(), lines: j.lines.clone() });
        }
        v.push(Event::Job { job: self.job_info() });
        v.push(Event::ConsoleHistory { lines: self.console.iter().cloned().collect() });
        v
    }

    fn log(&mut self, kind: LineKind, text: impl Into<String>) {
        let line = ConsoleLine { kind, text: text.into() };
        if self.console.len() >= CONSOLE_KEEP {
            self.console.pop_front();
        }
        self.console.push_back(line.clone());
        self.out.push(Event::Console { line });
    }

    fn emit_conn(&mut self) {
        self.out.push(Event::Conn { conn: self.conn.clone() });
    }

    fn emit_job(&mut self) {
        self.job_emitted = Instant::now();
        self.out.push(Event::Job { job: self.job_info() });
    }

    fn refuse(&mut self, reason: Refusal) {
        self.out.push(Event::Refused { reason });
    }

    fn set_job_state(&mut self, state: JobState) {
        if let Some(j) = &mut self.job {
            if j.state != state {
                j.state = state;
                if !j.state.is_active() || matches!(j.state, JobState::Error { .. }) {
                    // zegar stoi przy błędzie i po zakończeniu; rusza znów przy wznowieniu
                    j.halt_clock();
                }
                self.emit_job();
            }
        }
    }

    fn write(&mut self, data: &[u8]) {
        let Some(link) = self.link.as_mut() else { return };
        if let Err(e) = link.write_bytes(data) {
            self.lost(e.to_string());
        }
    }

    fn lost(&mut self, error: String) {
        let port = match &self.conn {
            ConnState::Connected { port, .. } | ConnState::Connecting { port } => port.clone(),
            _ => String::new(),
        };
        log::warn!("połączenie zerwane: {error}");
        self.forget_motion();
        self.link = None;
        self.connecting = None;
        self.streamer.clear();
        self.manual.clear();
        self.conn = ConnState::Lost { port, error };
        self.emit_conn();
        if self.job_active() {
            self.set_job_state(JobState::Lost);
        }
    }

    /// Bufory sterownika zostały wyczyszczone (reset, alarm, zerwanie): ruch
    /// ciągły i pomiar sondą nie dokończą się same.
    fn forget_motion(&mut self) {
        self.cont_jog = None;
        self.jog_inflight = 0;
        self.finish_probe(ProbeResult::Aborted);
    }

    fn finish_probe(&mut self, result: ProbeResult) {
        if self.probe.take().is_some() {
            self.out.push(Event::ProbeResult { result });
        }
    }

    /// Program w toku i nie stoi na pauzie — ręczne polecenia są zablokowane.
    fn manual_blocked(&self) -> bool {
        self.job.as_ref().is_some_and(|j| j.state.is_active() && !matches!(j.state, JobState::Paused(_)))
    }

    pub fn handle(&mut self, req: Request) {
        match req {
            Request::ListPorts => self.out.push(Event::Ports { ports: ports::list_ports() }),
            Request::Connect { port, baud, auto_tool_change } => self.connect(port, baud, auto_tool_change),
            Request::Disconnect => {
                if self.job_active() {
                    self.refuse(Refusal::Busy);
                } else {
                    self.close();
                }
            }
            Request::Command { line } => {
                if !self.is_connected() {
                    self.refuse(Refusal::NotConnected);
                } else if self.manual_blocked() {
                    self.refuse(Refusal::Busy);
                } else {
                    for l in line.lines().map(str::trim).filter(|l| !l.is_empty()) {
                        self.manual.push_back(l.to_string());
                    }
                }
            }
            Request::Realtime { byte } => {
                if !self.is_connected() {
                    self.refuse(Refusal::NotConnected);
                } else {
                    match byte {
                        rt::SOFT_RESET => self.stop(),
                        rt::FEED_HOLD => self.hold(),
                        rt::CYCLE_START => self.resume(),
                        b => self.write(&[b]),
                    }
                }
            }
            Request::Jog { x, y, z, feed } => {
                if !self.is_connected() {
                    self.refuse(Refusal::NotConnected);
                } else if self.manual_blocked() {
                    self.refuse(Refusal::Busy);
                } else {
                    let mut l = String::from("$J=G91G21");
                    for (a, v) in [('X', x), ('Y', y), ('Z', z)] {
                        if v != 0.0 {
                            l.push_str(&format!("{a}{}", num(v)));
                        }
                    }
                    if l.len() > 9 && feed > 0.0 {
                        l.push_str(&format!("F{}", num(feed)));
                        self.manual.push_back(l);
                    }
                }
            }
            Request::JogContinuous { x, y, z, feed } => {
                let len = (x * x + y * y + z * z).sqrt();
                if !self.is_connected() {
                    self.refuse(Refusal::NotConnected);
                } else if self.manual_blocked() {
                    self.refuse(Refusal::Busy);
                } else if len > 1e-9 && feed > 0.0 {
                    let dir = [x / len, y / len, z / len];
                    let until = Instant::now() + JOG_KEEPALIVE;
                    match &mut self.cont_jog {
                        // to samo żądanie ponowione — przycisk wciąż trzymany
                        Some(j) if j.dir == dir && j.feed == feed => j.until = until,
                        _ => {
                            if self.cont_jog.is_some() {
                                self.jog_cancel();
                            }
                            self.cont_jog = Some(ContJog { dir, feed, until });
                        }
                    }
                }
            }
            Request::JogCancel => self.jog_cancel(),
            Request::ProbeZ(p) => {
                if !self.is_connected() {
                    self.refuse(Refusal::NotConnected);
                } else if self.manual_blocked() {
                    self.refuse(Refusal::Busy);
                } else if !self.status.state.is_idle() || self.probe.is_some() {
                    self.refuse(Refusal::NotIdle);
                } else {
                    if let Some(z) = p.approach {
                        self.manual.push_back(format!("G90G0Z{}", num(z)));
                    }
                    self.manual.push_back(format!("G91G38.2Z-{}F{}", num(p.max_travel), num(p.feed)));
                    self.probe = Some(ProbeRun { p, step: 1, first: 0.0 });
                }
            }
            Request::LoadJob { name, lines } => {
                if self.job_active() {
                    self.refuse(Refusal::Busy);
                } else {
                    self.out.push(Event::JobProgram { name: name.clone(), lines: lines.clone() });
                    self.job = Some(Job {
                        name,
                        lines,
                        next: 0,
                        done: 0,
                        state: JobState::Ready,
                        run_started: None,
                        elapsed: Duration::ZERO,
                        checking: false,
                        check_errors: Vec::new(),
                    });
                    self.emit_job();
                }
            }
            Request::Start { from } => self.start(from, Vec::new(), false),
            Request::StartAt { from, preamble } => self.start(from, preamble, false),
            Request::Check => self.start(0, vec!["$C".into()], true),
            Request::Hold => self.hold(),
            Request::Resume => self.resume(),
            Request::Stop => self.stop(),
            Request::Shutdown => {} // obsługuje serwer
        }
    }

    pub fn jog_cancel(&mut self) {
        self.cont_jog = None;
        self.manual.retain(|l| !l.starts_with("$J="));
        if self.is_connected() {
            self.write(&[rt::JOG_CANCEL]);
        }
    }

    fn connect(&mut self, port: String, baud: u32, auto_tool_change: bool) {
        if self.link.is_some() {
            let cur = match &self.conn {
                ConnState::Connected { port, .. } | ConnState::Connecting { port } => port.clone(),
                _ => String::new(),
            };
            // ta sama maszyna (np. drugie okno albo okno po ponownym starcie) — już połączona
            if cur != port {
                self.refuse(Refusal::AlreadyConnected { port: cur });
            }
            self.emit_conn();
            return;
        }
        if self.job_active() {
            // zerwane połączenie w trakcie pracy — stary program nie wróci sam
            self.set_job_state(JobState::Lost);
        }
        match link::open(&port, baud) {
            Ok(l) => {
                self.link = Some(l);
                self.auto_tool_change = auto_tool_change;
                self.rx.clear();
                self.streamer.clear();
                self.manual.clear();
                self.status = Status::default();
                self.last_wco = None;
                self.conn = ConnState::Connecting { port: port.clone() };
                let now = Instant::now();
                self.connecting = Some(Connecting { port, baud, started: now, reset_sent: false, last_poll: now, heard: false, esp_reset: false });
            }
            Err(error) => self.conn = ConnState::Failed { port, error },
        }
        self.emit_conn();
    }

    fn close(&mut self) {
        self.link = None;
        self.connecting = None;
        self.streamer.clear();
        self.manual.clear();
        self.status = Status::default();
        self.conn = ConnState::Disconnected;
        self.emit_conn();
        if self.job.take().is_some() {
            self.emit_job();
        }
    }

    fn start(&mut self, from: usize, preamble: Vec<String>, checking: bool) {
        if !self.is_connected() {
            return self.refuse(Refusal::NotConnected);
        }
        if self.job.as_ref().is_some_and(|j| j.state.is_active()) {
            return self.refuse(Refusal::Busy);
        }
        if !self.status.state.is_idle() {
            // np. alarm: sterownik odrzuciłby każdą linię
            return self.refuse(Refusal::NotIdle);
        }
        let Some(j) = self.job.as_mut() else { return self.refuse(Refusal::NoJob) };
        j.checking = checking;
        j.check_errors.clear();
        // wstęp idzie przed program (polecenia ręczne mają pierwszeństwo w kolejce)
        self.manual.extend(preamble);
        j.next = from.min(j.lines.len());
        j.done = j.next;
        j.elapsed = Duration::ZERO;
        j.run_started = Some(Instant::now());
        j.state = JobState::Running;
        self.idle_reports = 0;
        self.emit_job();
    }

    fn hold(&mut self) {
        if !self.is_connected() {
            return;
        }
        self.write(&[rt::FEED_HOLD]);
        if self.job.as_ref().is_some_and(|j| j.state == JobState::Running) {
            self.set_job_state(JobState::Holding);
        }
    }

    fn resume(&mut self) {
        if !self.is_connected() {
            return;
        }
        let state = self.job.as_ref().map(|j| j.state.clone());
        match state {
            Some(JobState::Holding) | Some(JobState::Error { .. }) => {
                self.write(&[rt::CYCLE_START]);
                self.restart_clock();
                self.set_job_state(JobState::Running);
            }
            Some(JobState::Paused(_)) => {
                if matches!(self.status.state, MachineState::Hold(_)) {
                    self.write(&[rt::CYCLE_START]);
                }
                self.idle_reports = 0;
                self.set_job_state(JobState::Running);
            }
            _ => {
                if matches!(self.status.state, MachineState::Hold(_) | MachineState::Door(_)) {
                    self.write(&[rt::CYCLE_START]);
                }
            }
        }
    }

    fn restart_clock(&mut self) {
        if let Some(j) = &mut self.job {
            if j.run_started.is_none() {
                j.run_started = Some(Instant::now());
            }
        }
    }

    /// Stop: najpierw wstrzymanie (maszyna hamuje i zachowuje pozycję), potem reset
    /// sterownika — czyści bufory i wyłącza wrzeciono bez alarmu.
    fn stop(&mut self) {
        if !self.is_connected() {
            return;
        }
        let moving = matches!(self.status.state, MachineState::Run | MachineState::Jog | MachineState::Hold(1) | MachineState::Home);
        if moving {
            self.write(&[rt::FEED_HOLD]);
            self.stop_since = Some(Instant::now());
            if self.job_active() {
                self.set_job_state(JobState::Stopping);
            }
        } else {
            self.reset_now();
        }
    }

    fn reset_now(&mut self) {
        self.write(&[rt::SOFT_RESET]);
        self.forget_motion();
        self.streamer.clear();
        self.manual.clear();
        self.stop_since = None;
        if self.job_active() {
            self.set_job_state(JobState::Stopped);
        }
    }

    /// Połączenie uznane: sterownik odpowiedział (powitaniem albo raportem stanu).
    fn connected(&mut self, firmware: Firmware) {
        let Some(c) = self.connecting.take() else { return };
        let ask_version = firmware.version.is_empty();
        self.conn = ConnState::Connected { port: c.port, baud: c.baud, firmware };
        self.emit_conn();
        self.write(&[rt::STATUS]);
        self.last_poll = Instant::now();
        if ask_version {
            self.manual.push_back("$I".into()); // wersja i rodzaj sterownika
        }
    }

    fn handle_line(&mut self, line: &str) {
        if let Some(c) = &mut self.connecting {
            c.heard = true;
            // ESP32 wystartował w trybie programowania (sygnały DTR/RTS przy otwarciu portu)
            if line.contains("waiting for download") && !c.esp_reset {
                c.esp_reset = true;
                c.started = Instant::now();
                if let Some(l) = self.link.as_mut() {
                    l.reset_esp32();
                }
            }
        }
        match grbl::parse_line(line) {
            Response::Ok => {
                self.idle_reports = 0;
                match self.streamer.acked() {
                    Some(Origin::Job(i)) => {
                        if let Some(j) = &mut self.job {
                            j.done = j.done.max(i + 1);
                        }
                    }
                    Some(Origin::Manual) => self.log(LineKind::Received, "ok"),
                    Some(Origin::Jog) => self.jog_inflight = self.jog_inflight.saturating_sub(1),
                    None => {}
                }
            }
            Response::Error(code) => {
                self.idle_reports = 0;
                let origin = self.streamer.acked();
                match origin {
                    Some(Origin::Job(i)) => {
                        let text = self.job.as_ref().map(|j| j.lines[i].trim().to_string()).unwrap_or_default();
                        self.log(LineKind::Error, format!("error:{code}  (linia {}: {text})", i + 1));
                        if let Some(j) = self.job.as_mut().filter(|j| j.checking) {
                            // sprawdzanie: zbieramy błędy, program idzie dalej
                            j.check_errors.push((i, code));
                        } else if self.job.as_ref().is_some_and(|j| matches!(j.state, JobState::Running | JobState::Holding)) {
                            // maszyna staje — dalej tylko po decyzji użytkownika
                            self.write(&[rt::FEED_HOLD]);
                            self.set_job_state(JobState::Error { line: i, code });
                        }
                    }
                    Some(Origin::Jog) => {
                        // np. error:15 — ruch poza polem roboczym (limity programowe)
                        self.jog_inflight = self.jog_inflight.saturating_sub(1);
                        self.cont_jog = None;
                        self.log(LineKind::Error, format!("error:{code}"));
                    }
                    _ => {
                        self.log(LineKind::Error, format!("error:{code}"));
                        if self.probe.is_some() {
                            self.manual.push_back("G90".into());
                            self.finish_probe(ProbeResult::Failed { code });
                        }
                    }
                }
            }
            Response::Alarm(code) => {
                self.log(LineKind::Alarm, format!("ALARM:{code}"));
                if code == 5 {
                    self.finish_probe(ProbeResult::Missed); // sonda nie dotknęła
                }
                self.forget_motion();
                self.streamer.clear();
                self.manual.clear();
                self.stop_since = None;
                if self.job_active() {
                    self.set_job_state(JobState::Alarm { code });
                }
            }
            Response::Status(mut s) => {
                // sterownik odpowiada, choć się nie przywitał (np. już pracował przed otwarciem portu)
                self.connected(Firmware::default());
                s.complete(self.last_wco);
                if s.wco.is_some() {
                    self.last_wco = s.wco;
                }
                let checking = self.job.as_ref().is_some_and(|j| j.checking && j.state.is_active());
                let still = s.state.is_idle() || (checking && s.state == MachineState::Check);
                if still && self.streamer.is_empty() {
                    self.idle_reports += 1;
                } else {
                    self.idle_reports = 0;
                }
                self.status = s.clone();
                self.out.push(Event::Status { status: s });
            }
            Response::Welcome { version, fluidnc } => {
                self.log(LineKind::Received, line.trim());
                let firmware = Firmware { fluidnc, version };
                if self.connecting.is_some() {
                    self.connected(firmware);
                } else {
                    // reset sterownika: bufory puste
                    self.forget_motion();
                    self.streamer.clear();
                    // FluidNC 4 wita się samym „GrblHAL” (bez wersji) — wtedy zostaje to, co dało $I
                    if let ConnState::Connected { firmware: f, .. } = &mut self.conn {
                        if !firmware.version.is_empty() {
                            *f = firmware;
                        }
                    }
                    if self.job.as_ref().is_some_and(|j| matches!(j.state, JobState::Running | JobState::Holding | JobState::Pausing(_))) {
                        // sterownik zresetował się sam (zasilanie, przycisk) — program przerwany
                        self.set_job_state(JobState::Lost);
                    }
                }
            }
            Response::Probe { pos, ok } => {
                self.log(LineKind::Received, line.trim());
                self.out.push(Event::Probe { pos, ok });
                self.probe_step(pos, ok);
            }
            Response::Feedback(f) => {
                self.log(LineKind::Received, line.trim());
                // [VER:3.7.8 FluidNC v3.7.8:] / [VER:1.1h.20190825:] — rodzaj i wersja sterownika
                if let Some(v) = f.strip_prefix("VER:") {
                    let version = v.split([' ', ':']).next().unwrap_or("").to_string();
                    if let ConnState::Connected { firmware, .. } = &mut self.conn {
                        firmware.fluidnc |= v.contains("FluidNC");
                        if firmware.version.is_empty() {
                            firmware.version = version;
                        }
                        self.emit_conn();
                    }
                }
            }
            Response::Msg(_) | Response::Setting(_) | Response::Other(_) => {
                self.log(LineKind::Received, line.trim());
            }
        }
    }

    /// Kolejny krok pomiaru sondą po zgłoszeniu `[PRB:...]`.
    fn probe_step(&mut self, pos: [f64; 3], ok: bool) {
        let Some(run) = &mut self.probe else { return };
        if !ok {
            // G38.2 bez dotknięcia kończy się alarmem 5 — tu tylko wynik
            self.finish_probe(ProbeResult::Missed);
            return;
        }
        if run.step == 1 {
            run.first = pos[2];
            run.step = 2;
            let slow = run.p.slow_feed;
            let back = if run.p.backoff > 0.0 { run.p.backoff } else { PROBE_BACKOFF };
            self.manual.push_back(format!("G0Z{}", num(back)));
            self.manual.push_back(format!("G38.2Z-{}F{}", num(back + 1.0), num(slow)));
            return;
        }
        let run = self.probe.take().unwrap();
        let z = pos[2];
        self.manual.push_back("G90".into());
        // zero z punktu styku zgłoszonego przez sterownik (bez drogi hamowania)
        if let Some(p) = run.p.set_zero {
            self.manual.push_back(format!("G10L2P{p}Z{}", num(z - run.p.plate)));
        }
        if run.p.retract > 0.0 {
            self.manual.push_back(format!("G91G0Z{}", num(run.p.retract)));
            self.manual.push_back("G90".into());
        }
        let result = ProbeResult::Touched { z, spread: (z - run.first).abs(), zero_set: run.p.set_zero.is_some() };
        self.out.push(Event::ProbeResult { result });
    }

    fn stream(&mut self) {
        if self.link.is_none() || !self.is_connected() || self.stop_since.is_some() {
            return;
        }
        while let Some(l) = self.manual.front() {
            if !self.streamer.fits(l.len()) {
                return; // polecenia ręczne mają pierwszeństwo przed programem
            }
            let l = self.manual.pop_front().unwrap();
            self.write(format!("{l}\n").as_bytes());
            self.streamer.sent(l.len(), Origin::Manual);
            self.log(LineKind::Sent, l);
        }
        if let Some((until, dir, feed)) = self.cont_jog.as_ref().map(|j| (j.until, j.dir, j.feed)) {
            if Instant::now() > until {
                // okno przestało potwierdzać trzymanie przycisku — stop
                self.jog_cancel();
            } else {
                let step = (feed / 60.0 * JOG_CHUNK_S).max(0.05);
                while self.jog_inflight < JOG_AHEAD {
                    let mut l = String::from("$J=G91G21");
                    for (a, d) in ['X', 'Y', 'Z'].into_iter().zip(dir) {
                        if d.abs() > 1e-9 {
                            l.push_str(&format!("{a}{}", num(d * step)));
                        }
                    }
                    l.push_str(&format!("F{}", num(feed)));
                    if !self.streamer.fits(l.len()) {
                        break;
                    }
                    self.write(format!("{l}\n").as_bytes());
                    self.streamer.sent(l.len(), Origin::Jog);
                    self.jog_inflight += 1;
                }
            }
        }
        let auto_tc = self.auto_tool_change;
        loop {
            let Some(j) = self.job.as_mut() else { return };
            if !matches!(j.state, JobState::Running | JobState::Holding) || j.next >= j.lines.len() {
                return;
            }
            let idx = j.next;
            let Some(clean) = grbl::clean_line(&j.lines[idx]) else {
                j.next += 1;
                continue;
            };
            if j.checking && grbl::pause_in(&clean, auto_tc).is_some() {
                j.next += 1;
                j.done = j.done.max(idx + 1);
                continue;
            }
            if let Some(kind) = grbl::pause_in(&clean, auto_tc) {
                // linii pauzy nie wysyłamy: maszyna ma stać w stanie Idle,
                // żeby dało się ruszać ręcznie i mierzyć sondą
                let info = j.pause_info(idx, kind);
                j.next += 1;
                j.done = j.done.max(idx + 1);
                self.idle_reports = 0;
                self.set_job_state(JobState::Pausing(info));
                return;
            }
            if !self.streamer.fits(clean.len()) {
                return;
            }
            j.next += 1;
            self.write(format!("{clean}\n").as_bytes());
            self.streamer.sent(clean.len(), Origin::Job(idx));
        }
    }

    /// Przejścia, które zależą od tego, że maszyna naprawdę stanęła.
    fn settle(&mut self) {
        let stopped = self.idle_reports >= 2 && self.streamer.is_empty();
        let Some(j) = &self.job else { return };
        match &j.state {
            JobState::Pausing(info) if stopped => {
                let info = info.clone();
                self.set_job_state(JobState::Paused(info));
            }
            JobState::Running if stopped && j.next >= j.lines.len() => {
                if j.checking {
                    let errors = j.check_errors.clone();
                    self.set_job_state(JobState::Checked { errors });
                    if let Some(j) = &mut self.job {
                        j.checking = false;
                    }
                    // wyjście z trybu sprawdzania (GRBL przy tym się resetuje)
                    self.manual.push_back("$C".into());
                } else {
                    self.set_job_state(JobState::Done);
                }
            }
            _ => {}
        }
    }

    /// Jeden krok pracy: czyta sterownik (czekając najwyżej `wait`), wysyła,
    /// pilnuje czasów. Bez połączenia po prostu czeka.
    pub fn pump(&mut self, wait: Duration) {
        let Some(link) = self.link.as_mut() else {
            std::thread::sleep(wait);
            return;
        };
        let mut buf = [0u8; 1024];
        match link.read_bytes(&mut buf, wait) {
            Ok(n) => self.rx.extend_from_slice(&buf[..n]),
            Err(e) => return self.lost(e.to_string()),
        }
        while let Some(p) = self.rx.iter().position(|&b| b == b'\n') {
            let raw: Vec<u8> = self.rx.drain(..=p).collect();
            let line = String::from_utf8_lossy(&raw);
            let line = line.trim();
            if !line.is_empty() {
                self.handle_line(line);
            }
        }
        if self.link.is_none() {
            return;
        }

        if let Some(c) = &mut self.connecting {
            let t = c.started.elapsed();
            if t > CONNECT_GIVE_UP {
                let port = c.port.clone();
                self.connecting = None;
                self.link = None;
                self.conn = ConnState::Failed { port, error: ConnError::NoResponse };
                self.emit_conn();
                return;
            }
            let poll = c.last_poll.elapsed() >= CONNECT_POLL;
            if poll {
                c.last_poll = Instant::now();
            }
            if t > ESP_RESET_WAIT && !c.heard && !c.esp_reset {
                c.esp_reset = true;
                if let Some(l) = self.link.as_mut() {
                    l.reset_esp32();
                }
                return;
            }
            let reset = t > WELCOME_WAIT && !c.reset_sent && !c.heard;
            if reset {
                // cisza: płytka nie zrestartowała się po otwarciu portu — reset sterownika
                c.reset_sent = true;
            }
            if reset {
                self.write(&[rt::SOFT_RESET]);
            } else if poll {
                self.write(&[rt::STATUS]);
            }
            return;
        }

        if self.last_poll.elapsed() >= self.poll_interval {
            self.last_poll = Instant::now();
            self.write(&[rt::STATUS]);
        }

        if let Some(since) = self.stop_since {
            let halted = matches!(self.status.state, MachineState::Hold(0) | MachineState::Idle | MachineState::Alarm);
            if halted || since.elapsed() > STOP_BRAKE {
                self.reset_now();
            }
        }

        self.stream();
        self.settle();
        if self.job_active() && self.job_emitted.elapsed() >= JOB_EMIT {
            self.emit_job();
        }
    }
}
