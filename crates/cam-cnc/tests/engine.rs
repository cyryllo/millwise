//! Silnik sterowania na symulowanym sterowniku: cały przebieg programu.

use cam_cnc::grbl::MachineState;
use cam_cnc::proto::*;
use cam_cnc::Engine;
use std::time::{Duration, Instant};

/// Pompuje silnik, aż warunek będzie spełniony (zbiera zdarzenia do `log`).
fn run_until(e: &mut Engine, log: &mut Vec<Event>, secs: f64, mut cond: impl FnMut(&Engine, &[Event]) -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs_f64(secs);
    loop {
        e.pump(Duration::from_millis(5));
        log.extend(e.take_events());
        if cond(e, log) {
            return true;
        }
        if Instant::now() > deadline {
            return false;
        }
    }
}

fn job_state(e: &Engine) -> Option<JobState> {
    e.job_info().map(|j| j.state)
}

/// Połączony, odblokowany sterownik w stanie Idle.
fn ready(addr: &str, auto_tc: bool) -> (Engine, Vec<Event>) {
    let mut e = Engine::new();
    e.poll_interval = Duration::from_millis(20);
    let mut log = Vec::new();
    e.handle(Request::Connect { port: addr.into(), baud: 115200, auto_tool_change: auto_tc });
    assert!(run_until(&mut e, &mut log, 3.0, |e, _| e.is_connected()), "brak połączenia: {:?}", e.conn());
    // bazowanie włączone: po starcie alarm
    assert!(run_until(&mut e, &mut log, 2.0, |e, _| e.status().state == MachineState::Alarm));
    e.handle(Request::Command { line: "$X".into() });
    assert!(run_until(&mut e, &mut log, 2.0, |e, _| e.status().state == MachineState::Idle));
    (e, log)
}

fn load(e: &mut Engine, text: &str) {
    e.handle(Request::LoadJob { name: "test".into(), lines: text.lines().map(String::from).collect() });
}

#[test]
fn long_program_runs_to_the_end_without_overflowing_the_buffer() {
    let (mut e, mut log) = ready("sim:grbl?speed=500", false);
    let mut prog = String::from("(Millwise - test)\nG17 G21 G90 G94\nG54\nM3 S10000\n");
    for i in 0..400 {
        let x = (i % 50) as f64 * 0.8;
        let y = (i / 50) as f64 * 1.5;
        prog.push_str(&format!("G1 X{x:.3} Y{y:.3} Z-1.000 F3000 (odcinek numer {i} z długim komentarzem)\n"));
    }
    prog.push_str("G0 Z5\nM5\nM30\n");
    load(&mut e, &prog);
    e.handle(Request::Start { from: 0 });
    assert!(
        run_until(&mut e, &mut log, 30.0, |e, _| !matches!(job_state(e), Some(JobState::Running))),
        "program nie skończył się"
    );
    let j = e.job_info().unwrap();
    assert_eq!(j.state, JobState::Done, "{:?}", e.conn());
    assert_eq!(j.done, j.total);
    assert!(e.is_connected(), "symulator zgłosił przepełnienie bufora: {:?}", e.conn());
    let w = e.status().wpos.unwrap();
    assert!((w[0] - 39.2).abs() < 1e-6 && (w[1] - 10.5).abs() < 1e-6 && (w[2] - 5.0).abs() < 1e-6, "{w:?}");
}

#[test]
fn manual_tool_change_pauses_with_machine_free_to_jog() {
    let (mut e, mut log) = ready("sim:grbl?speed=200", false);
    load(
        &mut e,
        "G21 G90\nM3 S12000\nG1 X10 F1000\nM5\nG0 Z20\n(Zmien narzedzie na T2: Frez plaski 3 mm)\nM0\nM3 S18000\nG1 X20 F1000\nM5\n",
    );
    e.handle(Request::Start { from: 0 });
    assert!(run_until(&mut e, &mut log, 10.0, |e, _| matches!(job_state(e), Some(JobState::Paused(_)))));
    let Some(JobState::Paused(info)) = job_state(&e) else { unreachable!() };
    assert_eq!(info.reason, PauseReason::Program);
    assert_eq!(info.tool, Some(2));
    assert!(info.note.contains("T2"), "{}", info.note);
    assert_eq!(info.line, 6);
    assert_eq!(e.status().state, MachineState::Idle, "maszyna ma stać w Idle, nie w Hold");

    // w pauzie wolno ruszać ręcznie i zerować
    e.handle(Request::Jog { x: 0.0, y: 0.0, z: 5.0, feed: 1000.0 });
    e.handle(Request::Command { line: "G10 L20 P1 Z0".into() });
    assert!(run_until(&mut e, &mut log, 5.0, |e, _| e.status().wpos.is_some_and(|w| w[2].abs() < 1e-6)
        && e.status().state == MachineState::Idle));
    assert!(!log.iter().any(|ev| matches!(ev, Event::Refused { .. })));

    e.handle(Request::Resume);
    assert!(run_until(&mut e, &mut log, 10.0, |e, _| job_state(e) == Some(JobState::Done)));
    assert!((e.status().wpos.unwrap()[0] - 20.0).abs() < 1e-6);
}

#[test]
fn fluidnc_with_automatic_tool_change_does_not_pause() {
    let (mut e, mut log) = ready("sim:fluidnc?speed=200", true);
    load(&mut e, "G21 G90\nT1 M6\nG1 X5 F1000\nT2 M6\nG1 X10 F1000\n");
    e.handle(Request::Start { from: 0 });
    assert!(run_until(&mut e, &mut log, 10.0, |e, _| job_state(e) == Some(JobState::Done)), "{:?}", job_state(&e));
}

#[test]
fn m6_without_automatic_tool_change_pauses() {
    let (mut e, mut log) = ready("sim:grbl?speed=200", false);
    load(&mut e, "G21 G90\nG1 X5 F1000\nT3 M6\nG1 X10 F1000\n");
    e.handle(Request::Start { from: 0 });
    assert!(run_until(&mut e, &mut log, 10.0, |e, _| matches!(job_state(e), Some(JobState::Paused(_)))));
    let Some(JobState::Paused(info)) = job_state(&e) else { unreachable!() };
    assert_eq!(info.reason, PauseReason::ToolChange);
    assert_eq!(info.tool, Some(3));
}

#[test]
fn rejected_line_holds_the_machine_and_waits_for_a_decision() {
    let (mut e, mut log) = ready("sim:grbl?speed=50", false);
    load(&mut e, "G21 G90\nG1 X5 F600\nM66\nG1 X10 F600\n");
    e.handle(Request::Start { from: 0 });
    assert!(run_until(&mut e, &mut log, 10.0, |e, _| matches!(job_state(e), Some(JobState::Error { .. }))));
    assert_eq!(job_state(&e), Some(JobState::Error { line: 2, code: 20 }));
    assert!(e.job_active(), "po błędzie program czeka — nie wolno rozłączyć");
    e.handle(Request::Stop);
    assert!(run_until(&mut e, &mut log, 5.0, |e, _| job_state(e) == Some(JobState::Stopped)));
    assert!(!e.job_active());
}

#[test]
fn stop_during_motion_brakes_then_resets_without_alarm() {
    let (mut e, mut log) = ready("sim:grbl?speed=1", false);
    load(&mut e, "G21 G90\nM3 S10000\nG1 X100 F600\nG1 X0\n");
    let x0 = e.status().wpos.unwrap()[0];
    e.handle(Request::Start { from: 0 });
    assert!(run_until(&mut e, &mut log, 5.0, |e, _| e.status().state == MachineState::Run));
    std::thread::sleep(Duration::from_millis(300));
    e.handle(Request::Stop);
    assert!(run_until(&mut e, &mut log, 6.0, |e, _| job_state(e) == Some(JobState::Stopped)));
    // po resecie: Idle, bez alarmu, wrzeciono stoi, pozycja zachowana w połowie ruchu
    assert!(run_until(&mut e, &mut log, 2.0, |e, _| e.status().state == MachineState::Idle), "{:?}", e.status().state);
    assert!(!log.iter().any(|ev| matches!(ev, Event::Console { line } if line.kind == LineKind::Alarm)));
    let x = e.status().wpos.unwrap()[0];
    assert!(x > x0 + 0.5 && x < 99.0, "x0 = {x0}, x = {x}");
    assert_eq!(e.status().rpm, 0.0);
}

#[test]
fn hold_and_resume() {
    let (mut e, mut log) = ready("sim:grbl?speed=5", false);
    load(&mut e, "G21 G90\nG1 X50 F1200\n");
    e.handle(Request::Start { from: 0 });
    assert!(run_until(&mut e, &mut log, 5.0, |e, _| e.status().state == MachineState::Run));
    e.handle(Request::Hold);
    assert_eq!(job_state(&e), Some(JobState::Holding));
    assert!(run_until(&mut e, &mut log, 3.0, |e, _| e.status().state == MachineState::Hold(0)));
    let x1 = e.status().wpos.unwrap()[0];
    std::thread::sleep(Duration::from_millis(200));
    run_until(&mut e, &mut log, 0.2, |_, _| false);
    assert_eq!(e.status().wpos.unwrap()[0], x1, "w wstrzymaniu maszyna stoi");
    e.handle(Request::Resume);
    assert!(run_until(&mut e, &mut log, 10.0, |e, _| job_state(e) == Some(JobState::Done)));
}

#[test]
fn running_program_blocks_manual_commands_and_disconnect() {
    let (mut e, mut log) = ready("sim:grbl?speed=1", false);
    load(&mut e, "G21 G90\nG1 X100 F600\n");
    e.handle(Request::Start { from: 0 });
    run_until(&mut e, &mut log, 0.3, |_, _| false);
    log.clear();
    e.handle(Request::Command { line: "G0 X0".into() });
    e.handle(Request::Jog { x: 1.0, y: 0.0, z: 0.0, feed: 500.0 });
    e.handle(Request::Disconnect);
    e.handle(Request::LoadJob { name: "inny".into(), lines: vec!["G0 X0".into()] });
    log.extend(e.take_events());
    let refused = log.iter().filter(|ev| matches!(ev, Event::Refused { reason: Refusal::Busy })).count();
    assert_eq!(refused, 4);
    assert!(e.is_connected());
    e.handle(Request::Stop);
    assert!(run_until(&mut e, &mut log, 6.0, |e, _| job_state(e) == Some(JobState::Stopped)));
}

#[test]
fn probe_reports_contact_point() {
    let (mut e, mut log) = ready("sim:grbl?speed=50", false);
    e.handle(Request::Command { line: "G38.2 Z-60 F200".into() });
    assert!(run_until(&mut e, &mut log, 10.0, |_, log| log.iter().any(|ev| matches!(ev, Event::Probe { .. }))));
    let Some(Event::Probe { pos, ok }) = log.iter().find(|ev| matches!(ev, Event::Probe { .. })) else { unreachable!() };
    assert!(*ok);
    assert!((pos[2] - -32.417).abs() < 1e-9);
}

#[test]
fn connect_fails_cleanly_for_a_missing_port() {
    let mut e = Engine::new();
    e.handle(Request::Connect { port: "/dev/ttyNIEMA_TAKIEGO".into(), baud: 115200, auto_tool_change: false });
    assert!(matches!(e.conn(), ConnState::Failed { error: ConnError::NotFound, .. }), "{:?}", e.conn());
    assert!(!e.has_link());
}

#[test]
fn second_connect_is_refused_one_machine_at_a_time() {
    let (mut e, mut log) = ready("sim:grbl?speed=50", false);
    e.handle(Request::Connect { port: "sim:fluidnc".into(), baud: 115200, auto_tool_change: false });
    log.extend(e.take_events());
    assert!(log.iter().any(|ev| matches!(ev, Event::Refused { reason: Refusal::AlreadyConnected { port } } if port.starts_with("sim:grbl"))));
    assert!(matches!(e.conn(), ConnState::Connected { firmware, .. } if !firmware.fluidnc));
}
