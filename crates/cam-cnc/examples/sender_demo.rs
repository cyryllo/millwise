//! Próba procesu sterującego na symulatorze, bez okna.
//!
//!   cargo run -p cam-cnc --example sender_demo -- start  <millwise> <gniazdo>
//!   cargo run -p cam-cnc --example sender_demo -- attach <gniazdo>
//!
//! `start` uruchamia `millwise --sender`, łączy symulator, wysyła długi program
//! i kończy się (jak zamknięte okno). `attach` podłącza się do działającego
//! procesu i pokazuje postęp, aż program się skończy.

use cam_cnc::proto::*;
use cam_cnc::Client;
use std::path::Path;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("start") => {
            let c = Client::connect_or_spawn(Path::new(&args[2]), Path::new(&args[1]), || {}).expect("start");
            std::thread::sleep(Duration::from_millis(200));
            println!("proces sterujący pid {}", c.state().sender_pid);
            c.send(&Request::Connect { port: "sim:grbl?speed=20".into(), baud: 115200, auto_tool_change: false }).unwrap();
            while !c.state().conn.is_connected() {
                std::thread::sleep(Duration::from_millis(20));
            }
            c.send(&Request::Command { line: "$X".into() }).unwrap();
            let mut lines = vec!["G21 G90".to_string(), "M3 S10000".to_string()];
            for i in 0..300 {
                lines.push(format!("G1 X{:.2} Y{:.2} F1500", (i % 20) as f64 * 5.0, (i / 20) as f64 * 3.0));
            }
            lines.push("M5".into());
            c.send(&Request::LoadJob { name: "demo".into(), lines }).unwrap();
            c.send(&Request::Start { from: 0 }).unwrap();
            std::thread::sleep(Duration::from_millis(1500));
            let j = c.state().job.clone().unwrap();
            println!("okno się zamyka: {:?}, linia {}/{}", j.state, j.done, j.total);
        }
        Some("attach") => {
            let c = Client::connect(Path::new(&args[1]), || {}).expect("brak procesu sterującego");
            std::thread::sleep(Duration::from_millis(300));
            let (pid, conn) = {
                let s = c.state();
                (s.sender_pid, s.conn.clone())
            };
            println!("podłączono ponownie do pid {pid}: {conn:?}");
            loop {
                let j = c.state().job.clone();
                if let Some(j) = j {
                    println!("  {:?} {}/{} {:.1} s", j.state, j.done, j.total, j.elapsed_ms as f64 / 1000.0);
                    if !j.state.is_active() {
                        break;
                    }
                }
                std::thread::sleep(Duration::from_secs(1));
            }
            let s = c.state().status.clone();
            println!("koniec, pozycja {:?}", s.wpos);
        }
        _ => eprintln!("użycie: start <millwise> <gniazdo> | attach <gniazdo>"),
    }
}
