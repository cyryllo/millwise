//! Proces sterujący przez gniazdo: okno podłącza się, wysyła program, odchodzi;
//! proces kończy się sam, gdy nikt go nie używa.

use cam_cnc::proto::*;
use cam_cnc::server::{self, ServerOptions};
use cam_cnc::Client;
use std::time::{Duration, Instant};

fn wait(c: &Client, secs: f64, cond: impl Fn(&cam_cnc::Snapshot) -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs_f64(secs);
    while Instant::now() < deadline {
        if cond(&c.state()) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

#[test]
fn window_sends_job_leaves_and_sender_exits() {
    let path = std::env::temp_dir().join(format!("millwise-test-{}.sock", std::process::id()));
    let p = path.clone();
    let srv = std::thread::spawn(move || server::run(&p, ServerOptions { idle_exit: Duration::from_millis(500) }));

    let mut client = None;
    for _ in 0..100 {
        if let Ok(c) = Client::connect(&path, || {}) {
            client = Some(c);
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let c = client.expect("brak połączenia z procesem sterującym");
    assert!(wait(&c, 2.0, |s| s.alive && s.sender_pid == std::process::id()));

    c.send(&Request::Connect { port: "sim:grbl?speed=200".into(), baud: 115200, auto_tool_change: false }).unwrap();
    assert!(wait(&c, 3.0, |s| s.conn.is_connected()));
    c.send(&Request::Command { line: "$X".into() }).unwrap();
    assert!(wait(&c, 3.0, |s| s.status.state.is_idle()));
    c.send(&Request::LoadJob { name: "z okna".into(), lines: vec!["G21 G90".into(), "G1 X5 Y5 F2000".into(), "G0 Z5".into()] }).unwrap();
    c.send(&Request::Start { from: 0 }).unwrap();
    assert!(wait(&c, 10.0, |s| s.job.as_ref().is_some_and(|j| j.state == JobState::Done)), "{:?}", c.state().job);
    assert!(c.state().console.iter().any(|l| l.text == "$X"));

    // drugie okno widzi ten sam stan
    let c2 = Client::connect(&path, || {}).unwrap();
    assert!(wait(&c2, 2.0, |s| s.conn.is_connected() && s.job.as_ref().is_some_and(|j| j.name == "z okna")));

    drop(c);
    drop(c2);
    let t = Instant::now();
    let r = srv.join().unwrap().unwrap();
    assert!(r, "proces sterujący powinien był wystartować");
    assert!(t.elapsed() < Duration::from_secs(5));
    assert!(!path.exists(), "gniazdo powinno zniknąć");
}

#[test]
fn second_sender_does_not_start_when_one_is_running() {
    let path = std::env::temp_dir().join(format!("millwise-test2-{}.sock", std::process::id()));
    let p = path.clone();
    let srv = std::thread::spawn(move || server::run(&p, ServerOptions { idle_exit: Duration::from_millis(800) }));
    for _ in 0..100 {
        if path.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let second = server::run(&path, ServerOptions::default()).unwrap();
    assert!(!second, "drugi proces sterujący nie może przejąć gniazda");
    assert!(srv.join().unwrap().unwrap());
}
