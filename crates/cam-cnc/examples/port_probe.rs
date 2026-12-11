//! Diagnostyka połączenia z prawdziwą płytką: otwiera port tak jak Millwise
//! i przez 15 s wypisuje z czasem wszystko, co przychodzi. Wysyła tylko pytanie
//! o stan (`?`) co sekundę, reset sterownika (Ctrl-X) po 3 s ciszy i `$I` po
//! pierwszej odpowiedzi — bez żadnego ruchu maszyny.
//!
//!   cargo run --release -p cam-cnc --example port_probe -- /dev/ttyUSB0 115200

use std::time::{Duration, Instant};

fn show(bytes: &[u8]) -> String {
    let mut s = String::new();
    for &b in bytes {
        match b {
            b'\n' => s.push_str("\\n\n"),
            b'\r' => s.push_str("\\r"),
            0x20..=0x7e => s.push(b as char),
            _ => s.push_str(&format!("\\x{b:02x}")),
        }
    }
    s
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let port = args.first().cloned().unwrap_or_else(|| "/dev/ttyUSB0".into());
    let baud: u32 = args.get(1).and_then(|b| b.parse().ok()).unwrap_or(115200);
    println!("port {port} @ {baud}");
    let mut link = match cam_cnc::link::open(&port, baud) {
        Ok(l) => l,
        Err(e) => {
            println!("nie da się otworzyć: {e:?}");
            return;
        }
    };
    let start = Instant::now();
    let t = || format!("{:6.3}s", start.elapsed().as_secs_f64());
    let mut last_q = Instant::now();
    let mut heard = false;
    let mut reset = false;
    let mut asked = false;
    let mut buf = [0u8; 512];
    while start.elapsed() < Duration::from_secs(15) {
        match link.read_bytes(&mut buf, Duration::from_millis(20)) {
            Ok(0) => {}
            Ok(n) => {
                heard = true;
                print!("{} <- {}", t(), show(&buf[..n]));
                if !buf[..n].ends_with(b"\n") {
                    println!();
                }
            }
            Err(e) => {
                println!("{} błąd odczytu: {e}", t());
                return;
            }
        }
        if !heard && !reset && start.elapsed() > Duration::from_secs(3) {
            reset = true;
            println!("{} -> Ctrl-X (reset sterownika)", t());
            let _ = link.write_bytes(&[0x18]);
        }
        if heard && !asked && start.elapsed() > Duration::from_secs(5) {
            asked = true;
            println!("{} -> $I", t());
            let _ = link.write_bytes(b"$I\n");
        }
        if last_q.elapsed() >= Duration::from_secs(1) {
            last_q = Instant::now();
            println!("{} -> ?", t());
            let _ = link.write_bytes(b"?");
        }
    }
    println!("{} koniec", t());
}
