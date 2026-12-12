//! Profile maszyn: pole robocze, dynamika, wrzeciono, zmiana narzędzia, ustawienia G-code.

use cam_i18n::tr;
use crate::{Dialect, PostSettings, ToolChange};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Controller {
    #[default]
    Grbl,
    FluidNc,
    LinuxCnc,
}

impl Controller {
    pub const ALL: [Controller; 3] = [Controller::Grbl, Controller::FluidNc, Controller::LinuxCnc];

    pub fn label(&self) -> &'static str {
        match self {
            Controller::Grbl => "GRBL",
            Controller::FluidNc => "FluidNC",
            Controller::LinuxCnc => "LinuxCNC",
        }
    }
    pub fn dialect(&self) -> Dialect {
        match self {
            Controller::Grbl | Controller::FluidNc => Dialect::Grbl,
            Controller::LinuxCnc => Dialect::LinuxCnc,
        }
    }
}

/// Rodzaj (budowa) maszyny — do ikony na liście i w oknie programu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MachineKind {
    /// Brama jeździ nad nieruchomym stołem (typowa frezarka stołowa, np. 6040).
    #[default]
    Gantry,
    /// Stół jeździ pod nieruchomą bramą (małe frezarki, np. 3018).
    MovingTable,
    /// Frezarka kolumnowa (wrzeciennik na kolumnie, np. do metalu).
    BenchMill,
    /// Duża frezarka do całych płyt (ploter).
    SheetRouter,
}

impl MachineKind {
    pub const ALL: [MachineKind; 4] =
        [MachineKind::Gantry, MachineKind::MovingTable, MachineKind::BenchMill, MachineKind::SheetRouter];

    pub fn label(&self) -> &'static str {
        match self {
            MachineKind::Gantry => tr!("Portalowa"),
            MachineKind::MovingTable => tr!("Ruchomy stół"),
            MachineKind::BenchMill => tr!("Kolumnowa"),
            MachineKind::SheetRouter => tr!("Do płyt (ploter)"),
        }
    }

    pub fn hint(&self) -> &'static str {
        match self {
            MachineKind::Gantry => tr!("Brama jeździ nad stołem, np. 6040"),
            MachineKind::MovingTable => tr!("Stół jeździ pod bramą, np. 3018"),
            MachineKind::BenchMill => tr!("Wrzeciennik na kolumnie, frezarka do metalu"),
            MachineKind::SheetRouter => tr!("Duży stół na całe płyty"),
        }
    }
}

/// Narożnik stołu, w którym maszyna się bazuje.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum HomeCorner {
    #[default]
    FrontLeft,
    FrontRight,
    BackLeft,
    BackRight,
}

impl HomeCorner {
    pub const ALL: [HomeCorner; 4] = [HomeCorner::BackLeft, HomeCorner::BackRight, HomeCorner::FrontLeft, HomeCorner::FrontRight];

    pub fn label(&self) -> &'static str {
        match self {
            HomeCorner::FrontLeft => tr!("Lewy przód"),
            HomeCorner::FrontRight => tr!("Prawy przód"),
            HomeCorner::BackLeft => tr!("Lewy tył"),
            HomeCorner::BackRight => tr!("Prawy tył"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SpindleKind {
    /// Frezarka ręczna — obroty ustawiane pokrętłem.
    Manual,
    /// Wrzeciono z własnym pokrętłem obrotów (np. Kress), włączane przez sterownik
    /// (M3/M5, np. przekaźnikiem) — bez sterowania obrotami.
    OnOff,
    #[default]
    Pwm,
    /// Falownik (VFD).
    Vfd,
}

impl SpindleKind {
    pub fn label(&self) -> &'static str {
        match self {
            SpindleKind::Manual => tr!("Ręczne (frezarka)"),
            SpindleKind::OnOff => tr!("Włącz/wyłącz (np. Kress)"),
            SpindleKind::Pwm => "PWM",
            SpindleKind::Vfd => tr!("Falownik (VFD)"),
        }
    }
}

/// Oprawka wrzeciona (nakrętka tulejki ER albo własna).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum HolderKind {
    /// Bez oprawki — nie sprawdzamy, czy nakrętka uderzy w materiał.
    None,
    #[default]
    Er11,
    Er16,
    Er20,
    Er25,
    /// Nakrętka Kress / AMB (530 FM, 800 FME, 800 FME-Q, 1050 FME-1), M18×1,5, klucz 17.
    Kress,
    /// Własne wymiary.
    Custom,
}

impl HolderKind {
    pub const ALL: [HolderKind; 7] =
        [HolderKind::None, HolderKind::Er11, HolderKind::Er16, HolderKind::Er20, HolderKind::Er25, HolderKind::Kress, HolderKind::Custom];

    pub fn label(&self) -> &'static str {
        match self {
            HolderKind::None => tr!("Brak"),
            HolderKind::Er11 => "ER11",
            HolderKind::Er16 => "ER16",
            HolderKind::Er20 => "ER20",
            HolderKind::Er25 => "ER25",
            HolderKind::Kress => "Kress / AMB",
            HolderKind::Custom => tr!("Własna"),
        }
    }

    /// Typowe wymiary nakrętki: (średnica, wysokość) [mm] — ER: nakrętki standardowe
    /// (DIN 6499), Kress / AMB: nakrętka oryginalna (Ø21,8 × 20,1 mm).
    pub fn nut_size(&self) -> Option<(f64, f64)> {
        match self {
            HolderKind::Er11 => Some((19.0, 11.5)),
            HolderKind::Er16 => Some((28.0, 17.5)),
            HolderKind::Er20 => Some((34.0, 19.5)),
            HolderKind::Er25 => Some((42.0, 20.0)),
            HolderKind::Kress => Some((21.8, 20.1)),
            HolderKind::None | HolderKind::Custom => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Machine {
    pub id: u32,
    pub name: String,
    pub kind: MachineKind,
    pub controller: Controller,
    // --- pole robocze ---
    pub travel_x: f64,
    pub travel_y: f64,
    pub travel_z: f64,
    pub home: HomeCorner,
    pub safe_z: f64,
    pub wcs: String,
    /// Maks. wysunięcie narzędzia pod bramą [mm].
    pub max_tool_length: f64,
    // --- ruch ---
    pub max_feed_xy: f64,
    pub max_feed_z: f64,
    pub rapid_xy: f64,
    pub rapid_z: f64,
    /// Przyspieszenia [mm/s²].
    pub accel_xy: f64,
    pub accel_z: f64,
    // --- wrzeciono i narzędzia ---
    pub spindle: SpindleKind,
    pub rpm_min: f64,
    pub rpm_max: f64,
    pub spindle_delay: f64,
    pub tool_change: ToolChange,
    /// Pozycja zmiany narzędzia (współrzędne maszyny, G53).
    pub tool_change_pos: Option<[f64; 3]>,
    /// Oprawka wrzeciona: rodzaj i wymiary nakrętki [mm] (ile frez z niej
    /// wystaje, zapisane jest przy narzędziu).
    pub holder: HolderKind,
    pub holder_diameter: f64,
    pub holder_height: f64,
    pub coolant_mist: bool,
    pub coolant_flood: bool,
    pub probe: bool,
    pub probe_plate: f64,
    /// Sonda Z — szybki dojazd (G0) przed pomiarem: na tyle mm nad płytką [mm].
    pub probe_fast_clearance: f64,
    /// Zapas na inną długość freza, gdy wysięg starego albo nowego nie jest znany [mm].
    pub probe_length_allowance: f64,
    /// Najdalszy zjazd przy szukaniu płytki [mm].
    pub probe_max_travel: f64,
    /// Posuw szukania (pierwszy, szybszy pomiar) [mm/min].
    pub probe_feed: f64,
    /// Cofnięcie przed drugim, dokładnym pomiarem [mm].
    pub probe_backoff: f64,
    /// Posuw dokładnego pomiaru [mm/min].
    pub probe_slow_feed: f64,
    /// Odjazd w górę po pomiarze [mm].
    pub probe_retract: f64,
    // --- G-code ---
    pub decimals: usize,
    pub arcs: bool,
    pub line_numbers: bool,
    pub comments: bool,
    pub linuxcnc_path_tolerance: f64,
    pub extension: String,
    pub header: String,
    pub footer: String,
    // --- sterowanie maszyną (moduł „Sterowanie”) ---
    /// Port USB sterownika (najlepiej stała nazwa z /dev/serial/by-id/); pusty = nie wybrano.
    pub port: String,
    /// Prędkość portu [bit/s].
    pub baud: u32,
    /// Makra: przyciski w zakładce Sterowanie (tylko aktywne).
    pub macros: Vec<Macro>,
}

/// Makro sterowania: nazwa na przycisku i G-code wysyłany jak z konsoli (linia po linii).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Macro {
    pub name: String,
    pub gcode: String,
    /// Aktywne = przycisk w zakładce Sterowanie.
    pub enabled: bool,
    /// Ikona przycisku: gotowa („park”, „zup”, „vacuum”…) albo własny obrazek
    /// „file:nazwa.png” z katalogu ustawień; pusta = błyskawica.
    pub icon: String,
}

/// Przykładowe makra (nieaktywne — do włączenia i dopasowania w Maszyny › Makra…).
pub fn default_macros() -> Vec<Macro> {
    let m = |name: &str, gcode: &str, icon: &str| Macro { name: name.into(), gcode: gcode.into(), enabled: false, icon: icon.into() };
    vec![
        m(tr!("Z na samą górę"), "G53 G0 Z0", "zup"),
        m(tr!("Parkowanie"), "G53 G0 Z0\nG53 G0 X0 Y0", "park"),
        m(tr!("Odkurzacz włącz"), "M8", "vacuum"),
        m(tr!("Odkurzacz wyłącz"), "M9", "vacuum"),
        m(tr!("Rozgrzanie wrzeciona (1 min)"), "M3 S12000\nG4 P60\nM5", "timer"),
        m(tr!("Ustawienia sterownika ($$)"), "$$", "gear"),
    ]
}

impl Default for Machine {
    fn default() -> Self {
        Machine {
            id: 0,
            name: tr!("Frezarka 6040").into(),
            kind: MachineKind::Gantry,
            controller: Controller::Grbl,
            travel_x: 600.0,
            travel_y: 400.0,
            travel_z: 80.0,
            home: HomeCorner::BackLeft,
            safe_z: 5.0,
            wcs: "G54".into(),
            max_tool_length: 60.0,
            max_feed_xy: 5000.0,
            max_feed_z: 1500.0,
            rapid_xy: 6000.0,
            rapid_z: 2000.0,
            accel_xy: 500.0,
            accel_z: 300.0,
            spindle: SpindleKind::Pwm,
            rpm_min: 6000.0,
            rpm_max: 24000.0,
            spindle_delay: 2.0,
            tool_change: ToolChange::ManualPause,
            tool_change_pos: None,
            holder: HolderKind::Er11,
            holder_diameter: 19.0,
            holder_height: 11.5,
            coolant_mist: false,
            coolant_flood: false,
            probe: false,
            probe_plate: 20.0,
            probe_fast_clearance: 10.0,
            probe_length_allowance: 20.0,
            probe_max_travel: 80.0,
            probe_feed: 200.0,
            probe_backoff: 2.0,
            probe_slow_feed: 25.0,
            probe_retract: 5.0,
            decimals: 3,
            arcs: true,
            line_numbers: false,
            comments: true,
            linuxcnc_path_tolerance: 0.01,
            extension: "nc".into(),
            header: String::new(),
            footer: String::new(),
            port: String::new(),
            baud: 115200,
            macros: default_macros(),
        }
    }
}

impl Machine {
    /// Wymiary nakrętki oprawki (średnica, wysokość) [mm]; `None` = bez oprawki.
    pub fn holder_size(&self) -> Option<(f64, f64)> {
        (self.holder != HolderKind::None && self.holder_diameter > 0.0).then_some((self.holder_diameter, self.holder_height.max(0.0)))
    }

    pub fn summary(&self) -> String {
        format!(
            "{} · {} × {} × {}",
            self.controller.label(),
            fmt(self.travel_x),
            fmt(self.travel_y),
            fmt(self.travel_z)
        )
    }

    pub fn post_settings(&self) -> PostSettings {
        let manual_spindle = self.spindle == SpindleKind::Manual;
        PostSettings {
            dialect: self.controller.dialect(),
            decimals: self.decimals.clamp(1, 6),
            arcs: self.arcs,
            line_numbers: self.line_numbers,
            comments: self.comments,
            spindle_delay: if manual_spindle { 0.0 } else { self.spindle_delay },
            linuxcnc_path_tolerance: self.linuxcnc_path_tolerance,
            wcs: if self.wcs.trim().is_empty() { "G54".into() } else { self.wcs.trim().to_string() },
            tool_change: self.tool_change,
            tool_change_pos: self.tool_change_pos,
            coolant_mist: self.coolant_mist,
            coolant_flood: self.coolant_flood,
            rpm_min: if manual_spindle { 0.0 } else { self.rpm_min },
            rpm_max: if manual_spindle { 0.0 } else { self.rpm_max },
            spindle_dial: self.spindle == SpindleKind::OnOff,
            header: self.header.clone(),
            footer: self.footer.clone(),
        }
    }

    pub fn extension(&self) -> &str {
        let e = self.extension.trim().trim_start_matches('.');
        if e.is_empty() { self.controller.dialect().extension() } else { e }
    }
}

fn fmt(v: f64) -> String {
    let t = format!("{v:.1}");
    t.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MachineLibrary {
    pub machines: Vec<Machine>,
    /// Identyfikator aktywnej maszyny.
    pub active: u32,
}

impl MachineLibrary {
    pub fn with_defaults() -> Self {
        let mut lib = MachineLibrary::default();
        let a = lib.add(Machine::default());
        lib.add(Machine {
            name: "Mini CNC 3018".into(),
            kind: MachineKind::MovingTable,
            controller: Controller::Grbl,
            travel_x: 300.0,
            travel_y: 180.0,
            travel_z: 45.0,
            max_feed_xy: 1500.0,
            max_feed_z: 500.0,
            rapid_xy: 2000.0,
            rapid_z: 600.0,
            rpm_min: 0.0,
            rpm_max: 10000.0,
            ..Machine::default()
        });
        lib.add(Machine {
            name: "Router 1325 (LinuxCNC)".into(),
            kind: MachineKind::SheetRouter,
            controller: Controller::LinuxCnc,
            travel_x: 2500.0,
            travel_y: 1300.0,
            travel_z: 200.0,
            max_feed_xy: 15000.0,
            max_feed_z: 5000.0,
            rapid_xy: 20000.0,
            rapid_z: 6000.0,
            spindle: SpindleKind::Vfd,
            tool_change: ToolChange::Automatic,
            holder: HolderKind::Er20,
            holder_diameter: 34.0,
            holder_height: 19.5,
            extension: "ngc".into(),
            ..Machine::default()
        });
        lib.active = a;
        lib
    }

    pub fn add(&mut self, mut m: Machine) -> u32 {
        m.id = self.machines.iter().map(|m| m.id).max().map_or(1, |x| x + 1);
        let id = m.id;
        self.machines.push(m);
        id
    }

    pub fn get(&self, id: u32) -> Option<&Machine> {
        self.machines.iter().find(|m| m.id == id)
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut Machine> {
        self.machines.iter_mut().find(|m| m.id == id)
    }

    /// Aktywna maszyna (pierwsza, jeśli wskazana nie istnieje).
    pub fn active(&self) -> Option<&Machine> {
        self.get(self.active).or(self.machines.first())
    }

    pub fn remove(&mut self, id: u32) {
        self.machines.retain(|m| m.id != id);
        if self.get(self.active).is_none() {
            self.active = self.machines.first().map_or(0, |m| m.id);
        }
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn macros_default_inactive_and_deletions_are_kept() {
        // stary plik bez makr: przykładowe, wszystkie nieaktywne
        let m: Machine = serde_json::from_str(r#"{"id": 1, "name": "Stara"}"#).unwrap();
        assert!(!m.macros.is_empty() && m.macros.iter().all(|x| !x.enabled));
        // usunięte makra nie wracają po zapisie i odczycie
        let empty = Machine { macros: Vec::new(), ..m.clone() };
        let back: Machine = serde_json::from_str(&serde_json::to_string(&empty).unwrap()).unwrap();
        assert!(back.macros.is_empty());
        // zmienione zostają zmienione
        let mut edited = m;
        edited.macros[0].gcode = "M8".into();
        edited.macros[0].enabled = true;
        let back: Machine = serde_json::from_str(&serde_json::to_string(&edited).unwrap()).unwrap();
        assert_eq!(back.macros[0], edited.macros[0]);
    }

    use super::*;

    #[test]
    fn old_machine_files_without_kind_still_load() {
        let m: Machine = serde_json::from_str(r#"{"id": 3, "name": "Stara", "travel_x": 500.0}"#).unwrap();
        assert_eq!((m.kind, m.travel_x, m.travel_y), (MachineKind::Gantry, 500.0, 400.0));
        let back: Machine = serde_json::from_str(&serde_json::to_string(&Machine { kind: MachineKind::BenchMill, ..m }).unwrap()).unwrap();
        assert_eq!(back.kind, MachineKind::BenchMill);
    }
}
