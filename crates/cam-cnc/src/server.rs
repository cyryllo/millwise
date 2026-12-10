//! Proces sterujący (`millwise --sender`): trzyma port maszyny i wykonuje program
//! niezależnie od okna. Okna łączą się przez gniazdo uniksowe; może ich być
//! kilka, maszyna jest jedna.
//!
//! Proces kończy się sam, gdy żadne okno nie jest podłączone, a program nie
//! pracuje (po [`ServerOptions::idle_exit`]). Pracujący program dokończy się
//! także po zamknięciu wszystkich okien.

use crate::engine::Engine;
use crate::proto::{Event, Refusal, Request};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Domyślna ścieżka gniazda: `$XDG_RUNTIME_DIR/millwise-sender.sock`
/// (zmienna `MILLWISE_SENDER_SOCKET` ją zastępuje — testy, zrzuty ekranu).
pub fn socket_path() -> PathBuf {
    if let Some(p) = std::env::var_os("MILLWISE_SENDER_SOCKET") {
        return PathBuf::from(p);
    }
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(d) if Path::new(&d).is_dir() => Path::new(&d).join("millwise-sender.sock"),
        // SAFETY: getuid nie ma warunków wstępnych
        _ => std::env::temp_dir().join(format!("millwise-sender-{}.sock", unsafe { libc::getuid() })),
    }
}

#[derive(Debug, Clone)]
pub struct ServerOptions {
    /// Po tylu sekundach bez okien i bez pracy proces się kończy
    /// (połączenie z maszyną zostaje wtedy zamknięte).
    pub idle_exit: Duration,
}

impl Default for ServerOptions {
    fn default() -> Self {
        ServerOptions { idle_exit: Duration::from_secs(20) }
    }
}

enum Msg {
    Joined(u64, UnixStream),
    Req(u64, Request),
    Left(u64),
}

fn send_to(stream: &mut UnixStream, ev: &Event) -> bool {
    let Ok(mut s) = serde_json::to_string(ev) else { return true };
    s.push('\n');
    stream.write_all(s.as_bytes()).is_ok()
}

/// Uruchamia proces sterujący. Wraca, gdy proces ma się zakończyć. Jeśli pod
/// `path` już działa inny proces sterujący, wraca od razu z `Ok(false)`.
pub fn run(path: &Path, opts: ServerOptions) -> std::io::Result<bool> {
    if path.exists() {
        if UnixStream::connect(path).is_ok() {
            log::info!("proces sterujący już działa: {}", path.display());
            return Ok(false);
        }
        std::fs::remove_file(path)?; // po poprzednim, który nie posprzątał
    }
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    let (tx, rx) = mpsc::channel::<Msg>();

    // przyjmowanie okien
    {
        let tx = tx.clone();
        let listener = listener.try_clone()?;
        std::thread::spawn(move || {
            let mut next_id = 1u64;
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let id = next_id;
                next_id += 1;
                let Ok(reader) = stream.try_clone() else { continue };
                if tx.send(Msg::Joined(id, stream)).is_err() {
                    break;
                }
                let tx = tx.clone();
                std::thread::spawn(move || {
                    for line in BufReader::new(reader).lines() {
                        let Ok(line) = line else { break };
                        if line.trim().is_empty() {
                            continue;
                        }
                        match serde_json::from_str::<Request>(&line) {
                            Ok(r) => {
                                if tx.send(Msg::Req(id, r)).is_err() {
                                    return;
                                }
                            }
                            Err(e) => log::warn!("nieznany komunikat: {e}: {line}"),
                        }
                    }
                    let _ = tx.send(Msg::Left(id));
                });
            }
        });
    }

    let mut engine = Engine::new();
    let mut clients: HashMap<u64, UnixStream> = HashMap::new();
    let mut alone_since = Some(Instant::now());
    let hello = Event::Hello { version: env!("CARGO_PKG_VERSION").to_string(), pid: std::process::id() };
    let mut quit = false;

    while !quit {
        while let Ok(msg) = rx.try_recv() {
            match msg {
                Msg::Joined(id, mut s) => {
                    let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
                    let mut ok = send_to(&mut s, &hello);
                    for ev in engine.snapshot() {
                        ok &= send_to(&mut s, &ev);
                    }
                    if ok {
                        clients.insert(id, s);
                    }
                }
                Msg::Left(id) => {
                    clients.remove(&id);
                    // okno zniknęło w trakcie ruchu ręcznego — zatrzymaj ruch
                    engine.jog_cancel();
                }
                Msg::Req(id, Request::Shutdown) => {
                    if engine.job_active() {
                        if let Some(s) = clients.get_mut(&id) {
                            send_to(s, &Event::Refused { reason: Refusal::Busy });
                        }
                    } else {
                        quit = true;
                    }
                }
                Msg::Req(_, r) => engine.handle(r),
            }
        }

        let wait = if engine.has_link() { Duration::from_millis(5) } else { Duration::from_millis(20) };
        engine.pump(wait);

        let events = engine.take_events();
        if !events.is_empty() {
            let lines: Vec<String> = events.iter().filter_map(|e| serde_json::to_string(e).ok()).collect();
            let mut payload = lines.join("\n");
            payload.push('\n');
            clients.retain(|_, s| s.write_all(payload.as_bytes()).is_ok());
        }

        if clients.is_empty() && !engine.job_active() {
            let since = *alone_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= opts.idle_exit {
                quit = true;
            }
        } else {
            alone_since = None;
        }
    }

    for s in clients.values_mut() {
        send_to(s, &Event::Bye);
    }
    drop(listener);
    let _ = std::fs::remove_file(path);
    Ok(true)
}
