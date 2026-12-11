//! Protokół GRBL 1.1 / FluidNC: odpowiedzi sterownika, raport stanu,
//! polecenia czasu rzeczywistego i przygotowanie linii programu do wysłania.

use serde::{Deserialize, Serialize};

/// Bufor odbiorczy sterownika [bajty]. GRBL ma 128 (FluidNC więcej) — wysyłamy
/// najwyżej tyle, z zapasem jednego bajtu.
pub const RX_BUFFER: usize = 127;

/// Polecenia czasu rzeczywistego (pojedyncze bajty, poza kolejką linii).
pub mod rt {
    pub const STATUS: u8 = b'?';
    pub const FEED_HOLD: u8 = b'!';
    pub const CYCLE_START: u8 = b'~';
    pub const SOFT_RESET: u8 = 0x18;
    pub const JOG_CANCEL: u8 = 0x85;
    pub const FEED_100: u8 = 0x90;
    pub const FEED_PLUS_10: u8 = 0x91;
    pub const FEED_MINUS_10: u8 = 0x92;
    pub const RAPID_100: u8 = 0x95;
    pub const RAPID_50: u8 = 0x96;
    pub const RAPID_25: u8 = 0x97;
    pub const SPINDLE_100: u8 = 0x99;
    pub const SPINDLE_PLUS_10: u8 = 0x9A;
    pub const SPINDLE_MINUS_10: u8 = 0x9B;
}

/// Stan maszyny z raportu `<...>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MachineState {
    #[default]
    Unknown,
    Idle,
    Run,
    /// Wstrzymanie: 0 = zatrzymana, 1 = jeszcze hamuje.
    Hold(u8),
    Jog,
    Alarm,
    Door(u8),
    Check,
    Home,
    Sleep,
    /// FluidNC: zmiana narzędzia.
    Tool,
}

impl MachineState {
    pub fn parse(s: &str) -> MachineState {
        let (name, sub) = match s.split_once(':') {
            Some((n, v)) => (n, v.parse().unwrap_or(0)),
            None => (s, 0),
        };
        match name {
            "Idle" => MachineState::Idle,
            "Run" => MachineState::Run,
            "Hold" => MachineState::Hold(sub),
            "Jog" => MachineState::Jog,
            "Alarm" => MachineState::Alarm,
            "Door" => MachineState::Door(sub),
            "Check" => MachineState::Check,
            "Home" => MachineState::Home,
            "Sleep" => MachineState::Sleep,
            "Tool" => MachineState::Tool,
            _ => MachineState::Unknown,
        }
    }

    /// Maszyna stoi i przyjmie ruch ręczny albo polecenie.
    pub fn is_idle(self) -> bool {
        matches!(self, MachineState::Idle)
    }
}

/// Raport stanu (`?`). Pola, których sterownik nie przysłał, zostają `None`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub state: MachineState,
    /// Pozycja maszynowa X, Y, Z [mm].
    pub mpos: Option<[f64; 3]>,
    /// Pozycja względem zera przedmiotu X, Y, Z [mm].
    pub wpos: Option<[f64; 3]>,
    /// Przesunięcie układu przedmiotu (WCO = MPos − WPos).
    pub wco: Option<[f64; 3]>,
    /// Bieżący posuw [mm/min] i obroty [obr/min].
    pub feed: f64,
    pub rpm: f64,
    /// Korekty: posuw, ruchy szybkie, obroty [%].
    pub ov: Option<[u32; 3]>,
    /// Aktywne wejścia (`Pn:`), np. "XZP".
    pub pins: String,
    /// Wolne miejsce: bloki planera, bajty bufora (`Bf:`).
    pub buf: Option<[u32; 2]>,
    /// Wyjścia (`A:`): S/C = wrzeciono, F = chłodziwo, M = mgła.
    pub acc: String,
}

impl Status {
    /// Uzupełnia brakującą pozycję z ostatniego znanego WCO.
    pub fn complete(&mut self, last_wco: Option<[f64; 3]>) {
        if self.wco.is_none() {
            self.wco = last_wco;
        }
        if let Some(w) = self.wco {
            match (self.mpos, self.wpos) {
                (Some(m), None) => self.wpos = Some([m[0] - w[0], m[1] - w[1], m[2] - w[2]]),
                (None, Some(p)) => self.mpos = Some([p[0] + w[0], p[1] + w[1], p[2] + w[2]]),
                _ => {}
            }
        }
    }
}

/// Jedna linia przysłana przez sterownik.
#[derive(Debug, Clone, PartialEq)]
pub enum Response {
    Ok,
    Error(u32),
    Alarm(u32),
    Status(Status),
    /// Powitanie po starcie albo resecie.
    Welcome { version: String, fluidnc: bool },
    /// `[MSG:...]`
    Msg(String),
    /// Wynik sondy `[PRB:x,y,z:1]`.
    Probe { pos: [f64; 3], ok: bool },
    /// Pozostałe `[...]` (np. `[GC:...]`, `[VER:...]`, `[G54:...]`).
    Feedback(String),
    /// Ustawienie `$x=...`.
    Setting(String),
    Other(String),
}

fn parse_xyz(s: &str) -> Option<[f64; 3]> {
    let mut it = s.split(',').map(|v| v.trim().parse::<f64>());
    let x = it.next()?.ok()?;
    let y = it.next()?.ok()?;
    let z = it.next()?.ok()?;
    Some([x, y, z])
}

fn parse_status(body: &str) -> Status {
    let mut st = Status::default();
    let mut fields = body.split('|');
    st.state = MachineState::parse(fields.next().unwrap_or(""));
    for f in fields {
        let Some((k, v)) = f.split_once(':') else { continue };
        match k {
            "MPos" => st.mpos = parse_xyz(v),
            "WPos" => st.wpos = parse_xyz(v),
            "WCO" => st.wco = parse_xyz(v),
            "FS" => {
                let mut it = v.split(',');
                st.feed = it.next().and_then(|x| x.parse().ok()).unwrap_or(0.0);
                st.rpm = it.next().and_then(|x| x.parse().ok()).unwrap_or(0.0);
            }
            "F" => st.feed = v.parse().unwrap_or(0.0),
            "Ov" => {
                let v: Vec<u32> = v.split(',').filter_map(|x| x.parse().ok()).collect();
                if v.len() >= 3 {
                    st.ov = Some([v[0], v[1], v[2]]);
                }
            }
            "Bf" => {
                let v: Vec<u32> = v.split(',').filter_map(|x| x.parse().ok()).collect();
                if v.len() >= 2 {
                    st.buf = Some([v[0], v[1]]);
                }
            }
            "Pn" => st.pins = v.to_string(),
            "A" => st.acc = v.to_string(),
            _ => {}
        }
    }
    st
}

/// Rozpoznaje linię odpowiedzi (bez końca linii).
pub fn parse_line(line: &str) -> Response {
    let l = line.trim();
    if l == "ok" {
        return Response::Ok;
    }
    if let Some(c) = l.strip_prefix("error:") {
        return Response::Error(c.trim().parse().unwrap_or(0));
    }
    if let Some(c) = l.strip_prefix("ALARM:") {
        return Response::Alarm(c.trim().parse().unwrap_or(0));
    }
    if let Some(b) = l.strip_prefix('<').and_then(|b| b.strip_suffix('>')) {
        return Response::Status(parse_status(b));
    }
    // jak Kerfly i Vintyl: każda linia zaczynająca się od „Grbl” (FluidNC: „Grbl 3.x [FluidNC …]”)
    if l.starts_with("Grbl") {
        let version = l.split_whitespace().nth(1).unwrap_or("").to_string();
        return Response::Welcome { version, fluidnc: l.contains("FluidNC") };
    }
    if let Some(b) = l.strip_prefix('[').and_then(|b| b.strip_suffix(']')) {
        if let Some(m) = b.strip_prefix("MSG:") {
            return Response::Msg(m.trim().to_string());
        }
        if let Some(p) = b.strip_prefix("PRB:") {
            let (xyz, ok) = p.rsplit_once(':').unwrap_or((p, "0"));
            if let Some(pos) = parse_xyz(xyz) {
                return Response::Probe { pos, ok: ok.trim() == "1" };
            }
        }
        return Response::Feedback(b.to_string());
    }
    if l.starts_with('$') && l.contains('=') {
        return Response::Setting(l.to_string());
    }
    Response::Other(l.to_string())
}

/// Linia programu przygotowana do wysłania: bez komentarzy i spacji, wielkimi literami.
/// `None` = nic do wysłania (pusta linia, sam komentarz, `%`).
pub fn clean_line(line: &str) -> Option<String> {
    let mut out = String::with_capacity(line.len());
    let mut in_paren = false;
    for c in line.chars() {
        match c {
            '(' => in_paren = true,
            ')' if in_paren => in_paren = false,
            ';' if !in_paren => break,
            _ if in_paren => {}
            c if c.is_whitespace() => {}
            c => out.push(c.to_ascii_uppercase()),
        }
    }
    if out.is_empty() || out == "%" { None } else { Some(out) }
}

/// Treść komentarza w linii (do opisu zmiany narzędzia).
pub fn comment_text(line: &str) -> Option<String> {
    if let (Some(a), Some(b)) = (line.find('('), line.rfind(')')) {
        if b > a {
            return Some(line[a + 1..b].trim().to_string());
        }
    }
    line.split_once(';').map(|(_, c)| c.trim().to_string()).filter(|c| !c.is_empty())
}

/// Numer narzędzia `T<n>` w tekście (linii lub komentarzu).
pub fn tool_number(text: &str) -> Option<u32> {
    let b = text.as_bytes();
    for i in 0..b.len() {
        if (b[i] == b'T' || b[i] == b't') && (i == 0 || !b[i - 1].is_ascii_alphanumeric()) {
            let digits: String = text[i + 1..].chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = digits.parse() {
                return Some(n);
            }
        }
    }
    None
}

/// Rodzaj pauzy wymuszonej przez linię programu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseKind {
    /// `M0` / `M1` — pauza programu (u Millwise: ręczna zmiana narzędzia).
    Program,
    /// `M6` na sterowniku bez automatycznej zmiany narzędzia.
    ToolChange,
}

/// Czy oczyszczona linia zawiera dane słowo M (np. 0 dla M0/M00).
fn has_m(clean: &str, code: u32) -> bool {
    let b = clean.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'M' {
            let digits: String = clean[i + 1..].chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
            if digits.parse::<f64>().ok().is_some_and(|v| v == code as f64) {
                return true;
            }
            i += 1 + digits.len();
        } else {
            i += 1;
        }
    }
    false
}

/// Pauza zapisana w oczyszczonej linii. `M6` zatrzymuje tylko, gdy maszyna nie ma
/// automatycznej zmiany narzędzia (`auto_tool_change == false`).
pub fn pause_in(clean: &str, auto_tool_change: bool) -> Option<PauseKind> {
    if has_m(clean, 0) || has_m(clean, 1) {
        Some(PauseKind::Program)
    } else if !auto_tool_change && has_m(clean, 6) {
        Some(PauseKind::ToolChange)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_grbl() {
        let r = parse_line("<Run|MPos:-287.500,-160.000,-12.300|FS:1200,18000|WCO:-300.000,-200.000,-17.300>");
        let Response::Status(mut s) = r else { panic!() };
        assert_eq!(s.state, MachineState::Run);
        assert_eq!(s.feed, 1200.0);
        assert_eq!(s.rpm, 18000.0);
        s.complete(None);
        let w = s.wpos.unwrap();
        assert!((w[0] - 12.5).abs() < 1e-9 && (w[1] - 40.0).abs() < 1e-9 && (w[2] - 5.0).abs() < 1e-9);
    }

    #[test]
    fn status_hold_and_wpos() {
        let Response::Status(mut s) = parse_line("<Hold:1|WPos:1,2,3|Bf:15,128|Ov:100,50,110|Pn:XP|A:SF>") else { panic!() };
        assert_eq!(s.state, MachineState::Hold(1));
        assert_eq!(s.buf, Some([15, 128]));
        assert_eq!(s.ov, Some([100, 50, 110]));
        assert_eq!(s.pins, "XP");
        s.complete(Some([10.0, 10.0, 10.0]));
        assert_eq!(s.mpos, Some([11.0, 12.0, 13.0]));
    }

    #[test]
    fn responses() {
        assert_eq!(parse_line("ok"), Response::Ok);
        assert_eq!(parse_line("error:20"), Response::Error(20));
        assert_eq!(parse_line("ALARM:1"), Response::Alarm(1));
        assert_eq!(parse_line("Grbl 1.1h ['$' for help]"), Response::Welcome { version: "1.1h".into(), fluidnc: false });
        assert_eq!(
            parse_line("Grbl 3.9.4 [FluidNC v3.9.4 (wifi) '$' for help]"),
            Response::Welcome { version: "3.9.4".into(), fluidnc: true }
        );
        assert!(matches!(parse_line("GrblHAL 1.1f ['$' or '$HELP' for help]"), Response::Welcome { .. }));
        assert!(matches!(parse_line("Grbl v3.9 [FluidNC v3.9.4 (noradio) '$' for help]"), Response::Welcome { fluidnc: true, .. }));
        assert_eq!(parse_line("[MSG:'$H'|'$X' to unlock]"), Response::Msg("'$H'|'$X' to unlock".into()));
        assert_eq!(parse_line("[PRB:0.000,0.000,-32.417:1]"), Response::Probe { pos: [0.0, 0.0, -32.417], ok: true });
        assert_eq!(parse_line("$110=2000.000"), Response::Setting("$110=2000.000".into()));
    }

    #[test]
    fn cleaning() {
        assert_eq!(clean_line("N10 g1 x1.5 (komentarz) y2 ; reszta").as_deref(), Some("N10G1X1.5Y2"));
        assert_eq!(clean_line("(Millwise - test)"), None);
        assert_eq!(clean_line("%"), None);
        assert_eq!(clean_line("   "), None);
        assert_eq!(comment_text("(Zmien narzedzie na T2: Frez 3 mm)").as_deref(), Some("Zmien narzedzie na T2: Frez 3 mm"));
        assert_eq!(tool_number("Zmien narzedzie na T2: Frez"), Some(2));
        assert_eq!(tool_number("T12 M6"), Some(12));
        assert_eq!(tool_number("Frez płaski"), None);
    }

    #[test]
    fn pauses() {
        assert_eq!(pause_in("M0", false), Some(PauseKind::Program));
        assert_eq!(pause_in("N12M00", false), Some(PauseKind::Program));
        assert_eq!(pause_in("M01", true), Some(PauseKind::Program));
        assert_eq!(pause_in("T2M6", false), Some(PauseKind::ToolChange));
        assert_eq!(pause_in("T2M6", true), None);
        assert_eq!(pause_in("M3S18000", false), None);
        assert_eq!(pause_in("M30", false), None);
        assert_eq!(pause_in("G0X10", false), None);
    }
}
