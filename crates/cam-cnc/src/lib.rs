//! Sterowanie maszyną GRBL / FluidNC przez USB.
//!
//! Maszyną steruje osobny proces ([`server`], uruchamiany jako `millwise --sender`),
//! który trzyma port i wykonuje program także wtedy, gdy okno jest zajęte innym
//! projektem albo zamknięte. Okno rozmawia z nim przez [`client`].
//!
//! - [`grbl`] — odpowiedzi sterownika, raport stanu, polecenia czasu rzeczywistego
//! - [`stream`] — wysyłanie z liczeniem bajtów w buforze sterownika
//! - [`engine`] — połączenie, program, pauzy, wstrzymanie, stop
//! - [`ports`] — lista portów USB
//! - [`sim`] — symulowany sterownik (`sim:grbl`, `sim:fluidnc`)

pub mod client;
pub mod diag;
pub mod engine;
pub mod gcode;
pub mod grbl;
pub mod link;
pub mod ports;
pub mod proto;
pub mod server;
pub mod sim;
pub mod stream;

pub use client::{Client, Snapshot};
pub use engine::Engine;
pub use proto::{ConnError, ConnState, Event, JobInfo, JobState, Refusal, Request};
