//! Diagnostyka połączenia z prawdziwą płytką: raport tekstowy do pliku.
//!
//! Sprawdza system (użytkownik, grupa dialout, usługi zabierające porty),
//! porty USB, potem rozmawia z płytką kilkoma sposobami (różne ustawienia
//! linii DTR/RTS) i zapisuje z czasem każdy bajt, który przyszedł; na końcu
//! łączy się tak jak Millwise. Wysyła tylko `?` (stan), Ctrl-X (reset
//! sterownika) i `$I` (wersja) — maszyna się nie rusza.
//!
//! `millwise --diagnose [port] [prędkość]` albo przycisk w zakładce Sterowanie.

use crate::engine::Engine;
use crate::link::{self, Lines};
use crate::ports;
use crate::proto::{ConnState, Event, Request};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Data i czas lokalny: (do nazwy pliku, do treści).
fn local_time() -> (String, String) {
    // SAFETY: time i localtime_r na zmiennych lokalnych
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        libc::localtime_r(&t, &mut tm);
    }
    let (y, mo, d, h, mi, s) = (tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec);
    (format!("{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}"), format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}"))
}

/// Plik raportu w katalogu domowym.
pub fn default_report_path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    home.join(format!("millwise-diagnostyka-{}.txt", local_time().0))
}

fn read_trim(p: &str) -> String {
    std::fs::read_to_string(p).map(|s| s.trim().to_string()).unwrap_or_else(|_| "?".into())
}

fn os_name() -> String {
    std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|t| t.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_string())))
        .unwrap_or_else(|| "?".into())
}

fn command(cmd: &str, args: &[&str]) -> String {
    std::process::Command::new(cmd)
        .args(args)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|e| format!("({cmd}: {e})"))
}

/// Procesy o podanych nazwach, które działają (np. brltty, ModemManager).
fn running(names: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir("/proc") else { return out };
    for e in rd.flatten() {
        let pid = e.file_name().to_string_lossy().into_owned();
        if !pid.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let comm = std::fs::read_to_string(e.path().join("comm")).unwrap_or_default();
        let comm = comm.trim();
        if names.iter().any(|n| comm.eq_ignore_ascii_case(n)) {
            out.push(format!("{comm} (pid {pid})"));
        }
    }
    out
}

fn show(bytes: &[u8]) -> String {
    let mut s = String::new();
    for &b in bytes {
        match b {
            b'\n' => s.push_str("\\n"),
            b'\r' => s.push_str("\\r"),
            0x20..=0x7e => s.push(b as char),
            _ => {
                let _ = write!(s, "\\x{b:02x}");
            }
        }
    }
    s
}

/// Rozmowa z płytką jednym sposobem: co sekundę `?`, po 3 s ciszy Ctrl-X,
/// po pierwszej odpowiedzi `$I`. Zwraca (czy coś przyszło, czy było powitanie lub stan).
fn listen(r: &mut String, port: &str, baud: u32, lines: Lines, secs: u64) -> (bool, bool) {
    let _ = writeln!(r, "\n--- próba: linie DTR/RTS {lines:?}, {secs} s ---");
    if lines == Lines::Off {
        let _ = writeln!(r, "(na płytkach z ESP32 wyłączenie linii restartuje płytkę — pozycja maszyny ginie, po diagnostyce zbazuj maszynę)");
    }
    let mut l = match link::open_serial(port, baud, lines) {
        Ok(l) => l,
        Err(e) => {
            let _ = writeln!(r, "nie da się otworzyć portu: {e:?}");
            return (false, false);
        }
    };
    let start = Instant::now();
    let ts = |s: &Instant| format!("{:6.3}s", s.elapsed().as_secs_f64());
    let mut last_q = Instant::now();
    let (mut heard, mut answered, mut reset, mut asked) = (false, false, false, false);
    let mut buf = [0u8; 512];
    let mut text = Vec::new();
    let mut total = 0usize;
    while start.elapsed() < Duration::from_secs(secs) {
        match l.read_bytes(&mut buf, Duration::from_millis(20)) {
            Ok(0) => {}
            Ok(n) => {
                heard = true;
                total += n;
                let _ = writeln!(r, "{} <- {}", ts(&start), show(&buf[..n]));
                text.extend_from_slice(&buf[..n]);
                let t = String::from_utf8_lossy(&text);
                if t.contains("Grbl") || t.contains('<') || t.contains("[VER:") {
                    answered = true;
                }
            }
            Err(e) => {
                let _ = writeln!(r, "{} błąd odczytu: {e} ({:?})", ts(&start), e.kind());
                break;
            }
        }
        if !heard && !reset && start.elapsed() > Duration::from_secs(3) {
            reset = true;
            let _ = writeln!(r, "{} -> Ctrl-X (reset sterownika)", ts(&start));
            if let Err(e) = l.write_bytes(&[0x18]) {
                let _ = writeln!(r, "błąd zapisu: {e}");
            }
        }
        if heard && !asked && start.elapsed() > Duration::from_secs(2) {
            asked = true;
            let _ = writeln!(r, "{} -> $I", ts(&start));
            let _ = l.write_bytes(b"$I\n");
        }
        if last_q.elapsed() >= Duration::from_secs(1) {
            last_q = Instant::now();
            let _ = writeln!(r, "{} -> ?", ts(&start));
            if let Err(e) = l.write_bytes(b"?") {
                let _ = writeln!(r, "błąd zapisu: {e}");
            }
        }
    }
    let _ = writeln!(r, "wynik: odebrano {total} bajtów; {}", if answered { "sterownik odpowiada" } else { "brak odpowiedzi sterownika" });
    (heard, answered)
}

/// Łączenie dokładnie tak, jak robi to Millwise (silnik procesu sterującego).
fn millwise_connect(r: &mut String, port: &str, baud: u32) -> bool {
    let _ = writeln!(r, "\n--- łączenie jak Millwise (do 16 s) ---");
    let mut e = Engine::new();
    e.handle(Request::Connect { port: port.to_string(), baud, auto_tool_change: false });
    let start = Instant::now();
    let mut ok = false;
    while start.elapsed() < Duration::from_secs(16) {
        e.pump(Duration::from_millis(10));
        for ev in e.take_events() {
            match ev {
                Event::Conn { conn } => {
                    let _ = writeln!(r, "{:6.3}s stan: {conn:?}", start.elapsed().as_secs_f64());
                    if matches!(conn, ConnState::Connected { .. }) {
                        ok = true;
                    }
                }
                Event::Console { line } => {
                    let _ = writeln!(r, "{:6.3}s konsola {:?}: {}", start.elapsed().as_secs_f64(), line.kind, line.text);
                }
                Event::Status { status } => {
                    if ok {
                        let _ = writeln!(r, "{:6.3}s raport stanu: {:?}", start.elapsed().as_secs_f64(), status.state);
                    }
                }
                _ => {}
            }
        }
        if ok && start.elapsed() > Duration::from_secs(1) && !matches!(e.conn(), ConnState::Connecting { .. }) {
            // połączone: jeszcze chwila na odpowiedź na $I
            let until = Instant::now() + Duration::from_secs(2);
            while Instant::now() < until {
                e.pump(Duration::from_millis(10));
                for ev in e.take_events() {
                    if let Event::Console { line } = ev {
                        let _ = writeln!(r, "{:6.3}s konsola {:?}: {}", start.elapsed().as_secs_f64(), line.kind, line.text);
                    }
                }
            }
            let _ = writeln!(r, "stan końcowy: {:?}", e.conn());
            break;
        }
    }
    if !ok {
        let _ = writeln!(r, "stan końcowy: {:?}", e.conn());
    }
    e.handle(Request::Disconnect);
    ok
}

/// Cała diagnostyka. `port` = None: pierwszy znaleziony port USB.
/// `progress` dostaje krótki opis bieżącego kroku.
pub fn run(port: Option<&str>, baud: u32, progress: &dyn Fn(&str)) -> String {
    let mut r = String::new();
    let (_, now) = local_time();
    let _ = writeln!(r, "Millwise {} — diagnostyka połączenia z maszyną", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(r, "data: {now}");
    let _ = writeln!(r, "system: {} · jądro {}", os_name(), read_trim("/proc/sys/kernel/osrelease"));
    let _ = writeln!(r, "użytkownik: {}", command("id", &[]));
    let groups = command("id", &["-nG"]);
    let _ = writeln!(r, "grupa dialout: {}", if groups.split_whitespace().any(|g| g == "dialout" || g == "uucp") { "tak" } else { "NIE — dodaj: sudo usermod -aG dialout $USER" });
    let busy = running(&["brltty", "ModemManager"]);
    let _ = writeln!(r, "usługi, które potrafią zabierać porty: {}", if busy.is_empty() { "brak".to_string() } else { busy.join(", ") });

    progress("porty USB");
    let list = ports::list_ports();
    let _ = writeln!(r, "\nporty USB ({}):", list.len());
    for p in &list {
        let user = link::port_user(Path::new(&p.path));
        let _ = writeln!(
            r,
            "  {} · {} · usb {} · by-id {} · dostęp {} · otwarty przez: {}",
            p.path,
            if p.description.is_empty() { "?" } else { &p.description },
            p.usb_id.as_deref().unwrap_or("?"),
            p.by_id.as_deref().unwrap_or("-"),
            if p.accessible { "tak" } else { "NIE" },
            user.as_deref().unwrap_or("nikt")
        );
    }
    let chosen = port.map(String::from).or_else(|| list.first().map(|p| p.path.clone()));
    let Some(port) = chosen else {
        let _ = writeln!(r, "\nnie ma portu USB do sprawdzenia — podłącz kabel i włącz zasilanie sterownika");
        return r;
    };
    let _ = writeln!(r, "\nsprawdzany port: {port} (prawdziwa ścieżka {}), prędkość {baud}", std::fs::canonicalize(&port).map(|p| p.display().to_string()).unwrap_or_else(|_| "?".into()));
    if let Some(u) = link::port_user(Path::new(&port)) {
        let _ = writeln!(r, "UWAGA: port ma otwarty inny program: {u} — wyniki będą niepełne");
    }

    let mut summary = Vec::new();
    for (i, lines) in [Lines::Pyserial, Lines::Leave, Lines::Off].into_iter().enumerate() {
        progress(&format!("próba {} z 4", i + 1));
        let (heard, answered) = listen(&mut r, &port, baud, lines, 12);
        summary.push(format!("linie {lines:?}: {}", if answered { "odpowiada" } else if heard { "coś przychodzi, ale nie GRBL" } else { "cisza" }));
        std::thread::sleep(Duration::from_secs(2));
    }
    progress("próba 4 z 4 (łączenie jak Millwise)");
    let ok = millwise_connect(&mut r, &port, baud);
    summary.push(format!("łączenie jak Millwise: {}", if ok { "POŁĄCZONO" } else { "nie połączono" }));

    let _ = writeln!(r, "\n=== podsumowanie ===");
    let _ = writeln!(r, "(jeśli płytka zrestartowała się w trakcie diagnostyki, przed pracą zbazuj maszynę)");
    for s in summary {
        let _ = writeln!(r, "{s}");
    }
    r
}

/// Diagnostyka do pliku w katalogu domowym; zwraca ścieżkę pliku.
pub fn run_to_file(port: Option<&str>, baud: u32, progress: &dyn Fn(&str)) -> std::io::Result<PathBuf> {
    let report = run(port, baud, progress);
    let path = default_report_path();
    std::fs::write(&path, report)?;
    Ok(path)
}
