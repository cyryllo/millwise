//! Symulowany sterownik GRBL 1.1 / FluidNC — do testów i do pokazu bez maszyny.
//!
//! Zachowuje się jak prawdziwy w tym, co ważne dla wysyłania: bufor odbiorczy
//! liczony w bajtach, `ok` po przyjęciu linii do planera (16 ruchów), ruch trwa
//! naprawdę (z mnożnikiem czasu), wstrzymanie, reset, alarm po starcie z
//! bazowaniem, ruch ręczny `$J=`, sonda `G38.2`, zero `G10 L20`, pauza `M0`.

use crate::grbl::MachineState;
use crate::link::Link;
use std::collections::VecDeque;
use std::io;
use std::time::{Duration, Instant};

const PLANNER: usize = 15;
const RX: usize = 128;
/// Domyślne pole robocze (bazowanie w prawym tylnym górnym rogu: 0,0,0, jak w GRBL).
const TRAVEL: [f64; 3] = [600.0, 400.0, 80.0];
/// Domyślna wysokość płytki sondy w układzie maszyny (bez `travel=` / `plate=` w adresie).
const PLATE_Z: f64 = -32.417;
const RAPID: f64 = 5000.0;

#[derive(Debug, Clone)]
struct Motion {
    start: [f64; 3],
    target: [f64; 3],
    feed: f64,
    rapid: bool,
    jog: bool,
    /// Sonda: po dojechaniu zgłoś wynik.
    probe: Option<bool>,
    /// Przejechana droga [mm].
    done: f64,
}

impl Motion {
    fn length(&self) -> f64 {
        let d = [self.target[0] - self.start[0], self.target[1] - self.start[1], self.target[2] - self.start[2]];
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    }
    fn pos_at(&self, frac: f64) -> [f64; 3] {
        let f = frac.clamp(0.0, 1.0);
        [0, 1, 2].map(|i| self.start[i] + (self.target[i] - self.start[i]) * f)
    }
}

pub struct SimController {
    fluidnc: bool,
    /// Mnożnik czasu (1 = prawdziwa prędkość).
    speed: f64,
    out: VecDeque<u8>,
    partial: Vec<u8>,
    /// Linie w buforze: treść bez spacji i ile bajtów zajmują.
    lines: VecDeque<(String, usize)>,
    rx_bytes: usize,
    planner: VecDeque<Motion>,
    current: Option<Motion>,
    mpos: [f64; 3],
    wco: [f64; 3],
    absolute: bool,
    motion_mode: u8,
    feed: f64,
    rpm: f64,
    spindle: bool,
    coolant: [bool; 2],
    alarm: bool,
    homed: bool,
    hold: bool,
    /// Pauza M0 — czeka na `~`.
    program_pause: bool,
    check: bool,
    ov: [u32; 3],
    last: Instant,
    /// Czy sterownik wita się po starcie i resecie (`quiet=1` — nie).
    banner: bool,
    /// FluidNC 4 (`v4=1`): wita się samym „GrblHAL”, wersja tylko w `$I`.
    v4: bool,
    /// Start płytki trwa do tej chwili (`boot=ms`): do tego czasu cisza i nic nie przyjmuje.
    boot_until: Option<Instant>,
    /// Pole robocze w układzie maszyny: najmniejsze i największe położenie osi.
    /// Punkt bazowania to 0; pole biegnie od niego w stronę przeciwnego narożnika
    /// (`travel=X,Y,Z&home=fl` — jak FluidNC bazujący w lewym przednim rogu: X, Y od 0 w górę).
    lo: [f64; 3],
    hi: [f64; 3],
    /// Góra płytki sondy w układzie maszyny: płytka leży na materiale
    /// (góra materiału = zero Z przedmiotu po włączeniu, 50 mm pod górą osi Z).
    plate_z: f64,
}

fn fmt3(v: [f64; 3]) -> String {
    format!("{:.3},{:.3},{:.3}", v[0], v[1], v[2])
}

impl SimController {
    /// `fluidnc` wybiera powitanie i obsługę M6; `speed` przyspiesza ruch (testy).
    pub fn new(fluidnc: bool, speed: f64) -> Self {
        let mut s = SimController {
            fluidnc,
            speed: speed.max(0.01),
            out: VecDeque::new(),
            partial: Vec::new(),
            lines: VecDeque::new(),
            rx_bytes: 0,
            planner: VecDeque::new(),
            current: None,
            mpos: [0.0; 3],
            wco: [0.0; 3],
            absolute: true,
            motion_mode: 0,
            feed: 0.0,
            rpm: 0.0,
            spindle: false,
            coolant: [false; 2],
            alarm: true, // bazowanie włączone: po starcie trzeba $H albo $X
            homed: false,
            hold: false,
            program_pause: false,
            check: false,
            ov: [100, 100, 100],
            last: Instant::now(),
            banner: true,
            v4: false,
            boot_until: None,
            lo: [-TRAVEL[0], -TRAVEL[1], -TRAVEL[2]],
            hi: [0.0; 3],
            plate_z: PLATE_Z,
        };
        s.place();
        s.welcome();
        s
    }

    /// Położenie po włączeniu (5 mm od lewego przedniego dolnego narożnika pola, Z 5 mm
    /// pod górą) i zero przedmiotu 100 mm od lewego przedniego narożnika, Z 50 mm pod górą.
    fn place(&mut self) {
        let (lo, hi) = (self.lo, self.hi);
        self.mpos = [lo[0] + 5.0, lo[1] + 5.0, hi[2] - 5.0];
        self.wco = [lo[0] + 100.0, lo[1] + 100.0, hi[2] - 50.0];
    }

    /// Pole robocze `travel` [mm] z bazowaniem w narożniku `home` (fl, fr, bl, br;
    /// l = lewy, r = prawy, f = przód, b = tył); Z zawsze bazuje u góry.
    fn set_travel(&mut self, travel: [f64; 3], home: &str) {
        let left = home.contains('l');
        let front = home.contains('f');
        let t = travel.map(|v| v.max(1.0));
        let span = |from_min: bool, t: f64| if from_min { (0.0, t) } else { (-t, 0.0) };
        let ((x0, x1), (y0, y1)) = (span(left, t[0]), span(front, t[1]));
        self.lo = [x0, y0, -t[2]];
        self.hi = [x1, y1, 0.0];
        self.place();
    }

    /// Adres `sim:grbl` / `sim:fluidnc`, opcjonalnie `?speed=50&unlocked=1`
    /// (`unlocked` — start bez alarmu, jak maszyna bez bazowania) i
    /// `travel=600,400,80&home=fl` (pole robocze i narożnik bazowania maszyny),
    /// `plate=20` (płytka sondy tej grubości leży na materiale).
    pub fn from_address(addr: &str) -> Option<Self> {
        let rest = addr.strip_prefix("sim:")?;
        let (kind, query) = rest.split_once('?').unwrap_or((rest, ""));
        let fluidnc = match kind {
            "grbl" => false,
            "fluidnc" => true,
            _ => return None,
        };
        let speed = query
            .split('&')
            .find_map(|kv| kv.strip_prefix("speed="))
            .and_then(|v| v.parse().ok())
            .unwrap_or(1.0);
        let mut s = SimController::new(fluidnc, speed);
        let opt = |k: &str| query.split('&').find_map(|kv| kv.strip_prefix(k).and_then(|v| v.strip_prefix('=')));
        if opt("unlocked") == Some("1") {
            s.alarm = false;
        }
        if opt("quiet") == Some("1") {
            s.banner = false;
        }
        if opt("v4") == Some("1") {
            s.v4 = true;
        }
        if let Some(t) = opt("travel") {
            let v: Vec<f64> = t.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            if v.len() == 3 {
                s.set_travel([v[0], v[1], v[2]], opt("home").unwrap_or("br"));
                s.plate_z = s.wco[2] + 20.0;
            }
        }
        // płytka sondy o tej grubości na materiale (góra materiału = zero Z po włączeniu)
        if let Some(t) = opt("plate").and_then(|v| v.parse::<f64>().ok()) {
            s.plate_z = s.wco[2] + t.max(0.0);
        }
        s.out.clear();
        match opt("boot").and_then(|v| v.parse::<u64>().ok()) {
            // płytka startuje (np. ESP32 z Wi-Fi): powitanie dopiero po tym czasie
            Some(ms) => s.boot_until = Some(Instant::now() + Duration::from_millis(ms)),
            None => s.welcome(),
        }
        Some(s)
    }

    fn say(&mut self, s: &str) {
        self.out.extend(s.as_bytes());
        self.out.extend(b"\r\n");
    }

    /// Płytka jeszcze startuje (cisza); po starcie wita się.
    fn booting(&mut self) -> bool {
        match self.boot_until {
            Some(t) if Instant::now() < t => true,
            Some(_) => {
                self.boot_until = None;
                self.last = Instant::now();
                self.welcome();
                false
            }
            None => false,
        }
    }

    fn welcome(&mut self) {
        if !self.banner {
            return;
        }
        if self.fluidnc && self.v4 {
            // jak FluidNC 4.1 po restarcie i po Ctrl-X
            self.say("[MSG:RST]");
            self.say("GrblHAL");
        } else if self.fluidnc {
            self.say("Grbl 3.9.4 [FluidNC v3.9.4 '$' for help]");
        } else {
            self.say("\r\nGrbl 1.1h ['$' for help]");
        }
        if self.alarm {
            self.say("[MSG:'$H'|'$X' to unlock]");
        }
    }

    fn state(&self) -> MachineState {
        if self.alarm {
            MachineState::Alarm
        } else if self.check {
            MachineState::Check
        } else if self.hold || self.program_pause {
            MachineState::Hold(0)
        } else if let Some(m) = &self.current {
            if m.jog { MachineState::Jog } else { MachineState::Run }
        } else {
            MachineState::Idle
        }
    }

    fn cur_pos(&self) -> [f64; 3] {
        match &self.current {
            Some(m) => {
                let len = m.length();
                if len <= 0.0 { m.target } else { m.pos_at(m.done / len) }
            }
            None => self.mpos,
        }
    }

    fn status_report(&mut self) {
        let st = match self.state() {
            MachineState::Hold(n) => format!("Hold:{n}"),
            s => format!("{s:?}"),
        };
        let pos = self.cur_pos();
        let feed = self.current.as_ref().filter(|_| !self.hold).map_or(0.0, |m| m.feed);
        let rpm = if self.spindle { self.rpm } else { 0.0 };
        let mut acc = String::new();
        if self.spindle {
            acc.push('S');
        }
        if self.coolant[1] {
            acc.push('F');
        }
        if self.coolant[0] {
            acc.push('M');
        }
        let mut r = format!(
            "<{st}|MPos:{}|Bf:{},{}|FS:{:.0},{:.0}|WCO:{}|Ov:{},{},{}",
            fmt3(pos),
            PLANNER - self.planner.len(),
            RX - self.rx_bytes,
            feed,
            rpm,
            fmt3(self.wco),
            self.ov[0],
            self.ov[1],
            self.ov[2]
        );
        if !acc.is_empty() {
            r.push_str(&format!("|A:{acc}"));
        }
        r.push('>');
        self.say(&r);
    }

    fn soft_reset(&mut self) {
        let moving = self.current.is_some() && !self.hold;
        self.lines.clear();
        self.partial.clear();
        self.rx_bytes = 0;
        if let Some(m) = &self.current {
            let p = if self.hold { self.cur_pos() } else { m.target };
            self.mpos = p;
        }
        self.current = None;
        self.planner.clear();
        self.hold = false;
        self.program_pause = false;
        self.spindle = false;
        self.coolant = [false; 2];
        self.check = false;
        self.ov = [100, 100, 100];
        if moving {
            // reset w ruchu: pozycja niepewna
            self.alarm = true;
            self.homed = false;
            self.say("ALARM:3");
        }
        self.welcome();
    }

    fn realtime(&mut self, b: u8) -> bool {
        use crate::grbl::rt;
        match b {
            rt::STATUS => self.status_report(),
            rt::FEED_HOLD => {
                if self.current.is_some() || !self.planner.is_empty() {
                    self.hold = true;
                }
            }
            rt::CYCLE_START => {
                self.hold = false;
                self.program_pause = false;
            }
            rt::SOFT_RESET => self.soft_reset(),
            rt::JOG_CANCEL => {
                if self.current.as_ref().is_some_and(|m| m.jog) {
                    self.mpos = self.cur_pos();
                    self.current = None;
                }
                self.planner.retain(|m| !m.jog);
            }
            rt::FEED_100 => self.ov[0] = 100,
            rt::FEED_PLUS_10 => self.ov[0] = (self.ov[0] + 10).min(200),
            rt::FEED_MINUS_10 => self.ov[0] = self.ov[0].saturating_sub(10).max(10),
            rt::RAPID_100 => self.ov[1] = 100,
            rt::RAPID_50 => self.ov[1] = 50,
            rt::RAPID_25 => self.ov[1] = 25,
            rt::SPINDLE_100 => self.ov[2] = 100,
            rt::SPINDLE_PLUS_10 => self.ov[2] = (self.ov[2] + 10).min(200),
            rt::SPINDLE_MINUS_10 => self.ov[2] = self.ov[2].saturating_sub(10).max(10),
            _ => return false,
        }
        true
    }

    /// Ostatnia pozycja, do której dojdzie maszyna po wykonaniu planera.
    fn planned_end(&self) -> [f64; 3] {
        self.planner.back().map(|m| m.target).or(self.current.as_ref().map(|m| m.target)).unwrap_or(self.mpos)
    }

    fn in_travel(&self, p: [f64; 3]) -> bool {
        (0..3).all(|i| p[i] <= self.hi[i] + 1e-6 && p[i] >= self.lo[i] - 1e-6)
    }

    /// Słowa G-code: (litera, wartość).
    fn words(line: &str) -> Result<Vec<(char, f64)>, u32> {
        let b: Vec<char> = line.chars().collect();
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            let c = b[i];
            if !c.is_ascii_alphabetic() {
                return Err(1); // spodziewana litera
            }
            let mut j = i + 1;
            while j < b.len() && (b[j].is_ascii_digit() || b[j] == '.' || b[j] == '-' || b[j] == '+') {
                j += 1;
            }
            let num: String = b[i + 1..j].iter().collect();
            let v = num.parse::<f64>().map_err(|_| 2u32)?;
            out.push((c, v));
            i = j;
        }
        Ok(out)
    }

    fn is_sync(line: &str) -> bool {
        // linie bez ruchu, które GRBL wykonuje po zakończeniu ruchów z planera
        line.starts_with('$') || line.contains("G10") || line.contains("G38") || {
            let w = Self::words(line).unwrap_or_default();
            w.iter().any(|&(c, _)| c == 'M') && !w.iter().any(|&(c, _)| matches!(c, 'X' | 'Y' | 'Z'))
        }
    }

    /// Wykonuje jedną linię. `Ok(())` = `ok`, `Err(n)` = `error:n`.
    fn execute(&mut self, line: &str) -> Result<(), u32> {
        if let Some(cmd) = line.strip_prefix('$') {
            return self.system(cmd);
        }
        if self.alarm {
            return Err(9);
        }
        let words = Self::words(line)?;
        let mut target = self.planned_end();
        let mut has_axis = false;
        let mut machine = false;
        let mut g10 = false;
        let mut probe = false;
        let mut mode = self.motion_mode;
        let mut p_word = None;
        let mut l_word = None;
        for &(c, v) in &words {
            match (c, v) {
                ('G', g) if g == 53.0 => machine = true,
                ('G', g) if g == 10.0 => g10 = true,
                ('G', g) if (38.15..38.25).contains(&g) => probe = true,
                ('G', g) if g == 90.0 => self.absolute = true,
                ('G', g) if g == 91.0 => self.absolute = false,
                ('G', g) if g <= 3.0 => mode = g as u8,
                ('G', g) if [4.0, 17.0, 18.0, 19.0, 20.0, 21.0, 40.0, 49.0, 54.0, 55.0, 80.0, 94.0].contains(&g) => {}
                ('G', _) => return Err(20),
                ('M', m) if m == 0.0 || m == 1.0 => self.program_pause = true,
                ('M', m) if m == 2.0 || m == 30.0 => {
                    self.spindle = false;
                    self.coolant = [false; 2];
                }
                ('M', m) if m == 3.0 || m == 4.0 => self.spindle = true,
                ('M', m) if m == 5.0 => self.spindle = false,
                ('M', m) if m == 6.0 && self.fluidnc => {}
                ('M', m) if m == 7.0 => self.coolant[0] = true,
                ('M', m) if m == 8.0 => self.coolant[1] = true,
                ('M', m) if m == 9.0 => self.coolant = [false; 2],
                ('M', _) => return Err(20),
                ('F', f) => self.feed = f,
                ('S', s) => self.rpm = s,
                ('T', _) | ('N', _) => {}
                ('L', l) => l_word = Some(l),
                ('P', p) => p_word = Some(p),
                ('I' | 'J' | 'R', _) => {}
                ('X' | 'Y' | 'Z', _) => has_axis = true,
                _ => return Err(20),
            }
        }
        let axes: Vec<(usize, f64)> = words
            .iter()
            .filter_map(|&(c, v)| match c {
                'X' => Some((0, v)),
                'Y' => Some((1, v)),
                'Z' => Some((2, v)),
                _ => None,
            })
            .collect();
        if g10 {
            // G10 L20 P1 X.. — bieżące miejsce ma mieć X..; G10 L2 P1 X.. — przesunięcie wprost
            let _ = p_word;
            let pos = self.mpos;
            for (i, v) in axes {
                self.wco[i] = if l_word == Some(2.0) { v } else { pos[i] - v };
            }
            return Ok(());
        }
        if !has_axis {
            self.motion_mode = mode;
            return Ok(());
        }
        for (i, v) in axes {
            target[i] = if machine {
                v
            } else if self.absolute {
                v + self.wco[i]
            } else {
                target[i] + v
            };
        }
        self.motion_mode = mode;
        if self.check {
            return Ok(());
        }
        if self.homed && !self.in_travel(target) {
            self.alarm = true;
            self.say("ALARM:2");
            self.planner.clear();
            return Ok(());
        }
        let start = self.planned_end();
        if probe {
            if self.feed <= 0.0 {
                return Err(22);
            }
            let hit = target[2] <= self.plate_z;
            let end = if hit { [target[0], target[1], self.plate_z] } else { target };
            self.planner.push_back(Motion { start, target: end, feed: self.feed, rapid: false, jog: false, probe: Some(hit), done: 0.0 });
            return Ok(());
        }
        let rapid = mode == 0;
        if !rapid && self.feed <= 0.0 {
            return Err(22);
        }
        let feed = if rapid { RAPID } else { self.feed };
        self.planner.push_back(Motion { start, target, feed, rapid, jog: false, probe: None, done: 0.0 });
        Ok(())
    }

    fn system(&mut self, cmd: &str) -> Result<(), u32> {
        match cmd {
            "" => {
                self.say("[HLP:$$ $# $G $I $N $x=val $Nx=line $J=line $SLP $C $X $H ~ ! ? ctrl-x]");
                Ok(())
            }
            "X" => {
                if self.alarm {
                    self.alarm = false;
                    self.say("[MSG:Caution: Unlocked]");
                }
                Ok(())
            }
            "H" => {
                // bazowanie: Z w górę, potem X i Y do 0,0
                let start = self.mpos;
                let up = [start[0], start[1], 0.0];
                self.planner.push_back(Motion { start, target: up, feed: 1000.0, rapid: false, jog: false, probe: None, done: 0.0 });
                self.planner.push_back(Motion { start: up, target: [0.0, 0.0, 0.0], feed: 3000.0, rapid: false, jog: false, probe: None, done: 0.0 });
                self.alarm = false;
                self.homed = true;
                Ok(())
            }
            "I" => {
                if self.fluidnc {
                    self.say(if self.v4 { "[VER:4.1 FluidNC v4.1.1 (esp32-noradio) :]" } else { "[VER:3.9.4 FluidNC v3.9.4:]" });
                    self.say("[OPT:PHS]");
                } else {
                    self.say("[VER:1.1h.20190825:]");
                    self.say("[OPT:V,15,128]");
                }
                Ok(())
            }
            "G" => {
                let mut s = format!(
                    "[GC:G{} G54 G17 G21 G{} G94 M{} M9 T0 F{:.0} S{:.0}]",
                    self.motion_mode,
                    if self.absolute { 90 } else { 91 },
                    if self.spindle { 3 } else { 5 },
                    self.feed,
                    self.rpm
                );
                s = s.replace("  ", " ");
                self.say(&s);
                Ok(())
            }
            "#" => {
                let w = self.wco;
                self.say(&format!("[G54:{}]", fmt3(w)));
                self.say("[G28:0.000,0.000,0.000]");
                self.say(&format!("[PRB:0.000,0.000,{:.3}:0]", self.plate_z));
                Ok(())
            }
            "$" => {
                for s in ["$0=10", "$1=25", "$10=1", "$22=1", "$23=3", "$110=5000.000", "$111=5000.000", "$112=1000.000"] {
                    self.say(s);
                }
                for i in 0..3 {
                    self.say(&format!("$13{i}={:.3}", self.hi[i] - self.lo[i]));
                }
                Ok(())
            }
            "C" => {
                if self.check {
                    self.say("[MSG:Disabled]");
                    self.soft_reset();
                } else {
                    self.check = true;
                    self.say("[MSG:Enabled]");
                }
                Ok(())
            }
            _ => {
                if let Some(j) = cmd.strip_prefix("J=") {
                    return self.jog(j);
                }
                if cmd.contains('=') {
                    return Ok(()); // zapis ustawienia — przyjmujemy bez zmian
                }
                Err(3)
            }
        }
    }

    fn jog(&mut self, line: &str) -> Result<(), u32> {
        if self.alarm {
            return Err(9);
        }
        let words = Self::words(line)?;
        let mut incremental = !self.absolute;
        let mut machine = false;
        let mut feed = None;
        let mut target = self.planned_end();
        let mut axes = Vec::new();
        for &(c, v) in &words {
            match c {
                'G' if v == 91.0 => incremental = true,
                'G' if v == 90.0 => incremental = false,
                'G' if v == 53.0 => machine = true,
                'G' if v == 21.0 => {}
                'F' => feed = Some(v),
                'X' => axes.push((0, v)),
                'Y' => axes.push((1, v)),
                'Z' => axes.push((2, v)),
                _ => return Err(16),
            }
        }
        let feed = feed.ok_or(16u32)?;
        for (i, v) in axes {
            target[i] = if incremental { target[i] + v } else if machine { v } else { v + self.wco[i] };
        }
        if self.homed && !self.in_travel(target) {
            return Err(15);
        }
        let start = self.planned_end();
        self.planner.push_back(Motion { start, target, feed, rapid: false, jog: true, probe: None, done: 0.0 });
        Ok(())
    }

    /// Upływ czasu: ruch i pobieranie linii z bufora.
    fn tick(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f64() * self.speed;
        self.last = now;
        if !self.hold && !self.alarm {
            let mut budget = dt;
            loop {
                if self.current.is_none() {
                    if self.program_pause {
                        break;
                    }
                    self.current = self.planner.pop_front();
                }
                let Some(m) = self.current.as_mut() else { break };
                let ov = if m.rapid { self.ov[1] } else { self.ov[0] } as f64 / 100.0;
                let mm_per_s = (m.feed * if m.jog { 1.0 } else { ov } / 60.0).max(1e-6);
                let left = (m.length() - m.done).max(0.0) / mm_per_s;
                if budget >= left {
                    budget -= left;
                    let m = self.current.take().unwrap();
                    self.mpos = m.target;
                    if let Some(hit) = m.probe {
                        let p = m.target;
                        self.say(&format!("[PRB:{}:{}]", fmt3(p), if hit { 1 } else { 0 }));
                        if !hit {
                            self.alarm = true;
                            self.say("ALARM:5");
                            self.planner.clear();
                        }
                    }
                } else {
                    m.done += budget * mm_per_s;
                    break;
                }
            }
        }
        // linie z bufora do planera
        while let Some((line, bytes)) = self.lines.front().cloned() {
            let idle = self.current.is_none() && self.planner.is_empty() && !self.program_pause;
            if Self::is_sync(&line) && !idle && !line.starts_with("$J=") {
                break;
            }
            if self.planner.len() >= PLANNER {
                break;
            }
            self.lines.pop_front();
            self.rx_bytes -= bytes;
            match self.execute(&line) {
                Ok(()) => self.say("ok"),
                Err(e) => self.say(&format!("error:{e}")),
            }
        }
    }
}

impl Link for SimController {
    fn write_bytes(&mut self, data: &[u8]) -> io::Result<()> {
        if self.booting() {
            return Ok(()); // w trakcie startu płytka nic nie przyjmuje
        }
        self.tick();
        for &b in data {
            if self.realtime(b) {
                continue;
            }
            match b {
                b'\n' => {
                    let raw = self.partial.len();
                    // jak GRBL: spacje się nie liczą, litery bez względu na wielkość
                    let line: String = String::from_utf8_lossy(&self.partial)
                        .chars()
                        .filter(|c| !c.is_whitespace())
                        .map(|c| c.to_ascii_uppercase())
                        .collect();
                    self.partial.clear();
                    if line.is_empty() {
                        continue;
                    }
                    // w buforze sterownika siedzi cała linia, ze spacjami
                    if self.rx_bytes + raw + 1 > RX {
                        // prawdziwy GRBL zgubiłby znaki — w testach to błąd wysyłającego
                        return Err(io::Error::other("przepełniony bufor odbiorczy sterownika"));
                    }
                    self.rx_bytes += raw + 1;
                    self.lines.push_back((line, raw + 1));
                }
                b'\r' => {}
                _ => self.partial.push(b),
            }
        }
        self.tick();
        Ok(())
    }

    fn read_bytes(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<usize> {
        let deadline = Instant::now() + timeout;
        loop {
            if self.booting() {
                std::thread::sleep(timeout.min(Duration::from_millis(5)));
                return Ok(0);
            }
            self.tick();
            if !self.out.is_empty() {
                let n = buf.len().min(self.out.len());
                for (i, b) in self.out.drain(..n).enumerate() {
                    buf[i] = b;
                }
                return Ok(n);
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(0);
            }
            std::thread::sleep((deadline - now).min(Duration::from_millis(2)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn travel_and_home_corner_come_from_the_address() {
        // domyślnie jak GRBL: baza z prawej z tyłu, pole na minusie
        let s = SimController::from_address("sim:grbl").unwrap();
        assert!(s.in_travel([-590.0, -390.0, -70.0]) && !s.in_travel([10.0, 10.0, -5.0]));
        // FluidNC bazujący w lewym przednim rogu: X, Y od 0 w górę, Z od 0 w dół
        let s = SimController::from_address("sim:fluidnc?unlocked=1&travel=495,300,90&home=fl").unwrap();
        assert_eq!((s.lo, s.hi), ([0.0, 0.0, -90.0], [495.0, 300.0, 0.0]));
        assert!(s.in_travel([20.0, 20.0, -5.0]) && !s.in_travel([-1.0, 20.0, -5.0]) && !s.in_travel([20.0, 20.0, 5.0]));
        assert!(s.in_travel(s.mpos), "start w polu: {:?}", s.mpos);
        // prawy przedni: X na minusie, Y na plusie
        let s = SimController::from_address("sim:grbl?travel=300,180,45&home=fr").unwrap();
        assert_eq!((s.lo, s.hi), ([-300.0, 0.0, -45.0], [0.0, 180.0, 0.0]));
        // płytka 15 mm na materiale: góra materiału = zero Z po włączeniu
        let s = SimController::from_address("sim:fluidnc?travel=495,300,90&home=fl&plate=15").unwrap();
        assert_eq!((s.wco[2], s.plate_z), (-50.0, -35.0));
    }
}
