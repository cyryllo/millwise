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
    // ten sam port jeszcze raz (drugie okno): bez odmowy, połączenie zostaje
    log.clear();
    e.handle(Request::Connect { port: "sim:grbl?speed=50".into(), baud: 115200, auto_tool_change: false });
    log.extend(e.take_events());
    assert!(!log.iter().any(|ev| matches!(ev, Event::Refused { .. })));
    assert!(e.is_connected());
}

fn wx(e: &Engine) -> f64 {
    e.status().wpos.unwrap()[0]
}

#[test]
fn continuous_jog_runs_while_kept_alive_and_stops_by_itself() {
    let (mut e, mut log) = ready("sim:grbl?speed=1", false);
    let x0 = wx(&e);
    // „palec na przycisku” przez 1 s: ponawianie co 100 ms, 600 mm/min = 10 mm/s
    for _ in 0..10 {
        e.handle(Request::JogContinuous { x: 1.0, y: 0.0, z: 0.0, feed: 600.0 });
        run_until(&mut e, &mut log, 0.1, |_, _| false);
    }
    let moved = wx(&e) - x0;
    assert!(moved > 6.0 && moved < 13.0, "przejechane {moved} mm");
    // okno przestaje potwierdzać (zawieszone) — ruch musi stanąć sam
    assert!(run_until(&mut e, &mut log, 2.0, |e, _| e.status().state == MachineState::Idle));
    let stop = wx(&e);
    assert!(stop - x0 < 10.0 + 6.0 + 2.5, "za daleko po puszczeniu: {}", stop - x0);
    run_until(&mut e, &mut log, 0.5, |_, _| false);
    assert_eq!(wx(&e), stop, "po zatrzymaniu maszyna stoi");
    assert!(!log.iter().any(|ev| matches!(ev, Event::Console { line } if line.kind != LineKind::Received && line.text.starts_with("error"))));
}

#[test]
fn jog_cancel_stops_continuous_jog_at_once() {
    let (mut e, mut log) = ready("sim:grbl?speed=1", false);
    for _ in 0..5 {
        e.handle(Request::JogContinuous { x: 0.0, y: -1.0, z: 0.0, feed: 1200.0 });
        run_until(&mut e, &mut log, 0.1, |_, _| false);
    }
    e.handle(Request::JogCancel);
    assert!(run_until(&mut e, &mut log, 0.4, |e, _| e.status().state == MachineState::Idle), "{:?}", e.status().state);
    let y = e.status().wpos.unwrap()[1];
    run_until(&mut e, &mut log, 0.4, |_, _| false);
    assert_eq!(e.status().wpos.unwrap()[1], y);
}

fn probe_params(max_travel: f64) -> ProbeParams {
    ProbeParams { max_travel, feed: 200.0, slow_feed: 50.0, plate: 20.0, set_zero: Some(1), retract: 5.0, backoff: 2.0, approach: None }
}

#[test]
fn probe_sets_zero_on_the_surface_under_the_plate() {
    let (mut e, mut log) = ready("sim:grbl?speed=50", false);
    e.handle(Request::ProbeZ(probe_params(40.0)));
    assert!(run_until(&mut e, &mut log, 10.0, |_, log| log.iter().any(|ev| matches!(ev, Event::ProbeResult { .. }))));
    let Some(Event::ProbeResult { result }) = log.iter().find(|ev| matches!(ev, Event::ProbeResult { .. })) else { unreachable!() };
    let ProbeResult::Touched { z, spread, zero_set } = result else { panic!("{result:?}") };
    assert!((z - -32.417).abs() < 1e-9 && *spread < 1e-9 && *zero_set);
    // płytka 20 mm, odjazd 5 mm: narzędzie 25 mm nad powierzchnią
    assert!(run_until(&mut e, &mut log, 5.0, |e, _| e.status().state == MachineState::Idle
        && e.status().wpos.is_some_and(|w| (w[2] - 25.0).abs() < 1e-6)), "{:?}", e.status().wpos);
}

#[test]
fn probe_after_a_fast_approach_above_the_plate_on_the_material() {
    // FluidNC bazujący w lewym przednim rogu, płytka 20 mm na materiale (Z0 przedmiotu)
    let (mut e, mut log) = ready("sim:fluidnc?speed=50&travel=495,300,90&home=fl&plate=20", true);
    assert!(run_until(&mut e, &mut log, 2.0, |e, _| e.status().wpos.is_some()));
    // szybko do Z 30 (10 mm nad płytką), potem szukanie najwyżej 15 mm — płytka jest w zasięgu
    let p = ProbeParams { approach: Some(30.0), ..probe_params(15.0) };
    e.handle(Request::ProbeZ(p));
    assert!(run_until(&mut e, &mut log, 10.0, |_, log| log.iter().any(|ev| matches!(ev, Event::ProbeResult { .. }))));
    let Some(Event::ProbeResult { result }) = log.iter().find(|ev| matches!(ev, Event::ProbeResult { .. })) else { unreachable!() };
    let ProbeResult::Touched { z, .. } = result else { panic!("{result:?}") };
    // góra materiału: Z maszyny −50 (90 − 40), płytka 20 mm wyżej
    assert!((z - -30.0).abs() < 1e-9, "{z}");
    assert!(run_until(&mut e, &mut log, 5.0, |e, _| e.status().state == MachineState::Idle
        && e.status().wpos.is_some_and(|w| (w[2] - 25.0).abs() < 1e-6)), "{:?}", e.status().wpos);
    // bez dojazdu te same 15 mm nie sięgają płytki (start 5 mm pod górą osi)
    let (mut e, mut log) = ready("sim:fluidnc?speed=50&travel=495,300,90&home=fl&plate=20", true);
    e.handle(Request::ProbeZ(probe_params(15.0)));
    assert!(run_until(&mut e, &mut log, 10.0, |_, log| log.iter().any(|ev| matches!(ev, Event::ProbeResult { .. }))));
    assert!(log.iter().any(|ev| matches!(ev, Event::ProbeResult { result: ProbeResult::Missed })));
}

#[test]
fn probe_that_misses_the_plate_reports_it() {
    let (mut e, mut log) = ready("sim:grbl?speed=50", false);
    e.handle(Request::ProbeZ(probe_params(10.0)));
    assert!(run_until(&mut e, &mut log, 10.0, |_, log| log.iter().any(|ev| matches!(ev, Event::ProbeResult { .. }))));
    assert!(log.iter().any(|ev| matches!(ev, Event::ProbeResult { result: ProbeResult::Missed })));
}

#[test]
fn probe_is_refused_when_the_machine_is_not_idle() {
    let mut e = Engine::new();
    e.poll_interval = Duration::from_millis(20);
    let mut log = Vec::new();
    e.handle(Request::Connect { port: "sim:grbl".into(), baud: 115200, auto_tool_change: false });
    assert!(run_until(&mut e, &mut log, 3.0, |e, _| e.status().state == MachineState::Alarm));
    e.handle(Request::ProbeZ(probe_params(40.0)));
    log.extend(e.take_events());
    assert!(log.iter().any(|ev| matches!(ev, Event::Refused { reason: Refusal::NotIdle })));
}

#[test]
fn start_in_the_middle_restores_the_machine_state_first() {
    let (mut e, mut log) = ready("sim:grbl?speed=200", false);
    let prog = "G17 G21 G90 G94\nG54\n(Operacja: Kieszen)\nM3 S12000\nG0 X10 Y20 Z5\nG1 Z-2 F300\nG1 X30 F1200\nG1 Y40\nG0 Z5\nM5\n";
    load(&mut e, prog);
    let lines: Vec<String> = prog.lines().map(String::from).collect();
    let preamble = cam_cnc::gcode::resume_preamble(&lines, 7, 5.0, 0.5, 300.0);
    e.handle(Request::StartAt { from: 7, preamble });
    assert!(run_until(&mut e, &mut log, 10.0, |e, _| job_state(e) == Some(JobState::Done)), "{:?}", job_state(&e));
    let sent: Vec<&str> = log
        .iter()
        .filter_map(|ev| match ev {
            Event::Console { line } if line.kind == LineKind::Sent => Some(line.text.as_str()),
            _ => None,
        })
        .collect();
    assert!(sent.contains(&"G0X30Y20") && sent.contains(&"M3S12000") && sent.contains(&"G1Z-2F300"), "{sent:?}");
    let w = e.status().wpos.unwrap();
    assert!((w[0] - 30.0).abs() < 1e-6 && (w[1] - 40.0).abs() < 1e-6 && (w[2] - 5.0).abs() < 1e-6, "{w:?}");
}

#[test]
fn check_mode_collects_errors_without_moving() {
    let (mut e, mut log) = ready("sim:grbl?speed=50", false);
    let x0 = e.status().wpos.unwrap()[0];
    load(&mut e, "G21 G90\nG1 X50 F600\nM66\nM0\nG1 X0\nM77\n");
    e.handle(Request::Check);
    assert!(run_until(&mut e, &mut log, 10.0, |e, _| matches!(job_state(e), Some(JobState::Checked { .. }))), "{:?}", job_state(&e));
    assert_eq!(job_state(&e), Some(JobState::Checked { errors: vec![(2, 20), (5, 20)] }));
    // po wyjściu z trybu sprawdzania: maszyna stoi tam, gdzie stała
    assert!(run_until(&mut e, &mut log, 3.0, |e, _| e.status().state == MachineState::Idle));
    assert_eq!(e.status().wpos.unwrap()[0], x0);
}

#[test]
fn start_is_refused_in_alarm() {
    let mut e = Engine::new();
    e.poll_interval = Duration::from_millis(20);
    let mut log = Vec::new();
    e.handle(Request::Connect { port: "sim:grbl".into(), baud: 115200, auto_tool_change: false });
    assert!(run_until(&mut e, &mut log, 3.0, |e, _| e.status().state == MachineState::Alarm));
    load(&mut e, "G0 X1\n");
    e.handle(Request::Start { from: 0 });
    log.extend(e.take_events());
    assert!(log.iter().any(|ev| matches!(ev, Event::Refused { reason: Refusal::NotIdle })));
    assert_eq!(job_state(&e), Some(JobState::Ready));
}

#[test]
fn connects_to_a_board_that_boots_for_several_seconds() {
    // płytka z ESP32 (FluidNC): po otwarciu portu restart, konfiguracja, Wi-Fi — powitanie po ~6 s
    let mut e = Engine::new();
    e.poll_interval = Duration::from_millis(20);
    let mut log = Vec::new();
    e.handle(Request::Connect { port: "sim:fluidnc?boot=6000&unlocked=1".into(), baud: 115200, auto_tool_change: false });
    assert!(run_until(&mut e, &mut log, 14.0, |e, _| e.is_connected()), "{:?}", e.conn());
    assert!(matches!(e.conn(), ConnState::Connected { firmware, .. } if firmware.fluidnc));
}

#[test]
fn connects_to_a_controller_that_does_not_greet() {
    // sterownik już pracował (bez restartu przy otwarciu) i nie wita się po resecie:
    // wystarczy odpowiedź na pytanie o stan, a rodzaj sterownika daje $I
    let mut e = Engine::new();
    e.poll_interval = Duration::from_millis(20);
    let mut log = Vec::new();
    e.handle(Request::Connect { port: "sim:fluidnc?quiet=1&unlocked=1".into(), baud: 115200, auto_tool_change: false });
    assert!(run_until(&mut e, &mut log, 5.0, |e, _| e.is_connected()), "{:?}", e.conn());
    assert!(
        run_until(&mut e, &mut log, 3.0, |e, _| matches!(e.conn(), ConnState::Connected { firmware, .. } if firmware.fluidnc && !firmware.version.is_empty())),
        "{:?}",
        e.conn()
    );
}

#[test]
fn fluidnc_4_greets_with_grblhal_only_and_keeps_its_version_after_a_reset() {
    // FluidNC 4.1 (z raportu diagnostyki z prawdziwej maszyny): po otwarciu portu
    // nie restartuje się, na Ctrl-X i po starcie wita się samym „GrblHAL”
    let mut e = Engine::new();
    e.poll_interval = Duration::from_millis(20);
    let mut log = Vec::new();
    e.handle(Request::Connect { port: "sim:fluidnc?v4=1&unlocked=1&quiet=1".into(), baud: 115200, auto_tool_change: false });
    let fluidnc41 = |e: &Engine| matches!(e.conn(), ConnState::Connected { firmware, .. } if firmware.fluidnc && firmware.version == "4.1");
    assert!(run_until(&mut e, &mut log, 5.0, |e, _| fluidnc41(e)), "{:?}", e.conn());
    // Stop w spoczynku = reset sterownika; FluidNC 4 znowu wita się „GrblHAL”
    e.handle(Request::Stop);
    run_until(&mut e, &mut log, 1.0, |_, _| false);
    assert!(fluidnc41(&e), "opis sterownika po resecie: {:?}", e.conn());
}

#[test]
fn fluidnc_4_greeting_alone_is_recognised() {
    let mut e = Engine::new();
    e.poll_interval = Duration::from_millis(20);
    let mut log = Vec::new();
    e.handle(Request::Connect { port: "sim:fluidnc?v4=1&unlocked=1".into(), baud: 115200, auto_tool_change: false });
    assert!(run_until(&mut e, &mut log, 3.0, |e, _| e.is_connected()), "{:?}", e.conn());
    assert!(log.iter().any(|ev| matches!(ev, Event::Console { line } if line.text == "GrblHAL")));
}
