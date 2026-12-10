//! Lista portów szeregowych USB (Linux): `/sys/class/tty` + `/dev/serial/by-id`.
//! Bez libudev — paczka nie potrzebuje dodatkowych bibliotek systemowych.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Adres symulowanego sterownika (testy i pokaz bez maszyny).
pub const SIM_GRBL: &str = "sim:grbl";
pub const SIM_FLUIDNC: &str = "sim:fluidnc";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortInfo {
    /// Ścieżka do otwarcia, np. `/dev/ttyUSB0`.
    pub path: String,
    /// Stała nazwa z `/dev/serial/by-id/` (nie zmienia się po przełożeniu kabla).
    pub by_id: Option<String>,
    /// Opis urządzenia, np. "CP2102 USB to UART Bridge Controller (Silicon Labs)".
    pub description: String,
    /// Identyfikator USB vid:pid w hex, np. "10c4:ea60".
    pub usb_id: Option<String>,
    /// Czy bieżący użytkownik może otworzyć port (grupa dialout).
    pub accessible: bool,
}

fn read_trim(p: &Path) -> Option<String> {
    std::fs::read_to_string(p).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Katalog urządzenia USB (z plikiem idVendor) nad urządzeniem tty.
fn usb_device_dir(tty: &str) -> Option<PathBuf> {
    let mut dir = std::fs::canonicalize(format!("/sys/class/tty/{tty}/device")).ok()?;
    for _ in 0..6 {
        if dir.join("idVendor").exists() {
            return Some(dir);
        }
        dir = dir.parent()?.to_path_buf();
    }
    None
}

/// Mapa `/dev/ttyX` → `/dev/serial/by-id/...`.
fn by_id_links() -> Vec<(PathBuf, String)> {
    let Ok(rd) = std::fs::read_dir("/dev/serial/by-id") else { return Vec::new() };
    rd.flatten()
        .filter_map(|e| {
            let link = e.path();
            let target = std::fs::canonicalize(&link).ok()?;
            Some((target, link.to_string_lossy().into_owned()))
        })
        .collect()
}

/// Prawo zapisu i odczytu bez otwierania portu (otwarcie przestawia DTR, a to
/// resetuje płytki typu Arduino).
fn can_open(path: &str) -> bool {
    let Ok(c) = std::ffi::CString::new(path) else { return false };
    // SAFETY: poprawny, zakończony zerem napis
    unsafe { libc::access(c.as_ptr(), libc::R_OK | libc::W_OK) == 0 }
}

/// Porty USB (ttyUSB, ttyACM) i porty płytek typu Raspberry Pi (ttyAMA).
/// Wbudowanych ttyS* nie pokazujemy — maszyny łączy się kablem USB.
pub fn list_ports() -> Vec<PortInfo> {
    let links = by_id_links();
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir("/sys/class/tty") else { return out };
    let mut names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    for name in names {
        if !(name.starts_with("ttyUSB") || name.starts_with("ttyACM") || name.starts_with("ttyAMA")) {
            continue;
        }
        let path = format!("/dev/{name}");
        if !Path::new(&path).exists() {
            continue;
        }
        let usb = usb_device_dir(&name);
        let (description, usb_id) = match &usb {
            Some(d) => {
                let product = read_trim(&d.join("product"));
                let maker = read_trim(&d.join("manufacturer"));
                let desc = match (product, maker) {
                    (Some(p), Some(m)) if !p.contains(&m) => format!("{p} ({m})"),
                    (Some(p), _) => p,
                    (None, Some(m)) => m,
                    (None, None) => String::new(),
                };
                let id = match (read_trim(&d.join("idVendor")), read_trim(&d.join("idProduct"))) {
                    (Some(v), Some(p)) => Some(format!("{v}:{p}")),
                    _ => None,
                };
                (desc, id)
            }
            None => (String::new(), None),
        };
        let by_id = links.iter().find(|(t, _)| t == Path::new(&path)).map(|(_, l)| l.clone());
        out.push(PortInfo { accessible: can_open(&path), path, by_id, description, usb_id });
    }
    out
}
