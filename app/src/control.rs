//! Zakładka „Sterowanie”: połączenie z maszyną GRBL / FluidNC kablem USB,
//! pozycja maszyny i konsola. Maszyną steruje osobny proces (`millwise --sender`,
//! crate `cam-cnc`) — okno tylko pokazuje jego stan i wysyła mu polecenia.
//!
//! Rozmiary przycisków i pól są dobrane pod ekran dotykowy (co najmniej 44 px).

use crate::icons::{self, Icon};
use crate::ui_kit;
use cam_cnc::client::{self, Client, Snapshot};
use cam_cnc::grbl::MachineState;
use cam_cnc::ports::{self, PortInfo};
use cam_cnc::proto::*;
use cam_i18n::tr;
use cam_post::{Controller, HomeCorner, Machine, ToolChange};
use eframe::egui::{self, Color32, RichText, Stroke};
use std::time::{Duration, Instant};

mod job;
pub use job::StripAction;

/// Prędkości portu do wyboru [bit/s]. GRBL i FluidNC domyślnie: 115200.
pub const BAUDS: [u32; 5] = [115200, 230400, 250000, 500000, 921600];

pub const BLUE: Color32 = Color32::from_rgb(61, 127, 224);
pub const GREEN: Color32 = Color32::from_rgb(70, 190, 110);
pub const AMBER: Color32 = Color32::from_rgb(224, 166, 61);
pub const RED: Color32 = Color32::from_rgb(224, 82, 77);
const GREY: Color32 = Color32::from_gray(130);

/// Kroki ruchu ręcznego [mm]; `None` = ruch ciągły (póki trzymasz przycisk).
const STEPS: [Option<f64>; 5] = [Some(0.01), Some(0.1), Some(1.0), Some(10.0), None];
/// Posuwy ruchu ręcznego XY do wyboru [mm/min] (ograniczone do maks. posuwu maszyny).
const JOG_FEEDS: [f64; 8] = [100.0, 250.0, 500.0, 1000.0, 1500.0, 2000.0, 3000.0, 5000.0];
/// Co ile okno potwierdza trzymanie przycisku ruchu ciągłego.
const JOG_KEEPALIVE: Duration = Duration::from_millis(150);
/// Jak długo widać „Cofnij” po zerowaniu.
const UNDO_FOR: Duration = Duration::from_secs(10);

/// Okno otwarte przyciskiem w zakładce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dialog {
    Probe,
    Home,
    Unlock,
    GoTo,
    ToolChangePos,
    /// Lista kontrolna przed startem programu.
    Start,
    StartFrom,
    Outline,
    /// Sterownik odrzucił linię programu.
    JobError,
    /// Koniec programu: gotowe, stop, alarm, zerwane połączenie, wynik sprawdzania.
    JobEnd,
}

/// Ustawienia okna sondy (pamiętane do zamknięcia programu).
struct ProbeForm {
    plate: f64,
    max_travel: f64,
    feed: f64,
    slow_feed: f64,
    set_zero: bool,
    /// Szybki dojazd (G0) nad płytkę przed szukaniem — tylko gdy zero Z leży na materiale.
    approach: bool,
    /// Zmiana narzędzia w programie: (stare narzędzie, nowe narzędzie).
    tools: Option<(Option<u32>, u32)>,
    /// Pomiar trwa (wysłany, czekamy na wynik).
    running: bool,
    result: Option<ProbeResult>,
    /// Ostatni wysłany pomiar: płytka, zjazd przy szukaniu i odjazd (do opisu wyniku).
    used_plate: f64,
    used_travel: f64,
    used_retract: f64,
}

/// Plan pomiaru sondą: szybki dojazd (Z w układzie przedmiotu i opis) i zjazd przy szukaniu.
struct ProbePlan {
    approach: Option<(f64, String)>,
    /// Opis, gdy dojazd jest włączony, ale niepotrzebny albo niemożliwy.
    note: Option<String>,
    max_travel: f64,
    /// Zjazd przycięty do tego, co zostało do dołu osi Z.
    clamped: bool,
}

/// Wysokość przycisku pod palec.
const TOUCH: f32 = 44.0;
const TOUCH_BIG: f32 = 56.0;
/// Kafelki (kwadratowe przyciski z ikoną) w lewej kolumnie: cztery w rzędzie.
const TILE_GAP: f32 = 6.0;

fn tile_side(ui: &egui::Ui) -> f32 {
    ((ui.available_width() - 3.0 * TILE_GAP) / 4.0).floor()
}

pub struct ControlTab {
    /// Gniazdo procesu sterującego.
    socket: std::path::PathBuf,
    /// Moduł włączony w ustawieniach (bez tego nie ma zakładki).
    pub enabled: bool,
    /// Łącz z maszyną po starcie programu.
    pub autoconnect: bool,
    client: Option<Client>,
    /// Ostatni stan (kopia z procesu sterującego, odświeżana co klatkę).
    snap: Snapshot,
    sender_error: Option<String>,
    ports: Vec<PortInfo>,
    ports_open: bool,
    /// Okno pomocy „brak dostępu do portu” (ścieżka portu).
    perm_help: Option<String>,
    /// Błąd połączenia, przy którym pomoc już się pokazała (żeby nie wracała co klatkę).
    seen_failure: Option<ConnState>,
    console_input: String,
    notice: Option<String>,
    /// Indeks w [`STEPS`] i posuw ruchu ręcznego XY [mm/min].
    step: usize,
    jog_feed: f64,
    /// Obroty do „Włącz wrzeciono” [obr/min] (0 = jeszcze nie ustawione).
    rpm: f64,
    /// Kierunek ruchu ciągłego, który trzymasz, i kiedy ostatnio potwierdzono.
    held: Option<[f64; 3]>,
    held_sent: Instant,
    /// Kierunek trzymany w tej klatce (przycisk albo klawisz).
    held_now: Option<[f64; 3]>,
    dialog: Option<Dialog>,
    probe: ProbeForm,
    /// Wysięg z oprawki narzędzi z biblioteki: numer T → mm (do szybkiego dojazdu sondy).
    pub tool_stickouts: std::collections::HashMap<u32, f64>,
    /// Bazowanie: 0 = wszystkie osie, 1 = Z, 2 = X, 3 = Y (tylko FluidNC).
    home_axes: usize,
    /// „Idź do X0 Y0”: zjedź na koniec do Z0.
    goto_z0: bool,
    /// Po zerowaniu: opis, polecenia cofające i kiedy.
    undo: Option<(String, Vec<String>, Instant)>,
    // --- program ---
    /// Rewizja ścieżek projektu, z której pochodzą `project_files`.
    project_key: Option<u64>,
    project_busy: bool,
    project_name: String,
    /// Pliki G-code projektu (przyrostek nazwy, linie) — kilka przy osobnych plikach na narzędzie albo stronę.
    project_files: Vec<(String, std::sync::Arc<Vec<String>>)>,
    project_error: Option<String>,
    project_pick: usize,
    /// Operacje i czas każdej strony projektu (klucz: wersja ścieżek).
    side_info: Option<(Option<u64>, Vec<(usize, f64)>)>,
    /// Źródło programu: 0 = projekt, 1 = plik G-code.
    source: usize,
    file: Option<(String, std::sync::Arc<Vec<String>>)>,
    /// Podgląd ostatnio pokazanego programu (klucz = adres linii).
    parsed: Option<(usize, std::sync::Arc<cam_cnc::gcode::Parsed>)>,
    /// Dolny panel: 0 = G-code, 1 = konsola.
    panel_tab: usize,
    /// Lista kontrolna przed startem (ustawienie programu).
    pub ask_start: bool,
    start_checks: [bool; 4],
    from_mode: usize,
    from_op: usize,
    from_line: f64,
    outline_h: f64,
    outline_feed: f64,
    last_job_state: Option<JobState>,
    /// Stop naciśnięty w tym oknie — po zatrzymaniu pokaż podsumowanie.
    stop_requested: bool,
    /// Zrzuty ekranu: uruchom program, gdy maszyna będzie gotowa (MILLWISE_OPEN=dialog=run).
    dev_autorun: bool,
    /// Następny program (zamrożony G-code projektu), gotowy do startu po bieżącym.
    next: Option<(String, std::sync::Arc<Vec<String>>)>,
    /// Pasek pracy po zakończeniu programu zamknięty przyciskiem OK.
    strip_dismissed: bool,
    /// Widok z góry: przybliżenie (1 = cały obszar, najdalej) i środek [mm] (None = środek obszaru).
    view_zoom: f64,
    /// Przesunięcie widoku na ekranie [px] (0 = środek obszaru).
    view_pan: egui::Vec2,
    /// Widok 3D (izometryczny) zamiast z góry; obrót wokół Z i pochylenie [rad].
    view_iso: bool,
    view_yaw: f64,
    view_pitch: f64,
    /// Czy przy ostatniej klatce znane było pole robocze (zmiana = widok od nowa).
    view_had_area: bool,
    /// Przybliżyć widok do modelu (półfabrykat i program) w następnej klatce.
    view_fit_model: bool,
    /// Numer ostatniej narysowanej klatki zakładki (przerwa = zakładkę otwarto ponownie).
    last_frame: u64,
    /// Kliknięto „Wróć do projektu” (okno przełącza zakładkę i zeruje).
    pub back: bool,
    /// Kliknięto „Zarządzaj makrami…” (okno otwiera Maszyny › Makra… i zeruje).
    pub open_macros: bool,
    /// Prośba o uwagę dla okna (program czeka albo się skończył).
    attention: Option<egui::UserAttentionType>,
    /// Okno „Zamknąć Millwise? Maszyna pracuje”.
    pub close_ask: bool,
    /// Diagnostyka połączenia w tle: wynik (ścieżka raportu) i bieżący krok.
    diag: Option<(std::sync::mpsc::Receiver<Result<std::path::PathBuf, String>>, std::sync::Arc<std::sync::Mutex<String>>)>,
}

fn notifier(ctx: &egui::Context) -> impl Fn() + Send + Clone + 'static {
    let c = ctx.clone();
    move || c.request_repaint()
}

/// Ręczna zmiana narzędzia, chyba że to FluidNC z automatyczną (M6 idzie do sterownika).
fn auto_tool_change(m: &Machine) -> bool {
    m.controller == Controller::FluidNc && m.tool_change == ToolChange::Automatic
}

pub fn state_label(s: MachineState) -> &'static str {
    match s {
        MachineState::Idle => tr!("BEZCZYNNA"),
        MachineState::Run => tr!("PRACA"),
        MachineState::Hold(_) => tr!("WSTRZYMANA"),
        MachineState::Jog => tr!("RUCH RĘCZNY"),
        MachineState::Alarm => tr!("ALARM"),
        MachineState::Door(_) => tr!("DRZWI OTWARTE"),
        MachineState::Check => tr!("SPRAWDZANIE"),
        MachineState::Home => tr!("BAZOWANIE"),
        MachineState::Sleep => tr!("UŚPIONA"),
        MachineState::Tool => tr!("ZMIANA NARZĘDZIA"),
        MachineState::Unknown => "—",
    }
}

pub fn state_color(s: MachineState) -> Color32 {
    match s {
        MachineState::Idle => GREEN,
        MachineState::Run | MachineState::Jog | MachineState::Home | MachineState::Check => BLUE,
        MachineState::Hold(_) | MachineState::Door(_) | MachineState::Tool | MachineState::Sleep => AMBER,
        MachineState::Alarm => RED,
        MachineState::Unknown => GREY,
    }
}

fn conn_error_text(e: &ConnError) -> String {
    match e {
        ConnError::NoAccess => tr!("Brak uprawnień do portu.").into(),
        ConnError::NotFound => tr!("Nie ma takiego portu — sprawdź kabel USB i czy sterownik ma zasilanie.").into(),
        ConnError::Busy => tr!("Port jest zajęty przez inny program.").into(),
        ConnError::InUse(p) => {
            tr!("Port ma otwarty inny program: {}. Zamknij go albo rozłącz w nim maszynę — inaczej odpowiedzi sterownika trafiają do niego.", p)
        }
        ConnError::NoResponse => {
            tr!("Sterownik nie odpowiada — sprawdź prędkość portu i czy maszyna jest włączona. To, co przyszło z portu, widać w zakładce Konsola.").into()
        }
        ConnError::Io(s) => tr!("Błąd portu: {}", s),
    }
}

fn refusal_text(r: &Refusal) -> String {
    match r {
        Refusal::NotConnected => tr!("Maszyna nie jest połączona.").into(),
        Refusal::Busy => tr!("Maszyna wykonuje program — najpierw go zatrzymaj.").into(),
        Refusal::AlreadyConnected { port } => tr!("Połączono już z inną maszyną ({}). Rozłącz ją najpierw.", port),
        Refusal::NoJob => tr!("Brak programu do wykonania.").into(),
        Refusal::NotIdle => tr!("Maszyna musi stać (stan Bezczynna), żeby to zrobić.").into(),
    }
}

/// Kropka w kolorze stanu i napis obok (czcionki programu nie mają znaku ●).
pub fn dot_label(ui: &mut egui::Ui, color: Color32, filled: bool, text: RichText) -> egui::Response {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
        if filled {
            ui.painter().circle_filled(r.center(), 4.5, color);
        } else {
            ui.painter().circle_stroke(r.center(), 4.0, Stroke::new(1.5, color));
        }
        ui.label(text);
    })
    .response
}

/// Przycisk pod palec: pełna szerokość albo `width`, wysokość `h`, opcjonalny kolor.
/// Szerokość jest stała — dłuższy napis łamie się na kolejne wiersze (przycisk rośnie
/// w dół), zamiast rozpychać kolumnę poza panel.
pub fn touch_button(ui: &mut egui::Ui, text: &str, color: Option<Color32>, enabled: bool, width: f32, h: f32) -> egui::Response {
    touch_icon_button(ui, None, text, color, enabled, width, h)
}

/// Kafelek pod palec (kwadrat albo szerszy): ikona u góry, napis (łamany) pod nią.
pub fn tile_button(ui: &mut egui::Ui, icon: Icon, text: &str, color: Option<Color32>, enabled: bool, size: egui::Vec2) -> egui::Response {
    let sense = if enabled { egui::Sense::click() } else { egui::Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let side = size.y;
    if ui.is_rect_visible(rect) {
        let v = if enabled { ui.style().interact(&resp) } else { &ui.style().visuals.widgets.noninteractive };
        let (fill, stroke) = match color {
            Some(c) if enabled => (c.gamma_multiply(0.45), Stroke::new(1.0, c)),
            _ => (if enabled { v.weak_bg_fill } else { ui.style().visuals.widgets.inactive.weak_bg_fill.gamma_multiply(0.6) }, v.bg_stroke),
        };
        let painter = ui.painter();
        painter.rect(rect, 6.0, fill, stroke, egui::StrokeKind::Inside);
        let mut ip = painter.clone();
        if !enabled {
            ip.multiply_opacity(0.4);
        }
        let isz = (side * 0.40).min(34.0);
        icons::draw(&ip, egui::Rect::from_center_size(egui::pos2(rect.center().x, rect.top() + 6.0 + isz / 2.0), egui::vec2(isz, isz)), icon);
        let tc = if enabled { v.text_color() } else { Color32::from_gray(110) };
        // napis wyśrodkowany, łamany do szerokości kafelka
        let mut job = egui::text::LayoutJob::simple(text.to_string(), egui::FontId::proportional(13.0), tc, size.x - 8.0);
        job.halign = egui::Align::Center;
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        let top = rect.top() + 10.0 + isz;
        let gpos = egui::pos2(rect.center().x, top + ((rect.bottom() - 4.0 - top) - galley.size().y).max(0.0) / 2.0);
        painter.galley(gpos, galley, tc);
    }
    resp
}

/// Przycisk pod palec z ikoną po lewej (jak `touch_button`).
pub fn touch_icon_button(ui: &mut egui::Ui, icon: Option<Icon>, text: &str, color: Option<Color32>, enabled: bool, width: f32, h: f32) -> egui::Response {
    let label = RichText::new(text).size(if h >= TOUCH_BIG { 16.0 } else { 15.0 });
    let b = match icon {
        Some(icon) => egui::Button::new((
            egui::Atom::paint(egui::vec2(22.0, 22.0), move |ui: &egui::Ui, args: egui::AtomPaintArgs| {
                let mut painter = ui.painter().clone();
                if !enabled {
                    painter.multiply_opacity(0.4);
                }
                icons::draw(&painter, args.rect, icon);
            }),
            label,
        )),
        None => egui::Button::new(label),
    };
    let mut b = b
        .wrap()
        .min_size(egui::vec2(width, h))
        .corner_radius(6.0);
    if let Some(c) = color {
        b = b.fill(c.gamma_multiply(0.45)).stroke(Stroke::new(1.0, c));
    }
    let width = width.min(ui.available_width()).max(1.0);
    ui.allocate_ui_with_layout(egui::vec2(width, h), egui::Layout::top_down_justified(egui::Align::Center), |ui| {
        ui.set_max_width(width);
        ui.add_enabled(enabled, b)
    })
    .inner
}

/// Przycisk makra z jego ikoną (gotową albo własnym obrazkiem).
pub fn touch_macro_button(ui: &mut egui::Ui, icon: &str, text: &str, enabled: bool, width: f32, h: f32) -> egui::Response {
    let label = RichText::new(text).size(if h >= TOUCH_BIG { 16.0 } else { 15.0 });
    let icon = icon.to_string();
    let b = egui::Button::new((
        egui::Atom::paint(egui::vec2(26.0, 26.0), move |ui: &egui::Ui, args: egui::AtomPaintArgs| {
            let mut painter = ui.painter().clone();
            if !enabled {
                painter.multiply_opacity(0.4);
            }
            crate::macro_icons::paint(ui, &painter, args.rect, &icon, Color32::WHITE);
        }),
        label,
    ))
    .wrap()
    .min_size(egui::vec2(width, h))
    .corner_radius(6.0)
    .fill(BLUE.gamma_multiply(0.45))
    .stroke(Stroke::new(1.0, BLUE));
    let width = width.min(ui.available_width()).max(1.0);
    ui.allocate_ui_with_layout(egui::vec2(width, h), egui::Layout::top_down_justified(egui::Align::Center), |ui| {
        ui.set_max_width(width);
        ui.add_enabled(enabled, b)
    })
    .inner
}

/// Pole robocze maszyny [x0, y0, x1, y1] w układzie maszyny: od punktu bazowania (0)
/// w stronę przeciwnego narożnika. To samo w układzie przedmiotu, gdy zero
/// przedmiotu leży w punkcie bazowania.
pub fn travel_from_home(m: &Machine) -> Option<[f64; 4]> {
    if m.travel_x <= 0.0 || m.travel_y <= 0.0 {
        return None;
    }
    let (left, front) = match m.home {
        HomeCorner::FrontLeft => (true, true),
        HomeCorner::FrontRight => (false, true),
        HomeCorner::BackLeft => (true, false),
        HomeCorner::BackRight => (false, false),
    };
    let span = |from_min: bool, t: f64| if from_min { (0.0, t) } else { (-t, 0.0) };
    let ((x0, x1), (y0, y1)) = (span(left, m.travel_x), span(front, m.travel_y));
    Some([x0, y0, x1, y1])
}

/// Adres połączenia: port maszyny; symulowana maszyna dostaje pole robocze,
/// narożnik bazowania i grubość płytki sondy z ustawień maszyny (żeby widok i pomiar
/// sondą zgadzały się z ustawieniami — płytka leży na materiale).
fn sim_address(m: &Machine) -> String {
    if !m.port.starts_with("sim:") || m.port.contains("travel=") {
        return m.port.clone();
    }
    let home = match m.home {
        HomeCorner::FrontLeft => "fl",
        HomeCorner::FrontRight => "fr",
        HomeCorner::BackLeft => "bl",
        HomeCorner::BackRight => "br",
    };
    let sep = if m.port.contains('?') { '&' } else { '?' };
    let plate = if m.probe_plate > 0.0 { m.probe_plate } else { 20.0 };
    format!("{}{sep}travel={},{},{}&home={home}&plate={plate}", m.port, m.travel_x, m.travel_y, m.travel_z)
}

/// Krótka nazwa portu do pokazania: `/dev/ttyUSB0`; stała nazwa z by-id tylko wtedy,
/// gdy urządzenia nie ma (wtedy jej koniec). Pełny opis jest w oknie wyboru portu.
pub fn port_label(port: &str) -> String {
    if port.starts_with("sim:") {
        return tr!("Symulowana maszyna").into();
    }
    if let Some(name) = port.strip_prefix("/dev/serial/by-id/") {
        return match std::fs::canonicalize(port) {
            Ok(real) => real.display().to_string(),
            Err(_) => name.trim_start_matches("usb-").chars().take(28).collect(),
        };
    }
    port.to_string()
}

impl ControlTab {
    pub fn new(enabled: bool, autoconnect: bool, ask_start: bool) -> Self {
        ControlTab {
            socket: cam_cnc::server::socket_path(),
            enabled,
            autoconnect,
            client: None,
            snap: Snapshot::default(),
            sender_error: None,
            ports: Vec::new(),
            ports_open: false,
            perm_help: None,
            seen_failure: None,
            console_input: String::new(),
            notice: None,
            step: 2,
            jog_feed: 2000.0,
            rpm: 0.0,
            held: None,
            held_sent: Instant::now(),
            held_now: None,
            dialog: None,
            probe: ProbeForm {
                plate: 0.0,
                max_travel: 80.0,
                feed: 200.0,
                slow_feed: 25.0,
                set_zero: true,
                approach: false,
                tools: None,
                running: false,
                result: None,
                used_plate: 0.0,
                used_travel: 0.0,
                used_retract: 5.0,
            },
            tool_stickouts: std::collections::HashMap::new(),
            home_axes: 0,
            goto_z0: false,
            undo: None,
            project_key: None,
            project_busy: false,
            project_name: String::new(),
            project_files: Vec::new(),
            project_error: None,
            project_pick: 0,
            side_info: None,
            source: 0,
            file: None,
            parsed: None,
            panel_tab: 0,
            ask_start,
            start_checks: [false; 4],
            from_mode: 0,
            from_op: 0,
            from_line: 1.0,
            outline_h: 0.0,
            outline_feed: 1500.0,
            last_job_state: None,
            stop_requested: false,
            dev_autorun: false,
            next: None,
            strip_dismissed: false,
            view_zoom: 1.0,
            view_pan: egui::Vec2::ZERO,
            view_iso: false,
            view_yaw: -0.6,
            view_pitch: 0.75,
            view_had_area: false,
            view_fit_model: true,
            last_frame: 0,
            back: false,
            open_macros: false,
            attention: None,
            close_ask: false,
            diag: None,
        }
    }

    /// Podłącza się do działającego już procesu sterującego (np. program pracuje
    /// od poprzedniego uruchomienia okna). Nowego procesu nie uruchamia.
    pub fn attach(&mut self, ctx: &egui::Context) {
        if self.client.is_none() {
            if let Ok(c) = Client::connect(&self.socket, notifier(ctx)) {
                self.client = Some(c);
            }
        }
    }

    /// Połączenie z procesem sterującym; uruchamia go, gdy nie działa.
    fn client(&mut self, ctx: &egui::Context) -> Option<&Client> {
        if self.client.as_ref().is_some_and(|c| {
            let s = c.state();
            !s.alive && s.seq > 0
        }) {
            self.client = None; // proces sterujący się zakończył
        }
        if self.client.is_none() {
            let res = match client::sender_exe() {
                Some(exe) => Client::connect_or_spawn(&self.socket, &exe, notifier(ctx)),
                None => Err(std::io::Error::other(tr!("nie wiadomo, gdzie jest program"))),
            };
            match res {
                Ok(c) => {
                    self.client = Some(c);
                    self.sender_error = None;
                }
                Err(e) => self.sender_error = Some(tr!("Nie udało się uruchomić procesu sterującego: {}", e)),
            }
        }
        self.client.as_ref()
    }

    fn send(&mut self, ctx: &egui::Context, req: Request) {
        if let Some(c) = self.client(ctx) {
            if let Err(e) = c.send(&req) {
                self.sender_error = Some(tr!("Proces sterujący nie odpowiada: {}", e));
                self.client = None;
            }
        }
    }

    /// Odświeża kopię stanu z procesu sterującego (raz na klatkę).
    pub fn refresh(&mut self) {
        let Some(c) = &self.client else {
            if self.snap.alive || self.snap.conn != ConnState::Disconnected {
                self.snap = Snapshot::default();
            }
            return;
        };
        let mut s = c.state();
        if let Some(r) = s.refused.take() {
            self.notice = Some(refusal_text(&r));
        }
        if let Some(r) = s.probe_result.take() {
            self.probe.running = false;
            self.probe.result = Some(r);
        }
        if s.seq != self.snap.seq {
            self.snap = s.clone();
        }
        drop(s);
        // brak uprawnień: pomoc pokazuje się sama, raz na nieudaną próbę
        if let ConnState::Failed { port, error: ConnError::NoAccess } = &self.snap.conn {
            if self.seen_failure.as_ref() != Some(&self.snap.conn) {
                self.perm_help = Some(port.clone());
            }
        }
        if matches!(self.snap.conn, ConnState::Failed { .. } | ConnState::Lost { .. }) {
            if self.seen_failure.as_ref() != Some(&self.snap.conn) {
                self.panel_tab = 1; // konsola: co przyszło z portu
            }
            self.seen_failure = Some(self.snap.conn.clone());
        }
        self.job_transitions();
    }

    /// Maszyna połączona (albo łączenie trwa) — aktywnej maszyny nie wolno zmienić.
    pub fn locks_machine(&self) -> bool {
        matches!(self.snap.conn, ConnState::Connected { .. } | ConnState::Connecting { .. })
    }

    pub fn job_active(&self) -> bool {
        self.snap.job.as_ref().is_some_and(|j| j.state.is_active())
    }

    /// Kolor kropki przy zakładce.
    pub fn dot_color(&self) -> Color32 {
        match &self.snap.conn {
            ConnState::Connected { .. } => state_color(self.snap.status.state),
            ConnState::Connecting { .. } => BLUE,
            ConnState::Failed { .. } | ConnState::Lost { .. } => RED,
            ConnState::Disconnected => GREY,
        }
    }

    /// Połącz z maszyną (port i prędkość zapisane przy maszynie).
    pub fn connect(&mut self, ctx: &egui::Context, m: &Machine) {
        if m.port.trim().is_empty() {
            self.open_ports();
            return;
        }
        self.seen_failure = None;
        let req = Request::Connect { port: sim_address(m), baud: m.baud, auto_tool_change: auto_tool_change(m) };
        self.send(ctx, req);
    }

    /// Po starcie programu: podłącz się do pracującego procesu; połącz maszynę,
    /// jeśli tak ustawiono.
    pub fn startup(&mut self, ctx: &egui::Context, m: &Machine) {
        if !self.enabled {
            return;
        }
        self.attach(ctx);
        if self.autoconnect && !m.port.is_empty() && m.controller != Controller::LinuxCnc {
            std::thread::sleep(std::time::Duration::from_millis(100));
            self.refresh();
            if !self.locks_machine() {
                self.connect(ctx, m);
            }
        }
    }

    /// Dla zrzutów ekranu (MILLWISE_OPEN=dialog=probe|home|unlock|goto|tcpos).
    pub fn dev_dialog(&mut self, name: &str) {
        if name == "iso" {
            self.view_iso = true; // widok 3D (zrzuty ekranu)
            return;
        }
        if name == "macros" {
            self.panel_tab = 2; // karta „Makra” (zrzuty ekranu)
            return;
        }
        self.dialog = match name {
            "probe" | "probefast" => {
                self.probe.plate = 20.0;
                self.probe.approach = name == "probefast";
                self.probe.tools = (name == "probefast").then_some((Some(1), 2));
                Some(Dialog::Probe)
            }
            "home" => Some(Dialog::Home),
            "unlock" => Some(Dialog::Unlock),
            "goto" => Some(Dialog::GoTo),
            "tcpos" => Some(Dialog::ToolChangePos),
            "start" => Some(Dialog::Start),
            "startfrom" => Some(Dialog::StartFrom),
            "outline" => {
                self.outline_h = 5.0;
                Some(Dialog::Outline)
            }
            "run" => {
                self.dev_autorun = true;
                None
            }
            _ => None,
        };
    }

    /// Dla zrzutów ekranu (MILLWISE_OPEN=ports).
    pub fn dev_open_ports(&mut self) {
        self.open_ports();
    }

    fn open_ports(&mut self) {
        self.ports = ports::list_ports();
        self.ports_open = true;
    }

    /// Cała zakładka. Zwraca true, gdy zmieniono port lub prędkość maszyny (zapisać).
    /// `stock`: półfabrykat z góry i jego grubość [mm] (góra materiału = Z0).
    pub fn ui(&mut self, ui: &mut egui::Ui, m: &mut Machine, stock: Option<(cam_geom::Aabb2, f64)>) -> bool {
        let ctx = ui.ctx().clone();
        // zakładka otwarta ponownie — podgląd od nowa przybliżony do modelu
        let frame_nr = ctx.cumulative_frame_nr();
        if frame_nr > self.last_frame + 1 {
            self.view_fit_model = true;
        }
        self.last_frame = frame_nr;
        self.refresh();
        let mut changed = false;
        egui::Panel::left("ctl_left").resizable(false).exact_size(350.0).show(ui, |ui| {
            // na dole kolumny: powrót do projektu (jak „Zamknij symulację”)
            let full = ui.available_rect_before_wrap();
            let rb = egui::Rect::from_min_max(egui::pos2(full.left(), full.bottom() - TOUCH_BIG - 4.0), egui::pos2(full.right(), full.bottom() - 4.0));
            let back = egui::Button::new((
                egui::Atom::paint(egui::vec2(26.0, 26.0), |ui: &egui::Ui, args: egui::AtomPaintArgs| icons::draw(ui.painter(), args.rect, Icon::Back)),
                RichText::new(tr!("Wróć do projektu")).strong().color(Color32::WHITE).size(16.0),
            ))
                .fill(Color32::from_rgb(61, 127, 224))
                .corner_radius(8.0);
            if ui.put(rb, back).clicked() {
                self.back = true;
            }
            ui.scope_builder(egui::UiBuilder::new().max_rect(egui::Rect::from_min_max(full.min, egui::pos2(full.right(), rb.top() - 8.0))), |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(6.0);
                changed |= self.connection_card(ui, &ctx, m);
                ui.add_space(8.0);
                self.position_card(ui, &ctx, m);
                ui.add_space(8.0);
                self.machine_card(ui, &ctx, m);
            });
            });
        });
        egui::Panel::right("ctl_right").resizable(false).exact_size(450.0).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(6.0);
                self.jog_card(ui, &ctx, m);
                ui.add_space(4.0);
                self.spindle_card(ui, &ctx, m);
                ui.add_space(4.0);
                self.overrides_card(ui, &ctx);
            });
        });
        self.jog_keys(&ctx, m);
        self.jog_keepalive(&ctx, m);
        egui::Panel::bottom("ctl_program").resizable(false).exact_size(385.0).show(ui, |ui| {
            self.program_panel(ui, &ctx, m);
        });
        let prog = self.parsed(m).map(|(s, p)| (self.done_lines(&s).unwrap_or(0), p));
        egui::CentralPanel::default().show(ui, |ui| {
            let rect = ui.available_rect_before_wrap();
            self.work_view(ui, rect, m, stock, prog);
        });
        self.pause_box(&ctx, m);
        self.job_keys(&ctx);
        changed |= self.ports_window(&ctx, m);
        self.perm_window(&ctx);
        self.dialogs(&ctx, m);
        self.undo_toast(&ctx);
        if let Some(n) = self.notice.clone() {
            let mut open = true;
            egui::Window::new(tr!("Sterowanie"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_TOP, [0.0, 80.0])
                .show(&ctx, |ui| {
                    ui.label(RichText::new(n).size(15.0).color(AMBER));
                    if touch_button(ui, "OK", None, true, 120.0, TOUCH).clicked() {
                        open = false;
                    }
                });
            if !open {
                self.notice = None;
            }
        }
        changed
    }

    fn connection_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, m: &mut Machine) -> bool {
        let mut changed = false;
        let conn = self.snap.conn.clone();
        let connected = matches!(conn, ConnState::Connected { .. });
        let linuxcnc = m.controller == Controller::LinuxCnc;
        let accent = if linuxcnc {
            AMBER
        } else {
            match &conn {
                ConnState::Connected { .. } if self.snap.status.state == MachineState::Alarm => RED,
                ConnState::Connected { .. } => GREEN,
                ConnState::Failed { .. } | ConnState::Lost { .. } => RED,
                _ => BLUE,
            }
        };
        ui_kit::accent_card(ui, accent, |ui| {
            ui.horizontal(|ui| {
                ui_kit::title(ui, tr!("Połączenie"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (t, c, filled) = match &conn {
                        ConnState::Connected { .. } => (tr!("połączona"), GREEN, true),
                        ConnState::Connecting { .. } => (tr!("łączenie…"), BLUE, false),
                        _ => (tr!("rozłączona"), GREY, false),
                    };
                    dot_label(ui, c, filled, RichText::new(t).small().color(c));
                });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("Maszyna")).color(ui_kit::LABEL));
                ui.add(egui::Label::new(RichText::new(format!("{} · {}", m.name, m.controller.label())).size(15.0).strong()).wrap());
            })
            .response
            .on_hover_text(if self.locks_machine() {
                tr!("Rozłącz, aby zmienić maszynę")
            } else {
                tr!("Aktywna maszyna — zmienisz ją w menu Maszyny")
            });
            ui.add_space(6.0);

            if linuxcnc {
                ui.label(
                    RichText::new(tr!(
                        "Ta maszyna używa LinuxCNC — Millwise steruje tylko GRBL i FluidNC. Wybierz inną maszynę albo uruchom plik G-code w LinuxCNC."
                    ))
                    .color(AMBER),
                );
                return;
            }

            if connected || matches!(conn, ConnState::Connecting { .. }) {
                let busy = self.job_active();
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), TOUCH), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if touch_button(ui, tr!("Rozłącz"), None, !busy, 120.0, TOUCH)
                        .on_disabled_hover_text(tr!("Najpierw zatrzymaj program"))
                        .clicked()
                    {
                        self.send(ctx, Request::Disconnect);
                    }
                });
                if let ConnState::Connecting { .. } = &conn {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new(tr!("Czekam na odpowiedź sterownika…")).color(BLUE));
                    });
                    ui.label(RichText::new(tr!("Płytki z ESP32 (FluidNC) po otwarciu portu startują kilka sekund.")).small().color(ui_kit::LABEL));
                    ui.ctx().request_repaint_after(Duration::from_millis(250));
                }
                if let ConnState::Connected { port, baud, firmware } = &conn {
                    let fw = if firmware.fluidnc { format!("FluidNC {}", firmware.version) } else { format!("GRBL {}", firmware.version) };
                    let via = if port.starts_with("sim:") { String::new() } else { "USB · ".into() };
                    ui.label(RichText::new(format!("{via}{} · {baud} · {fw}", port_label(port))).small().color(ui_kit::LABEL));
                }
                return;
            }

            // wybór portu: duże pole, dotknięcie otwiera listę; pola portu i prędkości
            // w jednej kolumnie, tej samej szerokości
            let label_w = 72.0;
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(egui::vec2(label_w, TOUCH), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.label(RichText::new(tr!("Port USB")).color(ui_kit::LABEL));
                });
                let text = if m.port.is_empty() { tr!("wybierz port…").to_string() } else { port_label(&m.port) };
                let w = ui.available_width();
                if touch_button(ui, &text, None, true, w, TOUCH).on_hover_text(tr!("Lista portów USB")).clicked() {
                    self.open_ports();
                }
            });
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(egui::vec2(label_w, TOUCH), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.label(RichText::new(tr!("Prędkość")).color(ui_kit::LABEL));
                });
                ui.spacing_mut().interact_size.y = TOUCH;
                // pełna szerokość (zewnętrzna) — równo z polem portu
                egui::ComboBox::from_id_salt("ctl_baud")
                    .width(ui.available_width())
                    .height(300.0)
                    .selected_text(RichText::new(format!("{} bit/s", m.baud)).size(15.0))
                    .show_ui(ui, |ui| {
                        for b in BAUDS {
                            let r = ui.add(egui::Button::selectable(m.baud == b, RichText::new(format!("{b} bit/s")).size(15.0)).min_size(egui::vec2(200.0, 40.0)));
                            if r.clicked() && m.baud != b {
                                m.baud = b;
                                changed = true;
                            }
                        }
                    });
            });
            ui.add_space(6.0);
            if touch_button(ui, tr!("Połącz"), Some(BLUE), self.diag.is_none(), ui.available_width(), TOUCH_BIG).clicked() {
                self.connect(ctx, m);
            }
            match &conn {
                ConnState::Failed { error, .. } => {
                    ui.label(RichText::new(conn_error_text(error)).color(RED));
                    if *error == ConnError::NoAccess && ui.link(tr!("Jak to naprawić?")).clicked() {
                        self.perm_help = Some(m.port.clone());
                    }
                }
                ConnState::Lost { error, .. } => {
                    ui.label(RichText::new(tr!("Połączenie zerwane: {}", error)).color(RED));
                }
                _ => {
                    ui.label(RichText::new(tr!("Kabel USB. Port i prędkość zapamiętuje ta maszyna.")).small().color(ui_kit::LABEL));
                }
            }
            if let Some(e) = &self.sender_error {
                ui.label(RichText::new(e).color(RED));
            }
            ui.add_space(4.0);
            self.diag_ui(ui, m);
        });
        changed
    }

    /// Diagnostyka połączenia: przycisk, postęp, wynik (ścieżka raportu).
    fn diag_ui(&mut self, ui: &mut egui::Ui, m: &Machine) {
        if let Some((rx, step)) = &self.diag {
            match rx.try_recv() {
                Ok(res) => {
                    self.notice = Some(match res {
                        Ok(p) => tr!("Raport diagnostyki zapisano w pliku:\n{}\n\nWyślij go autorowi programu (np. w zgłoszeniu na GitHubie).", p.display()),
                        Err(e) => tr!("Diagnostyka nie powiodła się: {}", e),
                    });
                    self.diag = None;
                }
                Err(_) => {
                    let s = step.lock().map(|s| s.clone()).unwrap_or_default();
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.add(egui::Label::new(RichText::new(tr!("Diagnostyka trwa (około minuty): {}", s)).color(BLUE)).wrap());
                    });
                    ui.ctx().request_repaint_after(Duration::from_millis(300));
                    return;
                }
            }
        }
        let port = (!m.port.is_empty() && !m.port.starts_with("sim:")).then(|| m.port.clone());
        if ui
            .add(egui::Button::new(RichText::new(tr!("Diagnostyka połączenia…")).size(14.0)).min_size(egui::vec2(ui.available_width(), 36.0)))
            .on_hover_text(tr!("Sprawdza system, uprawnienia i port, rozmawia z płytką kilkoma sposobami (bez ruchu maszyny) i zapisuje raport do pliku w katalogu domowym."))
            .clicked()
        {
            let (tx, rx) = std::sync::mpsc::channel();
            let step = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
            let s2 = step.clone();
            let baud = m.baud;
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let res = cam_cnc::diag::run_to_file(port.as_deref(), baud, &|t| {
                    if let Ok(mut s) = s2.lock() {
                        *s = t.to_string();
                    }
                    ctx.request_repaint();
                });
                let _ = tx.send(res.map_err(|e| e.to_string()));
                ctx.request_repaint();
            });
            self.diag = Some((rx, step));
        }
    }

    fn position_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, m: &Machine) {
        let connected = self.snap.conn.is_connected();
        let can_zero = self.can_move() && self.snap.status.state.is_idle();
        let mut zero: Option<&'static str> = None;
        let st = self.snap.status.clone();
        ui_kit::card(ui, |ui| {
            ui_kit::title(ui, tr!("Pozycja"));
            ui.vertical_centered(|ui| {
                let (label, color) = if connected { (state_label(st.state), state_color(st.state)) } else { (tr!("ROZŁĄCZONA"), GREY) };
                egui::Frame::new()
                    .fill(color.gamma_multiply(0.2))
                    .stroke(Stroke::new(1.0, color))
                    .corner_radius(5.0)
                    .inner_margin(egui::Margin::symmetric(12, 4))
                    .show(ui, |ui| ui.label(RichText::new(label).size(16.0).strong().color(color)));
            });
            if connected && st.state == MachineState::Alarm {
                if let Some(a) = self.snap.last_alarm {
                    ui.label(RichText::new(alarm_text(a)).color(RED));
                }
            }
            ui.add_space(6.0);
            for (i, axis) in ["X", "Y", "Z"].iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(*axis).size(22.0).strong().color(Color32::WHITE));
                    let v = st.wpos.filter(|_| connected).map_or("—".to_string(), |w| format!("{:.3}", w[i]));
                    let color = if st.state == MachineState::Alarm { RED } else { Color32::from_rgb(232, 240, 255) };
                    egui::Frame::new()
                        .fill(Color32::from_rgb(20, 21, 24))
                        .stroke(Stroke::new(1.0, Color32::from_rgb(48, 52, 58)))
                        .corner_radius(4.0)
                        .inner_margin(egui::Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width() - 70.0);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(v).monospace().size(26.0).strong().color(color));
                            });
                        });
                    let names = ["X0", "Y0", "Z0"];
                    if touch_button(ui, names[i], None, can_zero, 58.0, TOUCH)
                        .on_hover_text(tr!("Zero tej osi w bieżącym miejscu"))
                        .clicked()
                    {
                        zero = Some(["X", "Y", "Z"][i]);
                    }
                });
                if let Some(mp) = st.mpos.filter(|_| connected) {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        ui.label(RichText::new(tr!("maszyna {}", format!("{:.3}", mp[i]))).monospace().small().color(ui_kit::LABEL));
                    });
                }
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = TILE_GAP;
                let side = egui::vec2(((ui.available_width() - 2.0 * TILE_GAP) / 3.0).floor(), tile_side(ui));
                if tile_button(ui, Icon::ZeroBL, tr!("Zero XY"), None, can_zero, side).clicked() {
                    zero = Some("XY");
                }
                if tile_button(ui, Icon::ZeroXYZ, tr!("Zero XYZ"), None, can_zero, side).clicked() {
                    zero = Some("XYZ");
                }
                if tile_button(ui, Icon::GoZero, tr!("Idź do X0 Y0"), None, can_zero, side)
                    .on_hover_text(tr!("Szybki ruch do zera przedmiotu, najpierw w górę na bezpieczną wysokość"))
                    .clicked()
                {
                    self.dialog = Some(Dialog::GoTo);
                }
            });
            ui.add_space(4.0);
            if connected {
                ui.label(
                    RichText::new(tr!("Posuw {} mm/min · obroty {} obr/min", format!("{:.0}", st.feed), format!("{:.0}", st.rpm)))
                        .small()
                        .color(ui_kit::LABEL),
                );
                ui.horizontal_wrapped(|ui| {
                    for (pin, name) in [('X', tr!("Krańc. X")), ('Y', tr!("Krańc. Y")), ('Z', tr!("Krańc. Z")), ('P', tr!("Sonda")), ('D', tr!("Drzwi"))] {
                        let on = st.pins.contains(pin);
                        let c = if on { AMBER } else { Color32::from_gray(70) };
                        dot_label(ui, c, true, RichText::new(name).small().color(if on { c } else { ui_kit::LABEL }));
                    }
                });
            }
        });
        if let Some(axes) = zero {
            self.set_zero(ctx, m, axes);
        }
    }

    /// Konsola: historia i pole polecenia; `h` — wysokość historii.
    fn console_body(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, h: f32) {
        let connected = self.snap.conn.is_connected();
        egui::Frame::new().fill(Color32::from_rgb(18, 19, 21)).corner_radius(4.0).inner_margin(6.0).show(ui, |ui| {
            ui.set_height(h - 12.0);
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                for l in &self.snap.console {
                    let (prefix, color) = match l.kind {
                        LineKind::Sent => ("> ", Color32::from_rgb(143, 183, 240)),
                        LineKind::Received => ("", Color32::from_rgb(127, 196, 143)),
                        LineKind::Error => ("", Color32::from_rgb(239, 123, 118)),
                        LineKind::Alarm => ("", RED),
                    };
                    ui.label(RichText::new(format!("{prefix}{}", l.text)).monospace().color(color));
                }
            });
        });
        ui.add_space(4.0);
        let mut send = None;
        ui.horizontal(|ui| {
            let w = ui.available_width() - 4.0 * (64.0 + 8.0) - 110.0;
            let r = ui.add_enabled(
                connected,
                egui::TextEdit::singleline(&mut self.console_input)
                    .hint_text(tr!("polecenie, np. $$ albo G0 X0 Y0"))
                    .font(egui::FontId::monospace(15.0))
                    .min_size(egui::vec2(w.max(120.0), TOUCH))
                    .desired_width(w.max(120.0))
                    .align(egui::Align2::LEFT_CENTER),
            );
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (touch_button(ui, tr!("Wyślij"), None, connected, 100.0, TOUCH).clicked() || enter) && !self.console_input.trim().is_empty() {
                send = Some(std::mem::take(&mut self.console_input));
                if enter {
                    r.request_focus();
                }
            }
            for (cmd, hint) in [("$$", tr!("ustawienia sterownika")), ("$#", tr!("układy współrzędnych i ostatni pomiar sondą")), ("$G", tr!("bieżące tryby G-code")), ("$I", tr!("wersja sterownika"))] {
                if touch_button(ui, cmd, None, connected, 64.0, TOUCH).on_hover_text(hint).clicked() {
                    send = Some(cmd.to_string());
                }
            }
        });
        if let Some(line) = send {
            self.send(ctx, Request::Command { line });
        }
    }

    /// Widok z góry w układzie przedmiotu: półfabrykat, zero, położenie narzędzia.
    /// Pole robocze maszyny w układzie przedmiotu [x0, y0, x1, y1]: tylko przy połączeniu,
    /// z przesunięcia układu (WCO). Pozycja maszynowa 0 to punkt bazowania (tak ustawiają
    /// GRBL i FluidNC), a pole biegnie od niego w stronę przeciwnego narożnika: baza z lewej
    /// → X od 0 do skoku, z prawej → od −skoku do 0; z przodu → Y od 0, z tyłu → do 0.
    pub(crate) fn machine_area(&self, m: &Machine) -> Option<[f64; 4]> {
        if !self.snap.conn.is_connected() {
            return None;
        }
        let wco = self.snap.status.wco?;
        let [ax0, ay0, ax1, ay1] = travel_from_home(m)?;
        Some([ax0 - wco[0], ay0 - wco[1], ax1 - wco[0], ay1 - wco[1]])
    }

    fn work_view(&mut self, ui: &mut egui::Ui, rect: egui::Rect, m: &Machine, stock: Option<(cam_geom::Aabb2, f64)>, prog: Option<(usize, std::sync::Arc<cam_cnc::gcode::Parsed>)>) {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::from_rgb(22, 24, 27));
        let tool = self.snap.status.wpos.filter(|_| self.snap.conn.is_connected());
        let area = self.machine_area(m);
        let iso = self.view_iso;
        // obszar do pokazania [mm]: XY jak dotąd, Z od stołu (spód materiału) do góry ruchów
        // obszar do pokazania [mm]: przy połączeniu — pole robocze maszyny (cały widok =
        // zakres pracy, dalej się nie oddala); bez niego — półfabrykat, program i narzędzie
        let (mut x0, mut y0, mut x1, mut y1) = (-20.0f64, -20.0f64, 120.0f64, 80.0f64);
        let (mut z0, mut z1) = (0.0f64, 10.0f64);
        if let Some([ax0, ay0, ax1, ay1]) = area {
            (x0, y0, x1, y1) = (ax0 - 10.0, ay0 - 10.0, ax1 + 10.0, ay1 + 10.0);
        }
        // nowe pole robocze (połączenie) — widok od nowa na cały zakres pracy
        if area.is_some() != self.view_had_area {
            self.view_had_area = area.is_some();
            self.view_fit_model = true;
        }
        let fixed = area.is_some();
        if let Some((b, t)) = stock.filter(|_| !fixed) {
            x0 = x0.min(b.min.x - 15.0);
            y0 = y0.min(b.min.y - 15.0);
            x1 = x1.max(b.max.x + 15.0);
            y1 = y1.max(b.max.y + 15.0);
            z0 = z0.min(-t);
        }
        if let Some((_, t)) = stock {
            z0 = z0.min(-t);
        }
        if let Some((lo, hi)) = prog.as_ref().and_then(|(_, p)| p.bounds).filter(|_| !fixed) {
            x0 = x0.min(lo[0] - 10.0);
            y0 = y0.min(lo[1] - 10.0);
            x1 = x1.max(hi[0] + 10.0);
            y1 = y1.max(hi[1] + 10.0);
            z0 = z0.min(lo[2]);
            z1 = z1.max(hi[2]);
        }
        if let Some((lo, hi)) = prog.as_ref().and_then(|(_, p)| p.bounds).filter(|_| fixed) {
            z0 = z0.min(lo[2]);
            z1 = z1.max(hi[2]);
        }
        if let Some(t) = tool.filter(|_| !fixed) {
            x0 = x0.min(t[0] - 20.0);
            y0 = y0.min(t[1] - 20.0);
            x1 = x1.max(t[0] + 20.0);
            y1 = y1.max(t[1] + 20.0);
            z0 = z0.min(t[2]);
            z1 = z1.max(t[2] + 30.0);
        }
        // stół: spód materiału (albo najniższy punkt programu)
        let z_table = z0;
        // rzut: obrót wokół Z (yaw), potem pochylenie (pitch: 90° = z góry)
        let (yaw, pitch) = if iso { (self.view_yaw, self.view_pitch) } else { (0.0, std::f64::consts::FRAC_PI_2) };
        let (sy, cy) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let mid = [(x0 + x1) / 2.0, (y0 + y1) / 2.0, (z0 + z1) / 2.0];
        let proj = move |x: f64, y: f64, z: f64| -> (f64, f64) {
            let (x, y, z) = (x - mid[0], y - mid[1], z - mid[2]);
            let xr = x * cy - y * sy;
            let yr = x * sy + y * cy;
            (xr, -(z * cp + yr * sp))
        };
        let (mut u0, mut u1, mut v0, mut v1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for x in [x0, x1] {
            for y in [y0, y1] {
                for z in [z0, z1] {
                    let (u, v) = proj(x, y, z);
                    (u0, u1, v0, v1) = (u0.min(u), u1.max(u), v0.min(v), v1.max(v));
                }
            }
        }
        // margines: u góry i u dołu przyciski widoku
        let inner = egui::Rect::from_min_max(rect.min + egui::vec2(30.0, 62.0), rect.max - egui::vec2(30.0, 62.0));
        let (du, dv) = ((u1 - u0).max(1.0), (v1 - v0).max(1.0));
        let k_fit = (inner.width() as f64 / du).min(inner.height() as f64 / dv);
        // przybliżanie: kółko / dwa palce wokół wskaźnika; przeciąganie: z góry przesuwa,
        // w 3D obraca (prawym przyciskiem przesuwa); dwuklik = cały obszar.
        // Najdalej cały obszar (pole robocze), najbliżej 1 mm ≈ 60 px.
        let max_zoom = (60.0 / k_fit).max(1.0);
        let resp = ui.interact(rect, egui::Id::unique("ctl_view"), egui::Sense::click_and_drag());
        let center = inner.center();
        let (uc, vc) = ((u0 + u1) / 2.0, (v0 + v1) / 2.0);
        // model: półfabrykat (z grubością) i program — prostokąt na ekranie przy zoom 1
        let model_box = {
            let mut bx: Option<([f64; 3], [f64; 3])> = stock.map(|(b, t)| ([b.min.x, b.min.y, -t], [b.max.x, b.max.y, 0.0]));
            if let Some((lo, hi)) = prog.as_ref().and_then(|(_, p)| p.cut_bounds.or(p.bounds)) {
                bx = Some(match bx {
                    Some((a, b)) => ([a[0].min(lo[0]), a[1].min(lo[1]), a[2].min(lo[2])], [b[0].max(hi[0]), b[1].max(hi[1]), b[2].max(hi[2])]),
                    None => (lo, hi),
                });
            }
            bx.map(|(lo, hi)| {
                let (mut a0, mut a1, mut b0, mut b1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
                for x in [lo[0], hi[0]] {
                    for y in [lo[1], hi[1]] {
                        for z in [lo[2], hi[2]] {
                            let (u, v) = proj(x, y, z);
                            (a0, a1, b0, b1) = (a0.min(u), a1.max(u), b0.min(v), b1.max(v));
                        }
                    }
                }
                (a0, a1, b0, b1)
            })
        };
        let fit_model = |zoom: &mut f64, pan: &mut egui::Vec2| {
            if let Some((a0, a1, b0, b1)) = model_box {
                let (w, h) = ((a1 - a0).max(5.0) * k_fit, (b1 - b0).max(5.0) * k_fit);
                *zoom = (0.8 * (inner.width() as f64 / w).min(inner.height() as f64 / h)).clamp(1.0, max_zoom);
                let k = k_fit * *zoom;
                *pan = -egui::vec2((((a0 + a1) / 2.0 - uc) * k) as f32, (((b0 + b1) / 2.0 - vc) * k) as f32);
            } else {
                *zoom = 1.0;
                *pan = egui::Vec2::ZERO;
            }
        };
        let mut zoom = self.view_zoom.clamp(1.0, max_zoom);
        let mut pan = self.view_pan;
        if std::mem::take(&mut self.view_fit_model) {
            fit_model(&mut zoom, &mut pan);
        }
        if resp.hovered() {
            let (scroll, pinch, pointer) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta(), i.pointer.hover_pos()));
            let f = pinch as f64 * (scroll as f64 * 0.002).exp();
            if (f - 1.0).abs() > 1e-6 {
                let new_zoom = (zoom * f).clamp(1.0, max_zoom);
                // punkt pod wskaźnikiem zostaje w miejscu
                if let Some(p) = pointer {
                    let r = (new_zoom / zoom) as f32;
                    let s = p - center;
                    pan = s - (s - pan) * r;
                }
                zoom = new_zoom;
            }
        }
        if resp.dragged() {
            let d = resp.drag_delta();
            if iso && !resp.dragged_by(egui::PointerButton::Secondary) {
                self.view_yaw += d.x as f64 * 0.01;
                self.view_pitch = (self.view_pitch + d.y as f64 * 0.01).clamp(0.1, std::f64::consts::FRAC_PI_2);
            } else {
                pan += d;
            }
        }
        if resp.double_clicked() {
            zoom = 1.0;
            pan = egui::Vec2::ZERO;
        }
        // przesunięcie: środek widoku zawsze w obszarze (każdy jego punkt da się wyśrodkować)
        let k = k_fit * zoom;
        // (obszar to pole robocze razem z modelem — model poza polem też da się obejrzeć)
        let (mut pu0, mut pu1, mut pv0, mut pv1) = (u0, u1, v0, v1);
        if let Some((a0, a1, b0, b1)) = model_box {
            (pu0, pu1, pv0, pv1) = (pu0.min(a0), pu1.max(a1), pv0.min(b0), pv1.max(b1));
        }
        pan = egui::vec2(
            pan.x.clamp(((uc - pu1) * k) as f32, ((uc - pu0) * k) as f32),
            pan.y.clamp(((vc - pv1) * k) as f32, ((vc - pv0) * k) as f32),
        );
        self.view_zoom = zoom;
        self.view_pan = pan;
        let to3 = |x: f64, y: f64, z: f64| {
            let (u, v) = proj(x, y, z);
            center + pan + egui::vec2(((u - uc) * k) as f32, ((v - vc) * k) as f32)
        };
        // w widoku z góry siatka i zarysy leżą na Z 0 (bez znaczenia), w 3D — na stole
        let zg = if iso { z_table } else { 0.0 };
        let to = |x: f64, y: f64| to3(x, y, zg);
        // siatka: najdrobniejszy krok, przy którym linie są co najmniej 8 px od siebie
        let step = [1.0, 5.0, 10.0, 50.0, 100.0].into_iter().find(|s| k * s >= 8.0).unwrap_or(500.0);
        let grid = Stroke::new(1.0, Color32::from_rgb(32, 36, 41));
        let mut g = (x0 / step).floor() * step;
        while g <= x1 {
            painter.line_segment([to(g, y0), to(g, y1)], grid);
            g += step;
        }
        let mut g = (y0 / step).floor() * step;
        while g <= y1 {
            painter.line_segment([to(x0, g), to(x1, g)], grid);
            g += step;
        }
        if let Some([ax0, ay0, ax1, ay1]) = area {
            // zarys pola roboczego: linia przerywana i opis w rogu
            let c = Color32::from_rgb(200, 160, 70);
            let (a, b, cc, d) = (to(ax0, ay0), to(ax1, ay0), to(ax1, ay1), to(ax0, ay1));
            for (p, q) in [(a, b), (b, cc), (cc, d), (d, a)] {
                painter.extend(egui::Shape::dashed_line(&[p, q], Stroke::new(1.5, c), 8.0, 5.0));
            }
            painter.text(
                d + egui::vec2(6.0, 4.0),
                egui::Align2::LEFT_TOP,
                tr!("pole robocze {} × {} mm", num(m.travel_x), num(m.travel_y)),
                egui::FontId::proportional(12.0),
                c,
            );
        }
        if let Some((b, t)) = stock {
            let fill = Color32::from_rgb(43, 47, 53);
            let edge = Stroke::new(1.0, Color32::from_rgb(69, 75, 84));
            if iso {
                // bryła półfabrykatu: ściany (dalsze najpierw), potem krawędzie
                let (bx0, by0, bx1, by1, zt, zb) = (b.min.x, b.min.y, b.max.x, b.max.y, 0.0, -t);
                let faces = [
                    [(bx0, by0, zb), (bx1, by0, zb), (bx1, by0, zt), (bx0, by0, zt)],
                    [(bx1, by0, zb), (bx1, by1, zb), (bx1, by1, zt), (bx1, by0, zt)],
                    [(bx1, by1, zb), (bx0, by1, zb), (bx0, by1, zt), (bx1, by1, zt)],
                    [(bx0, by1, zb), (bx0, by0, zb), (bx0, by0, zt), (bx0, by1, zt)],
                ];
                // ściana widoczna, gdy jej wierzchołki idą zgodnie z ruchem wskazówek zegara na ekranie
                for f in faces {
                    let pts: Vec<egui::Pos2> = f.iter().map(|&(x, y, z)| to3(x, y, z)).collect();
                    let area2: f32 = (0..4).map(|i| { let (a, b) = (pts[i], pts[(i + 1) % 4]); a.x * b.y - b.x * a.y }).sum();
                    if area2 < 0.0 {
                        painter.add(egui::Shape::convex_polygon(pts, Color32::from_rgb(34, 37, 42), edge));
                    }
                }
                let top: Vec<egui::Pos2> = [(bx0, by0), (bx1, by0), (bx1, by1), (bx0, by1)].iter().map(|&(x, y)| to3(x, y, zt)).collect();
                painter.add(egui::Shape::convex_polygon(top, fill, edge));
            } else {
                let r = egui::Rect::from_two_pos(to(b.min.x, b.min.y), to(b.max.x, b.max.y));
                painter.rect(r, 2.0, fill, edge, egui::StrokeKind::Inside);
            }
        }
        if let Some((done, p)) = &prog {
            if iso {
                self.paint_program(&painter, p, *done, &to3);
            } else {
                self.paint_program(&painter, p, *done, &|x, y, _| to(x, y));
            }
        }
        let o = if iso { to3(0.0, 0.0, 0.0) } else { to(0.0, 0.0) };
        let axis = |x: f64, y: f64, z: f64| if iso { to3(x, y, z) } else { to(x, y) };
        painter.line_segment([o, axis(20.0, 0.0, 0.0)], Stroke::new(2.0, Color32::from_rgb(224, 80, 80)));
        painter.line_segment([o, axis(0.0, 20.0, 0.0)], Stroke::new(2.0, GREEN));
        if iso {
            painter.line_segment([o, to3(0.0, 0.0, 20.0)], Stroke::new(2.0, Color32::from_rgb(90, 140, 240)));
        }
        painter.circle_filled(o, 5.0, Color32::WHITE);
        painter.text(o + egui::vec2(-6.0, 8.0), egui::Align2::RIGHT_TOP, if iso { "X0 Y0 Z0" } else { "X0 Y0" }, egui::FontId::proportional(12.0), ui_kit::LABEL);
        if let Some(t) = tool {
            let c = Color32::from_rgb(255, 90, 90);
            if iso {
                // narzędzie: trzonek od czubka w górę i cień na stole
                let tip = to3(t[0], t[1], t[2]);
                let shadow = to3(t[0], t[1], z_table);
                painter.line_segment([shadow, tip], Stroke::new(1.0, c.gamma_multiply(0.4)));
                painter.circle_stroke(shadow, 6.0, Stroke::new(1.0, c.gamma_multiply(0.4)));
                painter.line_segment([tip, to3(t[0], t[1], t[2] + 25.0)], Stroke::new(5.0, Color32::from_rgb(190, 195, 205)));
                painter.circle(tip, 5.0, c, Stroke::new(1.5, Color32::WHITE));
            } else {
                let p = to(t[0], t[1]);
                painter.circle(p, 10.0, c.gamma_multiply(0.2), Stroke::new(2.0, c));
                painter.line_segment([p - egui::vec2(16.0, 0.0), p + egui::vec2(16.0, 0.0)], Stroke::new(1.5, c));
                painter.line_segment([p - egui::vec2(0.0, 16.0), p + egui::vec2(0.0, 16.0)], Stroke::new(1.5, c));
            }
        }
        let title = if iso {
            tr!("Widok 3D · układ przedmiotu (zero X0 Y0 Z0) · siatka {} mm na stole", format!("{step:.0}"))
        } else {
            tr!("Widok z góry · układ przedmiotu (zero X0 Y0) · siatka {} mm", format!("{step:.0}"))
        };
        painter.text(rect.left_top() + egui::vec2(12.0, 10.0), egui::Align2::LEFT_TOP, title, egui::FontId::proportional(12.0), ui_kit::LABEL);
        painter.text(
            rect.left_bottom() + egui::vec2(12.0, -10.0),
            egui::Align2::LEFT_BOTTOM,
            if iso {
                tr!("kółko / dwa palce = przybliż · przeciągnij = obróć · prawy przycisk = przesuń · dwuklik = cały obszar")
            } else {
                tr!("kółko / dwa palce = przybliż · przeciągnij = przesuń · dwuklik = cały obszar")
            },
            egui::FontId::proportional(11.0),
            ui_kit::LABEL,
        );
        // przyciski pod palec: w prawym górnym rogu rodzaj widoku, w dolnym −, +, cały obszar
        let size = egui::vec2(44.0, 44.0);
        // `selected`: None = zwykły przycisk, Some = przełącznik rodzaju widoku
        let put = |ui: &mut egui::Ui, r: egui::Rect, text: &str, enabled: bool, selected: Option<bool>| {
            let t = RichText::new(text).size(if text.chars().count() > 1 { 14.0 } else { 20.0 });
            let b = match selected {
                Some(on) => egui::Button::selectable(on, t),
                None => egui::Button::new(t),
            }
            .corner_radius(6.0);
            ui.put(r, |ui: &mut egui::Ui| ui.add_enabled(enabled, b)).clicked()
        };
        let top_y = rect.top() + 8.0;
        let r3d = egui::Rect::from_min_size(egui::pos2(rect.right() - 10.0 - 70.0, top_y), egui::vec2(70.0, size.y));
        let rtop = egui::Rect::from_min_size(egui::pos2(r3d.left() - 4.0 - 90.0, top_y), egui::vec2(90.0, size.y));
        let mut reset_view = false;
        if put(ui, rtop, tr!("Z góry"), true, Some(!iso)) && iso {
            self.view_iso = false;
            reset_view = true;
        }
        if put(ui, r3d, "3D", true, Some(iso)) && !iso {
            self.view_iso = true;
            reset_view = true;
        }
        let mut x = rect.right() - 10.0;
        let y = rect.bottom() - 10.0 - size.y;
        let mut next = |w: f32| {
            x -= w;
            let r = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, size.y));
            x -= 6.0;
            r
        };
        let (rf, rm, ri, ro) = (next(110.0), next(100.0), next(size.x), next(size.x));
        let zoomed = zoom > 1.0 + 1e-9 || pan != egui::Vec2::ZERO;
        let fit = put(ui, rf, tr!("Cały obszar"), zoomed, None);
        let to_model = put(ui, rm, tr!("Do modelu"), model_box.is_some(), None);
        let zoom_in = put(ui, ri, "+", zoom < max_zoom, None);
        let zoom_out = put(ui, ro, "−", zoom > 1.0 + 1e-9, None);
        if fit {
            self.view_zoom = 1.0;
            self.view_pan = egui::Vec2::ZERO;
        }
        if reset_view || to_model {
            self.view_fit_model = true;
        }
        if zoom_in || zoom_out {
            let nz = if zoom_in { (zoom * 1.5).min(max_zoom) } else { (zoom / 1.5).max(1.0) };
            // przybliżenie wokół środka widoku
            self.view_pan = pan * (nz / zoom) as f32;
            self.view_zoom = nz;
        }
        if fit || zoom_in || zoom_out || reset_view || to_model {
            ui.ctx().request_repaint();
        }
    }

    /// Lista portów USB. Zwraca true, gdy wybrano port (zapisać maszynę).
    fn ports_window(&mut self, ctx: &egui::Context, m: &mut Machine) -> bool {
        if !self.ports_open {
            return false;
        }
        let mut open = true;
        let mut picked: Option<String> = None;
        let mut rescan = false;
        egui::Window::new(tr!("Port USB maszyny"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(640.0)
            .show(ctx, |ui| {
                ui.set_width(640.0);
                if self.ports.is_empty() {
                    ui.label(RichText::new(tr!("Nie znaleziono portu USB. Podłącz kabel, włącz zasilanie sterownika i szukaj ponownie.")).size(15.0).color(AMBER));
                }
                let mut rows: Vec<(String, String, String, bool)> = self
                    .ports
                    .iter()
                    .map(|p| {
                        let key = p.by_id.clone().unwrap_or_else(|| p.path.clone());
                        let desc = if p.description.is_empty() { tr!("urządzenie USB").to_string() } else { p.description.clone() };
                        (key, p.path.clone(), desc, p.accessible)
                    })
                    .collect();
                let sim = if m.controller == Controller::FluidNc { cam_cnc::ports::SIM_FLUIDNC } else { cam_cnc::ports::SIM_GRBL };
                rows.push((sim.to_string(), tr!("Symulowana maszyna").into(), tr!("bez maszyny — do nauki i sprawdzenia programu").into(), true));
                for (key, path, desc, ok) in rows {
                    let selected = m.port == key || (key.starts_with("sim:") && m.port.starts_with("sim:"));
                    let fill = if selected { BLUE.gamma_multiply(0.3) } else { Color32::from_rgb(38, 41, 46) };
                    let resp = egui::Frame::new()
                        .fill(fill)
                        .stroke(Stroke::new(1.0, if selected { BLUE } else { Color32::from_rgb(58, 63, 71) }))
                        .corner_radius(8.0)
                        .inner_margin(egui::Margin::symmetric(14, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.set_min_height(40.0);
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(&path).size(16.0).strong().color(Color32::WHITE));
                                    ui.label(RichText::new(&desc).small().color(ui_kit::LABEL));
                                });
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if !ok {
                                        ui.label(RichText::new(tr!("brak uprawnień")).color(RED));
                                    }
                                });
                            });
                        })
                        .response
                        .interact(egui::Sense::click());
                    if resp.clicked() {
                        if ok {
                            picked = Some(key);
                        } else {
                            self.perm_help = Some(path);
                        }
                    }
                    ui.add_space(4.0);
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new(tr!("Millwise zapamiętuje stałą nazwę portu z /dev/serial/by-id/, więc port nie zmieni się po przełożeniu kabla do innego gniazda."))
                        .small()
                        .color(ui_kit::LABEL),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if touch_button(ui, tr!("Szukaj ponownie"), None, true, 200.0, TOUCH).clicked() {
                        rescan = true;
                    }
                });
            });
        if rescan {
            self.ports = ports::list_ports();
        }
        let mut changed = false;
        if let Some(p) = picked {
            if m.port != p {
                m.port = p;
                changed = true;
            }
            self.ports_open = false;
        }
        if !open {
            self.ports_open = false;
        }
        changed
    }

    fn perm_window(&mut self, ctx: &egui::Context) {
        let Some(port) = self.perm_help.clone() else { return };
        let mut open = true;
        let cmd = "sudo usermod -aG dialout $USER";
        egui::Window::new(tr!("Brak dostępu do portu {}", port_label(&port)))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(600.0);
                ui.label(RichText::new(tr!("Linux nie pozwala temu użytkownikowi otwierać portów szeregowych.")).size(15.0).color(RED));
                ui.add_space(6.0);
                ui.label(tr!("Dodaj się do grupy dialout, a potem wyloguj i zaloguj ponownie:"));
                ui.horizontal(|ui| {
                    egui::Frame::new().fill(Color32::from_rgb(17, 18, 20)).corner_radius(6.0).inner_margin(10.0).show(ui, |ui| {
                        ui.label(RichText::new(cmd).monospace().size(15.0));
                    });
                    if touch_button(ui, tr!("Kopiuj"), None, true, 100.0, TOUCH).clicked() {
                        ui.ctx().copy_text(cmd.to_string());
                    }
                });
                ui.add_space(6.0);
                ui.label(
                    RichText::new(tr!(
                        "Port znika zaraz po podłączeniu płytki z CH340 (Ubuntu)? Zabiera go usługa dla monitorów brajlowskich — pomaga: sudo apt remove brltty"
                    ))
                    .small()
                    .color(ui_kit::LABEL),
                );
            });
        if !open {
            self.perm_help = None;
        }
    }

    /// Znaczek stanu w pasku menu (po prawej), gdy maszyna jest połączona.
    pub fn menu_chip(&self, ui: &mut egui::Ui, machine_name: &str) {
        if !self.snap.conn.is_connected() {
            return;
        }
        let st = self.snap.status.state;
        dot_label(ui, state_color(st), true, RichText::new(format!("{machine_name} — {}", state_label(st).to_lowercase())).small().color(ui_kit::LABEL));
    }
}

/// Opis alarmu GRBL / FluidNC dla użytkownika.
pub fn alarm_text(code: u32) -> String {
    match code {
        1 => tr!("Alarm 1: zadziałał wyłącznik krańcowy w trakcie ruchu — pozycja niepewna, zbazuj maszynę.").into(),
        2 => tr!("Alarm 2: ruch poza polem roboczym (limity programowe).").into(),
        3 => tr!("Alarm 3: reset w trakcie ruchu — pozycja mogła się zgubić, zbazuj maszynę.").into(),
        4 => tr!("Alarm 4: sonda była zwarta przed pomiarem.").into(),
        5 => tr!("Alarm 5: sonda nie dotknęła płytki.").into(),
        6 => tr!("Alarm 6: bazowanie przerwane resetem.").into(),
        7 => tr!("Alarm 7: bazowanie przerwane — otwarte drzwi.").into(),
        8 => tr!("Alarm 8: bazowanie — nie udało się zjechać z krańcówki.").into(),
        9 => tr!("Alarm 9: bazowanie — nie znaleziono krańcówki.").into(),
        10 => tr!("Alarm 10: bazowanie — druga krańcówka osi podwójnej nie zadziałała.").into(),
        n => tr!("Alarm {}", n),
    }
}

/// Numer układu współrzędnych dla G10 (G54 = 1 … G59 = 6).
fn wcs_p(m: &Machine) -> u8 {
    m.wcs.trim().trim_start_matches(['G', 'g']).parse::<u8>().ok().filter(|n| (54..=59).contains(n)).map_or(1, |n| n - 53)
}

fn wcs_name(m: &Machine) -> String {
    format!("G{}", 53 + wcs_p(m))
}

fn num(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_string() }
}

/// Lista kroków z numerami w kółkach (okna sondy, bazowania...).
fn steps(ui: &mut egui::Ui, items: &[String]) {
    for (i, t) in items.iter().enumerate() {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
            ui.painter().circle(r.center(), 13.0, Color32::from_rgb(46, 50, 56), Stroke::new(1.0, Color32::from_rgb(74, 80, 88)));
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, format!("{}", i + 1), egui::FontId::proportional(14.0), Color32::WHITE);
            ui.label(RichText::new(t).size(15.0));
        });
        ui.add_space(2.0);
    }
}

/// Pole liczby pod palec: [−] wartość [+], wartość można też wpisać.
fn pm_row(ui: &mut egui::Ui, label: &str, v: &mut f64, step: f64, range: std::ops::RangeInclusive<f64>, unit: &str, note: &str) {
    ui.horizontal(|ui| {
        ui.add_sized([190.0, TOUCH], egui::Label::new(RichText::new(label).size(15.0)));
        if touch_button(ui, "−", None, *v > *range.start(), 52.0, TOUCH).clicked() {
            *v = (*v - step).max(*range.start());
        }
        ui.add_sized(
            [120.0, TOUCH],
            egui::DragValue::new(v).range(range.clone()).speed(step / 4.0).max_decimals(2).custom_formatter(|n, _| num(n)),
        );
        if touch_button(ui, "+", None, *v < *range.end(), 52.0, TOUCH).clicked() {
            *v = (*v + step).min(*range.end());
        }
        ui.vertical(|ui| {
            ui.label(RichText::new(unit).color(ui_kit::LABEL));
            if !note.is_empty() {
                ui.label(RichText::new(note).small().color(ui_kit::LABEL));
            }
        });
    });
}

/// Przełącznik z kilku przycisków w rzędzie (wybór jednej opcji).
fn segmented(ui: &mut egui::Ui, options: &[String], selected: &mut usize, enabled: bool, h: f32) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let w = (ui.available_width() - 4.0 * (options.len() as f32 - 1.0)) / options.len() as f32;
        for (i, o) in options.iter().enumerate() {
            let on = *selected == i;
            let b = egui::Button::selectable(on, RichText::new(o).size(15.0)).min_size(egui::vec2(w, h));
            if ui.add_enabled(enabled, b).clicked() && !on {
                *selected = i;
                changed = true;
            }
        }
    });
    changed
}

/// Strzałka narysowana na przycisku (czcionka nie ma strzałek ukośnych).
fn paint_arrow(p: &egui::Painter, c: egui::Pos2, dir: egui::Vec2, color: Color32) {
    let d = dir.normalized();
    let tip = c + d * 16.0;
    let tail = c - d * 16.0;
    let s = Stroke::new(3.0, color);
    p.line_segment([tail, tip], s);
    let n = egui::vec2(-d.y, d.x);
    p.line_segment([tip, tip - d * 9.0 + n * 7.0], s);
    p.line_segment([tip, tip - d * 9.0 - n * 7.0], s);
}

impl ControlTab {
    /// Połączona i nie wykonuje programu (pauza programu pozwala na ruch ręczny).
    fn can_move(&self) -> bool {
        let blocked = self.snap.job.as_ref().is_some_and(|j| j.state.is_active() && !matches!(j.state, JobState::Paused(_)));
        self.snap.conn.is_connected() && !blocked
    }

    pub(super) fn command(&mut self, ctx: &egui::Context, lines: &[String]) {
        self.send(ctx, Request::Command { line: lines.join("\n") });
    }

    /// Zero osi w bieżącym miejscu (G10 L20) z możliwością cofnięcia (G10 L2 ze starym przesunięciem).
    fn set_zero(&mut self, ctx: &egui::Context, m: &Machine, axes: &str) {
        let st = self.snap.status.clone();
        let Some(w) = st.wpos else { return };
        let p = wcs_p(m);
        let mut cmd = format!("G10L20P{p}");
        let mut undo = format!("G10L2P{p}");
        let mut was = Vec::new();
        for a in axes.chars() {
            let i = match a {
                'X' => 0,
                'Y' => 1,
                _ => 2,
            };
            cmd.push_str(&format!("{a}0"));
            if let Some(wco) = st.wco {
                undo.push_str(&format!("{a}{}", num(wco[i])));
            }
            was.push(format!("{a} {:.3}", w[i]));
        }
        self.command(ctx, &[cmd]);
        let undo = if st.wco.is_some() { vec![undo] } else { Vec::new() };
        self.undo = Some((tr!("Zero {} ustawione ({}) · było {}", axes, wcs_name(m), was.join("  ")), undo, Instant::now()));
    }

    fn undo_toast(&mut self, ctx: &egui::Context) {
        let Some((text, cmds, t)) = self.undo.clone() else { return };
        if t.elapsed() > UNDO_FOR {
            self.undo = None;
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(500));
        let mut undo = false;
        let mut close = false;
        egui::Area::new(egui::Id::unique("ctl_undo"))
            .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -300.0])
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).stroke(Stroke::new(1.0, GREEN)).inner_margin(10.0).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&text).size(15.0));
                        if !cmds.is_empty() && touch_button(ui, tr!("Cofnij"), None, true, 110.0, TOUCH).clicked() {
                            undo = true;
                        }
                        if touch_button(ui, "OK", None, true, 60.0, TOUCH).clicked() {
                            close = true;
                        }
                    });
                });
            });
        if undo {
            self.command(ctx, &cmds);
        }
        if undo || close {
            self.undo = None;
        }
    }

    fn machine_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, m: &Machine) {
        let st = self.snap.status.state;
        let ok = self.can_move();
        let alarm = st == MachineState::Alarm;
        let idle = st.is_idle();
        let mut open = None;
        let mut unlock_now = false;
        ui_kit::card(ui, |ui| {
            ui_kit::title(ui, tr!("Maszyna"));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = TILE_GAP;
                let side = egui::Vec2::splat(tile_side(ui));
                if tile_button(ui, Icon::Home, tr!("Bazowanie"), None, ok && (idle || alarm), side)
                    .on_hover_text(tr!("$H — jazda do wyłączników krańcowych; po niej pozycja maszyny jest pewna"))
                    .clicked()
                {
                    open = Some(Dialog::Home);
                }
                let c = if alarm { Some(RED) } else { None };
                if tile_button(ui, Icon::Unlock, tr!("Odblokuj"), c, ok && alarm, side).clicked() {
                    if self.snap.last_alarm.is_some() {
                        open = Some(Dialog::Unlock);
                    } else {
                        unlock_now = true; // alarm po starcie: maszyna czeka na $H albo $X
                    }
                }
                if tile_button(ui, Icon::ProbeZ, tr!("Sonda Z"), None, ok && idle, side)
                    .on_hover_text(tr!("Pomiar wysokości narzędzia płytką i zero Z"))
                    .clicked()
                {
                    open = Some(Dialog::Probe);
                }
                let has_pos = m.tool_change_pos.is_some();
                if tile_button(ui, Icon::ToolChange, tr!("Zmiana narzędzia"), None, ok && idle && has_pos, side)
                    .on_hover_text(tr!("Jazda do pozycji zmiany narzędzia"))
                    .on_disabled_hover_text(if has_pos {
                        tr!("Maszyna musi stać")
                    } else {
                        tr!("Ustaw pozycję w Maszyny › Maszyny… › Zmiana narzędzia")
                    })
                    .clicked()
                {
                    open = Some(Dialog::ToolChangePos);
                }
            });
        });
        if unlock_now {
            self.command(ctx, &["$X".into()]);
        }
        if let Some(d) = open {
            if d == Dialog::Probe {
                self.open_probe(m, None);
            }
            self.dialog = Some(d);
        }
    }

    /// Posuw ruchu ręcznego dla kierunku: Z nie szybciej niż maks. posuw Z maszyny.
    fn feed_for(&self, m: &Machine, dir: [f64; 3]) -> f64 {
        let f = self.jog_feed.min(m.max_feed_xy.max(100.0));
        if dir[2] != 0.0 && dir[0] == 0.0 && dir[1] == 0.0 { f.min(m.max_feed_z.max(50.0)) } else { f }
    }

    fn jog_step(&mut self, ctx: &egui::Context, m: &Machine, dir: [f64; 3], step: f64) {
        let feed = self.feed_for(m, dir);
        self.send(ctx, Request::Jog { x: dir[0] * step, y: dir[1] * step, z: dir[2] * step, feed });
    }

    fn jog_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, m: &Machine) {
        let st = self.snap.status.state;
        let enabled = self.can_move() && matches!(st, MachineState::Idle | MachineState::Jog);
        let step = STEPS[self.step];
        let mut pressed: Option<[f64; 3]> = None;
        let mut clicked: Option<[f64; 3]> = None;
        let mut cancel = false;
        let mut safe_z = false;
        ui_kit::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui_kit::title(ui, tr!("Ruch ręczny"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let hint = if step.is_none() { tr!("ruch trwa, póki trzymasz przycisk") } else { tr!("strzałki · PgUp/PgDn = Z") };
                    ui.label(RichText::new(hint).small().color(ui_kit::LABEL));
                });
            });
            // kwadratowe pola pod palec
            let size = egui::vec2(84.0, 84.0);
            // (etykieta, kierunek); pusta etykieta = strzałka ukośna
            let rows: [[(&str, [f64; 3]); 3]; 3] = [
                [("", [-1.0, 1.0, 0.0]), ("Y+", [0.0, 1.0, 0.0]), ("", [1.0, 1.0, 0.0])],
                [("X−", [-1.0, 0.0, 0.0]), ("", [0.0; 3]), ("X+", [1.0, 0.0, 0.0])],
                [("", [-1.0, -1.0, 0.0]), ("Y−", [0.0, -1.0, 0.0]), ("", [1.0, -1.0, 0.0])],
            ];
            let z_col = [("Z+", Some([0.0, 0.0, 1.0])), ("", None), ("Z−", Some([0.0, 0.0, -1.0]))];
            for (ri, row) in rows.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.add_space(((ui.available_width() - (4.0 * size.x + 3.0 * 8.0 + 14.0)) / 2.0).max(0.0));
                    for &(label, dir) in row {
                        let stop = dir == [0.0; 3];
                        let text = if stop { tr!("stop") } else { label };
                        let b = egui::Button::new(RichText::new(text).size(if stop { 14.0 } else { 22.0 }).strong())
                            .min_size(size)
                            .corner_radius(10.0);
                        let r = ui.add_enabled(enabled || (stop && self.snap.conn.is_connected()), b);
                        if label.is_empty() && !stop {
                            let c = if enabled { Color32::WHITE } else { Color32::from_gray(90) };
                            paint_arrow(ui.painter(), r.rect.center(), egui::vec2(dir[0] as f32, -dir[1] as f32), c);
                        }
                        if stop {
                            if r.clicked() {
                                cancel = true;
                            }
                        } else if step.is_some() {
                            if r.clicked() {
                                clicked = Some(dir);
                            }
                        } else if r.is_pointer_button_down_on() {
                            pressed = Some(dir);
                        }
                    }
                    ui.add_space(6.0);
                    let (label, dir) = z_col[ri];
                    match dir {
                        Some(dir) => {
                            let b = egui::Button::new(RichText::new(label).size(22.0).strong()).min_size(size).corner_radius(10.0).fill(Color32::from_rgb(42, 49, 64));
                            let r = ui.add_enabled(enabled, b);
                            if step.is_some() {
                                if r.clicked() {
                                    clicked = Some(dir);
                                }
                            } else if r.is_pointer_button_down_on() {
                                pressed = Some(dir);
                            }
                        }
                        None => {
                            let b = egui::Button::new(RichText::new(tr!("Z\nbezpieczne")).size(13.0)).min_size(size).corner_radius(10.0).fill(Color32::from_rgb(42, 49, 64));
                            if ui
                                .add_enabled(enabled && st.is_idle(), b)
                                .on_hover_text(tr!("Z w górę do bezpiecznej wysokości z ustawień maszyny"))
                                .clicked()
                            {
                                safe_z = true;
                            }
                        }
                    }
                });
            }
            ui.add_space(8.0);
            ui_kit::title(ui, tr!("Krok [mm]"));
            let opts: Vec<String> = STEPS.iter().map(|s| s.map_or(tr!("ciągły").to_string(), num)).collect();
            let mut sel = self.step;
            if segmented(ui, &opts, &mut sel, true, TOUCH) {
                self.step = sel;
            }
            ui.add_space(6.0);
            let feeds: Vec<f64> = JOG_FEEDS.iter().copied().filter(|&f| f <= m.max_feed_xy.max(JOG_FEEDS[0])).collect();
            let idx = feeds.iter().position(|&f| f >= self.jog_feed).unwrap_or(feeds.len() - 1);
            self.jog_feed = feeds[idx];
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("Posuw XY")).color(ui_kit::LABEL));
                if touch_button(ui, "−", None, idx > 0, 48.0, TOUCH).clicked() {
                    self.jog_feed = feeds[idx - 1];
                }
                egui::Frame::new().fill(Color32::from_rgb(20, 21, 24)).corner_radius(4.0).inner_margin(egui::Margin::symmetric(10, 10)).show(ui, |ui| {
                    ui.set_width(110.0);
                    ui.vertical_centered(|ui| ui.label(RichText::new(format!("{:.0}", self.jog_feed)).monospace().size(17.0).strong()));
                });
                if touch_button(ui, "+", None, idx + 1 < feeds.len(), 48.0, TOUCH).clicked() {
                    self.jog_feed = feeds[idx + 1];
                }
                let zf = self.feed_for(m, [0.0, 0.0, 1.0]);
                ui.label(RichText::new(format!("mm/min\nZ: {zf:.0}")).small().color(ui_kit::LABEL));
            });
        });
        if cancel {
            self.send(ctx, Request::JogCancel);
        }
        if let (Some(d), Some(s)) = (clicked, step) {
            self.jog_step(ctx, m, d, s);
        }
        if safe_z {
            if let Some(w) = self.snap.status.wpos {
                if w[2] < m.safe_z {
                    self.command(ctx, &[format!("G90G0Z{}", num(m.safe_z))]);
                }
            }
        }
        if pressed.is_some() {
            self.held_now = pressed;
        }
    }

    /// Klawiatura w zakładce: strzałki = X/Y, PgUp/PgDn = Z, Esc = stop ruchu.
    fn jog_keys(&mut self, ctx: &egui::Context, m: &Machine) {
        if ctx.egui_wants_keyboard_input() || !self.can_move() {
            return;
        }
        use egui::Key;
        let keys = [
            (Key::ArrowLeft, [-1.0, 0.0, 0.0]),
            (Key::ArrowRight, [1.0, 0.0, 0.0]),
            (Key::ArrowUp, [0.0, 1.0, 0.0]),
            (Key::ArrowDown, [0.0, -1.0, 0.0]),
            (Key::PageUp, [0.0, 0.0, 1.0]),
            (Key::PageDown, [0.0, 0.0, -1.0]),
        ];
        let (down, pressed, esc) = ctx.input(|i| {
            let mut down = [0.0f64; 3];
            let mut pressed = Vec::new();
            for (k, d) in keys {
                if i.key_down(k) {
                    for a in 0..3 {
                        down[a] += d[a];
                    }
                }
                if i.key_pressed(k) {
                    pressed.push(d);
                }
            }
            (down, pressed, i.key_pressed(Key::Escape))
        });
        if esc {
            self.send(ctx, Request::JogCancel);
        }
        match STEPS[self.step] {
            Some(s) => {
                for d in pressed {
                    self.jog_step(ctx, m, d, s);
                }
            }
            None => {
                if down != [0.0; 3] && self.held_now.is_none() {
                    self.held_now = Some(down);
                }
            }
        }
    }

    /// Ruch ciągły: potwierdzanie trzymania przycisku i stop po puszczeniu.
    fn jog_keepalive(&mut self, ctx: &egui::Context, m: &Machine) {
        let now = self.held_now.take();
        match (self.held, now) {
            (Some(_), None) => {
                self.held = None;
                self.send(ctx, Request::JogCancel);
            }
            (prev, Some(d)) => {
                if prev != Some(d) || self.held_sent.elapsed() >= JOG_KEEPALIVE {
                    let feed = self.feed_for(m, d);
                    self.send(ctx, Request::JogContinuous { x: d[0], y: d[1], z: d[2], feed });
                    self.held_sent = Instant::now();
                }
                self.held = Some(d);
                ctx.request_repaint_after(Duration::from_millis(50));
            }
            (None, None) => {}
        }
    }

    fn spindle_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, m: &Machine) {
        let st = self.snap.status.clone();
        let ok = self.can_move() && st.state.is_idle();
        let spindle_on = st.acc.contains('S') || st.acc.contains('C');
        let (lo, hi) = (m.rpm_min.max(0.0), if m.rpm_max > 0.0 { m.rpm_max } else { 24000.0 });
        if self.rpm <= 0.0 {
            self.rpm = (hi * 0.75 / 1000.0).round() * 1000.0;
        }
        self.rpm = self.rpm.clamp(lo, hi);
        let manual = m.spindle == cam_post::SpindleKind::Manual;
        let dial = m.spindle == cam_post::SpindleKind::OnOff;
        let mut cmd: Option<String> = None;
        ui_kit::card(ui, |ui| {
            ui_kit::title(ui, tr!("Wrzeciono i chłodzenie"));
            if manual {
                ui.label(RichText::new(tr!("Wrzeciono ręczne — włączasz je na frezarce.")).color(ui_kit::LABEL));
            } else if dial {
                // tylko włącz / wyłącz — obroty z pokrętła na wrzecionie
                ui.horizontal(|ui| {
                    let on_c = if spindle_on { Some(GREEN) } else { None };
                    if touch_button(ui, tr!("Włącz"), on_c, ok, 100.0, TOUCH).on_hover_text("M3").clicked() {
                        cmd = Some(format!("M3S{}", num(hi)));
                    }
                    if touch_button(ui, tr!("Wyłącz"), None, self.can_move(), 100.0, TOUCH).on_hover_text("M5").clicked() {
                        cmd = Some("M5".into());
                    }
                    ui.add(egui::Label::new(RichText::new(tr!("obroty ustawiasz pokrętłem na wrzecionie")).small().color(ui_kit::LABEL)).wrap());
                });
            } else {
                ui.horizontal(|ui| {
                    let on_c = if spindle_on { Some(GREEN) } else { None };
                    if touch_button(ui, tr!("Włącz"), on_c, ok, 100.0, TOUCH).on_hover_text("M3").clicked() {
                        cmd = Some(format!("M3S{}", num(self.rpm)));
                    }
                    if touch_button(ui, tr!("Wyłącz"), None, self.can_move(), 100.0, TOUCH).on_hover_text("M5").clicked() {
                        cmd = Some("M5".into());
                    }
                    if touch_button(ui, "−", None, self.rpm > lo, 44.0, TOUCH).clicked() {
                        self.rpm = (self.rpm - 1000.0).max(lo);
                    }
                    egui::Frame::new().fill(Color32::from_rgb(20, 21, 24)).corner_radius(4.0).inner_margin(egui::Margin::symmetric(8, 10)).show(ui, |ui| {
                        ui.set_width(70.0);
                        ui.vertical_centered(|ui| ui.label(RichText::new(format!("{:.0}", self.rpm)).monospace().size(16.0).strong()));
                    });
                    if touch_button(ui, "+", None, self.rpm < hi, 44.0, TOUCH).clicked() {
                        self.rpm = (self.rpm + 1000.0).min(hi);
                    }
                });
            }
            if m.coolant_mist || m.coolant_flood {
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 16.0) / 3.0;
                    if touch_button(ui, tr!("Mgła"), st.acc.contains('M').then_some(GREEN), ok && m.coolant_mist, w, TOUCH).on_hover_text("M7").clicked() {
                        cmd = Some("M7".into());
                    }
                    if touch_button(ui, tr!("Chłodziwo"), st.acc.contains('F').then_some(GREEN), ok && m.coolant_flood, w, TOUCH).on_hover_text("M8").clicked() {
                        cmd = Some("M8".into());
                    }
                    if touch_button(ui, tr!("Chłodz. wył."), None, self.can_move(), w, TOUCH).on_hover_text("M9").clicked() {
                        cmd = Some("M9".into());
                    }
                });
            }
        });
        if let Some(c) = cmd {
            self.command(ctx, &[c]);
        }
    }

    fn overrides_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let ok = self.snap.conn.is_connected();
        let ov = self.snap.status.ov.unwrap_or([100, 100, 100]);
        let mut byte = None;
        ui_kit::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui_kit::title(ui, tr!("Korekty w czasie pracy"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(tr!("− / + = o 10%")).small().color(ui_kit::LABEL));
                });
            });
            use cam_cnc::grbl::rt;
            for (name, v, minus, plus, reset) in [
                (tr!("Posuw"), ov[0], rt::FEED_MINUS_10, rt::FEED_PLUS_10, rt::FEED_100),
                (tr!("Obroty"), ov[2], rt::SPINDLE_MINUS_10, rt::SPINDLE_PLUS_10, rt::SPINDLE_100),
            ] {
                ui.horizontal(|ui| {
                    ui.add_sized([100.0, TOUCH], egui::Label::new(name));
                    if touch_button(ui, "−", None, ok, 52.0, TOUCH).clicked() {
                        byte = Some(minus);
                    }
                    egui::Frame::new().fill(Color32::from_rgb(20, 21, 24)).corner_radius(4.0).inner_margin(egui::Margin::symmetric(8, 10)).show(ui, |ui| {
                        ui.set_width(90.0);
                        let c = if v == 100 { Color32::WHITE } else { AMBER };
                        ui.vertical_centered(|ui| ui.label(RichText::new(format!("{v}%")).monospace().size(16.0).strong().color(c)));
                    });
                    if touch_button(ui, "+", None, ok, 52.0, TOUCH).clicked() {
                        byte = Some(plus);
                    }
                    if touch_button(ui, "100%", None, ok && v != 100, 64.0, TOUCH).clicked() {
                        byte = Some(reset);
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.add_sized([100.0, TOUCH], egui::Label::new(tr!("Szybkie")));
                let opts = ["25%".to_string(), "50%".to_string(), "100%".to_string()];
                let mut sel = match ov[1] {
                    25 => 0,
                    50 => 1,
                    _ => 2,
                };
                if segmented(ui, &opts, &mut sel, ok, TOUCH) {
                    byte = Some([rt::RAPID_25, rt::RAPID_50, rt::RAPID_100][sel]);
                }
            });
        });
        if let Some(b) = byte {
            self.send(ctx, Request::Realtime { byte: b });
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context, m: &Machine) {
        let Some(d) = self.dialog else { return };
        let title: String = match d {
            Dialog::Probe => tr!("Sonda Z — pomiar wysokości narzędzia").into(),
            Dialog::Home => tr!("Bazowanie maszyny").into(),
            Dialog::Unlock => tr!("Odblokuj maszynę po alarmie").into(),
            Dialog::GoTo => tr!("Idź do X0 Y0").into(),
            Dialog::ToolChangePos => tr!("Pozycja zmiany narzędzia").into(),
            _ => self.job_dialog_title(d),
        };
        let mut open = true;
        let mut close = false;
        let mut next: Option<Dialog> = None;
        let mut send: Vec<String> = Vec::new();
        let mut req: Option<Request> = None;
        egui::Window::new(RichText::new(title).size(17.0))
            .id(egui::Id::unique("ctl_dialog"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(720.0);
                match d {
                    Dialog::Start | Dialog::StartFrom | Dialog::Outline | Dialog::JobError | Dialog::JobEnd => {
                        self.job_dialog(ui, ctx, d, m, &mut close, &mut next)
                    }
                    Dialog::Probe => self.probe_ui(ui, m, &mut close, &mut send, &mut req),
                    Dialog::Home => {
                        ui.label(RichText::new(tr!("Maszyna pojedzie do wyłączników krańcowych: najpierw Z w górę, potem X i Y. Po bazowaniu pozycja jest pewna, a zapisane zero znów pasuje.")).size(15.0));
                        ui.add_space(6.0);
                        steps(ui, &[tr!("Usuń z drogi płytkę sondy, zaciski i ręce.").into(), tr!("Narzędzie nie może stać w materiale.").into()]);
                        let fluidnc = matches!(&self.snap.conn, ConnState::Connected { firmware, .. } if firmware.fluidnc);
                        if fluidnc {
                            ui.add_space(4.0);
                            let opts = [tr!("Wszystkie osie").to_string(), tr!("Tylko Z").into(), tr!("Tylko X").into(), tr!("Tylko Y").into()];
                            let mut sel = self.home_axes;
                            segmented(ui, &opts, &mut sel, true, TOUCH);
                            self.home_axes = sel;
                        } else {
                            self.home_axes = 0;
                        }
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if touch_button(ui, tr!("Bazuj"), Some(BLUE), true, 200.0, TOUCH_BIG).clicked() {
                                    send.push(["$H", "$HZ", "$HX", "$HY"][self.home_axes].into());
                                    close = true;
                                }
                                if touch_button(ui, tr!("Anuluj"), None, true, 120.0, TOUCH).clicked() {
                                    close = true;
                                }
                            });
                        });
                    }
                    Dialog::Unlock => {
                        let a = self.snap.last_alarm.map(alarm_text).unwrap_or_else(|| tr!("Maszyna jest w alarmie.").into());
                        egui::Frame::new().fill(RED.gamma_multiply(0.12)).stroke(Stroke::new(1.0, RED)).corner_radius(8.0).inner_margin(12.0).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(a).size(15.0).color(Color32::from_rgb(241, 176, 173)));
                        });
                        ui.add_space(6.0);
                        ui.label(RichText::new(tr!("Po tym alarmie maszyna może nie wiedzieć, gdzie jest. Najbezpieczniej zbazować ją od nowa.")).size(15.0));
                        ui.label(RichText::new(tr!("„Tylko odblokuj” ($X) zdejmuje blokadę bez bazowania — gdy chcesz ręcznie zjechać z krańcówki.")).small().color(ui_kit::LABEL));
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if touch_button(ui, tr!("Bazuj (zalecane)"), Some(BLUE), true, 220.0, TOUCH_BIG).clicked() {
                                    next = Some(Dialog::Home);
                                }
                                if touch_button(ui, tr!("Tylko odblokuj ($X)"), None, true, 200.0, TOUCH).clicked() {
                                    send.push("$X".into());
                                    close = true;
                                }
                                if touch_button(ui, tr!("Anuluj"), None, true, 120.0, TOUCH).clicked() {
                                    close = true;
                                }
                            });
                        });
                    }
                    Dialog::GoTo => {
                        let z = self.snap.status.wpos.map_or(0.0, |w| w[2]);
                        let up = z < m.safe_z;
                        let first = if up {
                            tr!("Z w górę do bezpiecznej wysokości (Z {} nad zerem)", num(m.safe_z))
                        } else {
                            tr!("Z zostaje — jest wyżej niż {} mm", num(m.safe_z))
                        };
                        steps(ui, &[first, tr!("X/Y do X0 Y0 ({})", wcs_name(m))]);
                        ui.add_space(4.0);
                        ui.label(RichText::new(tr!("Na koniec Z")).color(ui_kit::LABEL));
                        let opts = [tr!("Zostaje na bezpiecznej").to_string(), tr!("Zjedź do Z0").into()];
                        let mut sel = usize::from(self.goto_z0);
                        segmented(ui, &opts, &mut sel, true, TOUCH);
                        self.goto_z0 = sel == 1;
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if touch_button(ui, tr!("Jedź"), Some(BLUE), true, 200.0, TOUCH_BIG).clicked() {
                                    send.push("G90".into());
                                    if up {
                                        send.push(format!("G0Z{}", num(m.safe_z)));
                                    }
                                    send.push("G0X0Y0".into());
                                    if self.goto_z0 {
                                        send.push("G0Z0".into());
                                    }
                                    close = true;
                                }
                                if touch_button(ui, tr!("Anuluj"), None, true, 120.0, TOUCH).clicked() {
                                    close = true;
                                }
                            });
                        });
                    }
                    Dialog::ToolChangePos => {
                        let Some([x, y, z]) = m.tool_change_pos else {
                            close = true;
                            return;
                        };
                        ui.label(RichText::new(tr!("Wrzeciono stanie, potem Z w górę i ruch do pozycji z ustawień maszyny {}:", m.name)).size(15.0));
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            for (a, v) in [("X", x), ("Y", y), ("Z", z)] {
                                egui::Frame::new().fill(Color32::from_rgb(20, 21, 24)).corner_radius(4.0).inner_margin(10.0).show(ui, |ui| {
                                    ui.set_width(200.0);
                                    ui.vertical_centered(|ui| ui.label(RichText::new(format!("{a} {}", num(v))).monospace().size(17.0).strong()));
                                });
                            }
                        });
                        ui.label(RichText::new(tr!("Współrzędne maszyny (G53). Zmienisz je w Maszyny › Maszyny… › Zmiana narzędzia.")).small().color(ui_kit::LABEL));
                        ui.add_space(8.0);
                        let mz = self.snap.status.mpos.map_or(z, |p| p[2]);
                        ui.horizontal(|ui| {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if touch_button(ui, tr!("Jedź"), Some(BLUE), true, 200.0, TOUCH_BIG).clicked() {
                                    send.push("M5".into());
                                    send.push(format!("G53G0Z{}", num(z.max(mz))));
                                    send.push(format!("G53G0X{}Y{}", num(x), num(y)));
                                    if z < mz {
                                        send.push(format!("G53G0Z{}", num(z)));
                                    }
                                    close = true;
                                }
                                if touch_button(ui, tr!("Anuluj"), None, true, 120.0, TOUCH).clicked() {
                                    close = true;
                                }
                            });
                        });
                    }
                }
            });
        if !send.is_empty() {
            self.command(ctx, &send);
        }
        if let Some(r) = req {
            self.send(ctx, r);
        }
        if !open || close {
            self.dialog = None;
        }
        if let Some(n) = next {
            self.dialog = Some(n);
        }
    }

    /// Otwiera pomiar sondą z ustawieniami maszyny. `pause` — program stoi na zmianie
    /// narzędzia: zero Z leży na materiale, więc szybki dojazd jest włączony.
    pub(super) fn open_probe(&mut self, m: &Machine, pause: Option<&PauseInfo>) {
        let p = &mut self.probe;
        p.plate = if m.probe_plate > 0.0 { m.probe_plate } else { 20.0 };
        p.max_travel = m.probe_max_travel.max(5.0);
        p.feed = m.probe_feed.max(10.0);
        p.slow_feed = m.probe_slow_feed.max(5.0);
        p.result = None;
        p.approach = pause.is_some();
        p.tools = None;
        if let (Some(info), Some((_, lines))) = (pause, &self.snap.program) {
            // nowe narzędzie: z linii pauzy albo komentarza nad nią; stare — poprzednie w programie
            if let Some((at, new, _)) = cam_cnc::gcode::tool_line_before(lines, info.line + 1) {
                let old = cam_cnc::gcode::tool_line_before(lines, at).map(|(_, t, _)| t);
                self.probe.tools = Some((old, info.tool.unwrap_or(new)));
            } else if let Some(t) = info.tool {
                self.probe.tools = Some((None, t));
            }
        }
        self.dialog = Some(Dialog::Probe);
    }

    /// Szybki dojazd i zjazd przy szukaniu dla bieżącego położenia maszyny.
    fn probe_plan(&self, m: &Machine) -> ProbePlan {
        let st = &self.snap.status;
        let p = &self.probe;
        let mut plan = ProbePlan { approach: None, note: None, max_travel: p.max_travel, clamped: false };
        let mut start_mpos = st.mpos.map(|v| v[2]);
        if p.approach {
            let stick = |t: u32| self.tool_stickouts.get(&t).copied().filter(|&s| s > 0.0);
            let allow = m.probe_length_allowance.max(0.0);
            let (extra, why) = match p.tools {
                Some((Some(old), new)) => match (stick(old), stick(new)) {
                    (Some(so), Some(sn)) if sn > so => (sn - so, tr!("T{} dłuższy od T{} o {} mm", new, old, num(sn - so))),
                    (Some(_), Some(_)) => (0.0, tr!("T{} nie dłuższy od T{}", new, old)),
                    _ => (allow, tr!("zapas {} mm — brak wysięgu T{} albo T{}", num(allow), old, new)),
                },
                _ => (allow, tr!("zapas {} mm na inną długość freza", num(allow))),
            };
            let clear = m.probe_fast_clearance.max(1.0);
            let target = p.plate + clear + extra;
            match st.wpos {
                Some(w) if w[2] > target + 0.5 => {
                    let how = tr!("płytka {} + {} + {}", num(p.plate), num(clear), why);
                    start_mpos = start_mpos.map(|z| z - (w[2] - target));
                    plan.approach = Some((target, how));
                }
                Some(w) => plan.note = Some(tr!("Frez jest już nisko (Z {}) — bez szybkiego dojazdu.", num(w[2]))),
                None => plan.note = Some(tr!("Nieznane położenie — bez szybkiego dojazdu.").into()),
            }
        }
        // GRBL / FluidNC: Z maszyny 0 u góry, w dół na minus — dalej niż do dołu osi się nie da
        if let Some(z) = start_mpos.filter(|&z| z <= 0.5 && m.travel_z > 0.0) {
            let avail = (z + m.travel_z - 0.5).max(1.0);
            if avail < plan.max_travel {
                plan.max_travel = avail;
                plan.clamped = true;
            }
        }
        plan
    }

    fn probe_ui(&mut self, ui: &mut egui::Ui, m: &Machine, close: &mut bool, send: &mut Vec<String>, req: &mut Option<Request>) {
        let st = self.snap.status.clone();
        if self.probe.running {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                let z = st.wpos.map_or("—".into(), |w| format!("{:.2}", w[2]));
                ui.label(RichText::new(tr!("Szukam płytki… Z {}", z)).size(18.0));
                ui.add_space(8.0);
                ui.spinner();
                ui.add_space(8.0);
                ui.label(RichText::new(tr!("Szybki pomiar, cofnięcie o {} mm i drugi, wolny pomiar.", num(m.probe_backoff))).small().color(ui_kit::LABEL));
                ui.add_space(12.0);
                if touch_button(ui, tr!("Przerwij"), Some(RED), true, 200.0, TOUCH_BIG).clicked() {
                    *req = Some(Request::Stop);
                }
            });
            ui.add_space(10.0);
            return;
        }
        if let Some(result) = self.probe.result.clone() {
            match result {
                ProbeResult::Touched { z, spread, zero_set } => {
                    let head = if zero_set {
                        tr!("Zmierzono. Z0 ustawione na powierzchni materiału (płytka {} mm).", num(self.probe.used_plate))
                    } else {
                        tr!("Zmierzono. Zero Z bez zmian.").into()
                    };
                    egui::Frame::new().fill(GREEN.gamma_multiply(0.12)).stroke(Stroke::new(1.0, GREEN)).corner_radius(8.0).inner_margin(12.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(head).size(16.0).color(Color32::from_rgb(169, 226, 187)));
                    });
                    egui::Grid::new("probe_res").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
                        ui.label(RichText::new(tr!("Dotyk płytki (maszyna)")).color(ui_kit::LABEL));
                        ui.label(RichText::new(format!("Z {z:.3}")).monospace().strong());
                        ui.end_row();
                        ui.label(RichText::new(tr!("Różnica dwóch pomiarów")).color(ui_kit::LABEL));
                        ui.label(RichText::new(format!("{spread:.3} mm")).monospace().strong());
                        ui.end_row();
                        ui.label(RichText::new(tr!("Narzędzie teraz")).color(ui_kit::LABEL));
                        ui.label(RichText::new(tr!("{} mm nad płytką", num(self.probe.used_retract))).strong());
                        ui.end_row();
                    });
                    if spread > 0.05 {
                        ui.label(RichText::new(tr!("Duża różnica między pomiarami — sprawdź, czy płytka leży płasko, a frez jest czysty.")).color(AMBER));
                    }
                    ui.add_space(6.0);
                    egui::Frame::new().fill(RED.gamma_multiply(0.12)).stroke(Stroke::new(1.0, RED)).corner_radius(8.0).inner_margin(12.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(tr!("Zdejmij płytkę i krokodylek przed startem programu.")).size(16.0).strong().color(Color32::from_rgb(241, 176, 173)));
                    });
                }
                other => {
                    let text = match other {
                        ProbeResult::Missed => tr!("Sonda nie dotknęła płytki na drodze {} mm. Maszyna jest w alarmie — odblokuj ją i sprawdź przewód sondy. Płytka dalej niż ta droga? Opuść frez bliżej płytki albo zwiększ maks. zjazd.", num(self.probe.used_travel)),
                        ProbeResult::Failed { code } => tr!("Sterownik odrzucił pomiar (error:{}). Czy sonda nie była zwarta przed startem?", code),
                        _ => tr!("Pomiar przerwany.").into(),
                    };
                    egui::Frame::new().fill(RED.gamma_multiply(0.12)).stroke(Stroke::new(1.0, RED)).corner_radius(8.0).inner_margin(12.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(text).size(15.0).color(Color32::from_rgb(241, 176, 173)));
                    });
                    if st.state == MachineState::Alarm && touch_button(ui, tr!("Odblokuj ($X)"), None, true, 200.0, TOUCH).clicked() {
                        send.push("$X".into());
                    }
                }
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if touch_button(ui, tr!("Gotowe, płytka zdjęta"), Some(GREEN), true, 240.0, TOUCH_BIG).clicked() {
                        *close = true;
                    }
                    if touch_button(ui, tr!("Zmierz ponownie"), None, true, 180.0, TOUCH).clicked() {
                        self.probe.result = None;
                    }
                });
            });
            return;
        }

        ui.horizontal_top(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(220.0, 230.0), egui::Sense::hover());
            paint_probe(ui.painter(), r, self.probe.plate);
            ui.vertical(|ui| {
                steps(
                    ui,
                    &[
                        tr!("Połóż płytkę na materiale, pod frezem.").into(),
                        tr!("Przypnij krokodylek do frezu.").into(),
                        tr!("Sprawdź: dotknij płytką frezu — lampka musi się zapalić.").into(),
                    ],
                );
                let touched = st.pins.contains('P');
                ui.horizontal(|ui| {
                    ui.add_space(36.0);
                    egui::Frame::new()
                        .fill(Color32::from_rgb(23, 25, 28))
                        .stroke(Stroke::new(1.0, if touched { GREEN } else { Color32::from_rgb(74, 80, 88) }))
                        .corner_radius(8.0)
                        .inner_margin(egui::Margin::symmetric(14, 8))
                        .show(ui, |ui| {
                            let (t, c) = if touched { (tr!("Sonda: zwarta"), GREEN) } else { (tr!("Sonda: otwarta"), Color32::from_gray(110)) };
                            dot_label(ui, c, true, RichText::new(t).size(15.0).strong());
                        });
                });
            });
        });
        ui.add_space(6.0);
        pm_row(ui, tr!("Grubość płytki"), &mut self.probe.plate, 0.1, 0.0..=100.0, "mm", tr!("z ustawień maszyny"));
        pm_row(ui, tr!("Maks. zjazd w dół"), &mut self.probe.max_travel, 5.0, 5.0..=300.0, "mm", tr!("dalej — przerwie z błędem"));
        pm_row(ui, tr!("Posuw szukania"), &mut self.probe.feed, 25.0, 10.0..=2000.0, "mm/min", tr!("pierwszy pomiar"));
        pm_row(ui, tr!("Posuw dokładny"), &mut self.probe.slow_feed, 5.0, 5.0..=500.0, "mm/min", tr!("drugi pomiar"));
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            ui.checkbox(&mut self.probe.approach, RichText::new(tr!("Najpierw szybko (G0) nad płytkę")).size(15.0));
        });
        let plan = self.probe_plan(m);
        let plan_text = match (&plan.approach, &plan.note) {
            (Some((z, how)), _) => tr!("Szybko do Z {} ({}), potem szukanie do {} mm niżej.", num(*z), how, num(plan.max_travel)),
            (None, Some(n)) => n.clone(),
            (None, None) => tr!("Włącz, gdy zero Z leży już na materiale (np. przy zmianie narzędzia). Bez tego szukanie od razu, do {} mm w dół.", num(plan.max_travel)),
        };
        ui.label(RichText::new(plan_text).color(if plan.approach.is_some() { Color32::from_rgb(169, 226, 187) } else { ui_kit::LABEL }));
        if plan.clamped {
            ui.label(RichText::new(tr!("Zjazd przycięty do {} mm — tyle zostało do dołu osi Z.", num(plan.max_travel))).small().color(AMBER));
        }
        ui.horizontal(|ui| {
            ui.add_sized([190.0, TOUCH], egui::Label::new(RichText::new(tr!("Po pomiarze")).size(15.0)));
            let opts = [tr!("Ustaw Z0 na materiale").to_string(), tr!("Tylko zmierz (bez zmiany zera)").into()];
            let mut sel = usize::from(!self.probe.set_zero);
            segmented(ui, &opts, &mut sel, true, TOUCH);
            self.probe.set_zero = sel == 0;
        });
        ui.add_space(8.0);
        let can = self.can_move() && st.state.is_idle() && !st.pins.contains('P');
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if touch_button(ui, tr!("Zmierz"), Some(BLUE), can, 200.0, TOUCH_BIG)
                    .on_disabled_hover_text(tr!("Maszyna musi stać, a sonda nie może być zwarta"))
                    .clicked()
                {
                    let p = &self.probe;
                    *req = Some(Request::ProbeZ(ProbeParams {
                        max_travel: plan.max_travel,
                        feed: p.feed,
                        slow_feed: p.slow_feed,
                        plate: p.plate,
                        set_zero: p.set_zero.then(|| wcs_p(m)),
                        retract: m.probe_retract.max(0.0),
                        backoff: m.probe_backoff.max(0.5),
                        approach: plan.approach.as_ref().map(|a| a.0),
                    }));
                    self.probe.used_plate = p.plate;
                    self.probe.used_travel = plan.max_travel;
                    self.probe.used_retract = m.probe_retract.max(0.0);
                    self.probe.running = true;
                }
                if touch_button(ui, tr!("Anuluj"), None, true, 120.0, TOUCH).clicked() {
                    *close = true;
                }
            });
        });
    }
}

/// Rysunek: wrzeciono, frez, krokodylek, płytka na materiale i jej grubość.
fn paint_probe(p: &egui::Painter, r: egui::Rect, plate: f64) {
    let o = r.min;
    let at = |x: f32, y: f32| o + egui::vec2(x, y);
    let rect = |x: f32, y: f32, w: f32, h: f32| egui::Rect::from_min_size(at(x, y), egui::vec2(w, h));
    p.rect(rect(75.0, 5.0, 70.0, 68.0), 6.0, Color32::from_rgb(58, 63, 71), Stroke::new(1.0, Color32::from_rgb(92, 100, 112)), egui::StrokeKind::Inside);
    p.text(at(110.0, 39.0), egui::Align2::CENTER_CENTER, tr!("wrzeciono"), egui::FontId::proportional(11.0), ui_kit::LABEL);
    p.rect_filled(rect(99.0, 73.0, 22.0, 18.0), 0.0, Color32::from_rgb(125, 133, 143));
    p.rect_filled(rect(104.0, 91.0, 12.0, 62.0), 0.0, Color32::from_rgb(199, 204, 210));
    let wire = Stroke::new(2.5, Color32::from_rgb(224, 80, 80));
    p.circle_filled(at(116.0, 113.0), 5.0, Color32::from_rgb(224, 80, 80));
    p.add(egui::Shape::CubicBezier(egui::epaint::CubicBezierShape::from_points_stroke(
        [at(116.0, 113.0), at(165.0, 113.0), at(185.0, 145.0), at(178.0, 182.0)],
        false,
        Color32::TRANSPARENT,
        wire,
    )));
    p.text(at(150.0, 103.0), egui::Align2::LEFT_CENTER, tr!("krokodylek"), egui::FontId::proportional(11.0), Color32::from_rgb(224, 112, 112));
    p.rect(rect(60.0, 182.0, 120.0, 20.0), 3.0, Color32::from_rgb(201, 162, 74), Stroke::new(1.0, Color32::from_rgb(224, 192, 112)), egui::StrokeKind::Inside);
    p.text(at(120.0, 192.0), egui::Align2::CENTER_CENTER, tr!("płytka"), egui::FontId::proportional(11.0), Color32::from_rgb(42, 32, 16));
    p.rect(rect(5.0, 202.0, 210.0, 26.0), 0.0, Color32::from_rgb(43, 47, 53), Stroke::new(1.0, Color32::from_rgb(69, 75, 84)), egui::StrokeKind::Inside);
    p.text(at(110.0, 215.0), egui::Align2::CENTER_CENTER, tr!("materiał"), egui::FontId::proportional(11.0), ui_kit::LABEL);
    let dim = Stroke::new(1.0, Color32::from_rgb(224, 192, 112));
    p.line_segment([at(190.0, 182.0), at(190.0, 202.0)], dim);
    p.line_segment([at(185.0, 182.0), at(195.0, 182.0)], dim);
    p.line_segment([at(185.0, 202.0), at(195.0, 202.0)], dim);
    p.text(at(198.0, 192.0), egui::Align2::LEFT_CENTER, num(plate), egui::FontId::proportional(11.0), Color32::from_rgb(224, 192, 112));
    paint_arrow(p, at(110.0, 168.0), egui::vec2(0.0, 1.0), GREEN);
}

#[cfg(test)]
mod tests {
    //! Logika zakładki na prawdziwym procesie sterującym (w wątku) i symulatorze:
    //! ruch ciągły z podtrzymaniem i puszczeniem, zero z cofnięciem, sonda.
    use super::*;
    use cam_cnc::server::{self, ServerOptions};

    fn wait(tab: &mut ControlTab, secs: f64, cond: impl Fn(&ControlTab) -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs_f64(secs);
        while Instant::now() < deadline {
            tab.refresh();
            if cond(tab) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    fn wpos(tab: &ControlTab) -> [f64; 3] {
        tab.snap.status.wpos.unwrap_or([f64::NAN; 3])
    }

    #[test]
    fn jog_zero_undo_and_probe_through_the_control_process() {
        let path = std::env::temp_dir().join(format!("millwise-ui-test-{}.sock", std::process::id()));
        let p = path.clone();
        std::thread::spawn(move || server::run(&p, ServerOptions { idle_exit: Duration::from_millis(500) }));
        let ctx = egui::Context::default();
        let mut tab = ControlTab::new(true, false, true);
        tab.socket = path.clone();
        for _ in 0..100 {
            tab.attach(&ctx);
            if tab.client.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(tab.client.is_some(), "brak procesu sterującego");
        let m = Machine { port: "sim:grbl?unlocked=1&speed=1".into(), ..Machine::default() };
        tab.connect(&ctx, &m);
        assert!(wait(&mut tab, 3.0, |t| t.snap.conn.is_connected() && t.snap.status.state.is_idle()));
        assert!(tab.locks_machine());

        // ruch ciągły: „palec” na X+ przez 0,8 s, potem puszczony
        tab.step = STEPS.len() - 1;
        tab.jog_feed = 600.0;
        let x0 = wpos(&tab)[0];
        for _ in 0..8 {
            tab.held_now = Some([1.0, 0.0, 0.0]);
            tab.jog_keepalive(&ctx, &m);
            std::thread::sleep(Duration::from_millis(100));
            tab.refresh();
        }
        tab.jog_keepalive(&ctx, &m); // brak przycisku w tej klatce = puszczony
        assert!(wait(&mut tab, 1.0, |t| t.snap.status.state.is_idle()), "ruch nie stanął po puszczeniu");
        let moved = wpos(&tab)[0] - x0;
        assert!(moved > 4.0 && moved < 11.0, "przejechane {moved} mm");

        // zero XY i cofnięcie
        let before = wpos(&tab);
        tab.set_zero(&ctx, &m, "XY");
        assert!(wait(&mut tab, 2.0, |t| wpos(t)[0].abs() < 1e-6 && wpos(t)[1].abs() < 1e-6));
        let (_, undo, _) = tab.undo.clone().expect("brak cofnięcia");
        tab.command(&ctx, &undo);
        assert!(wait(&mut tab, 2.0, |t| (wpos(t)[0] - before[0]).abs() < 1e-3 && (wpos(t)[1] - before[1]).abs() < 1e-3), "{:?} != {before:?}", wpos(&tab));

        // sonda: zero Z na powierzchni pod płytką 20 mm, potem 5 mm w górę
        let req = Request::ProbeZ(ProbeParams { max_travel: 40.0, feed: 600.0, slow_feed: 150.0, plate: 20.0, set_zero: Some(1), retract: 5.0, backoff: 2.0, approach: None });
        tab.send(&ctx, req);
        assert!(wait(&mut tab, 15.0, |t| t.probe.result.is_some()));
        assert!(matches!(tab.probe.result, Some(ProbeResult::Touched { zero_set: true, .. })), "{:?}", tab.probe.result);
        assert!(wait(&mut tab, 5.0, |t| t.snap.status.state.is_idle() && (wpos(t)[2] - 25.0).abs() < 1e-3), "{:?}", wpos(&tab));

        tab.send(&ctx, Request::Disconnect);
        assert!(wait(&mut tab, 2.0, |t| !t.locks_machine()));
    }

    #[test]
    fn next_program_waits_in_the_queue_and_is_offered_after_the_job() {
        let mut tab = ControlTab::new(true, false, true);
        tab.set_project(1, "biezacy".into(), Ok(vec![(String::new(), "G0 X1\n".into())]));
        tab.set_next("nastepny".into(), Ok(vec![(String::new(), "G0 X2\nG0 X3\n".into())]));
        assert_eq!(tab.shown().unwrap().name, "biezacy", "w trakcie pracy wybór się nie zmienia");
        // program pracował i się skończył
        tab.snap.job = Some(JobInfo { name: "biezacy".into(), total: 1, sent: 1, done: 1, state: JobState::Running, elapsed_ms: 0 });
        tab.job_transitions();
        tab.snap.job.as_mut().unwrap().state = JobState::Done;
        tab.job_transitions();
        let shown = tab.shown().unwrap();
        assert_eq!((shown.name.as_str(), shown.lines.len()), ("nastepny", 2), "po końcu gotowy następny program");
        assert_eq!(tab.dialog, Some(Dialog::JobEnd));
        assert!(matches!(tab.attention, Some(egui::UserAttentionType::Informational)));
        assert!(tab.show_strip(), "pasek pokazuje koniec programu, aż ktoś go zamknie");
        tab.strip_dismissed = true;
        assert!(!tab.show_strip());
    }

    fn job_state(tab: &ControlTab) -> Option<JobState> {
        tab.snap.job.as_ref().map(|j| j.state.clone())
    }

    #[test]
    fn program_runs_pauses_for_a_tool_and_ends_with_a_summary() {
        let path = std::env::temp_dir().join(format!("millwise-ui-job-{}.sock", std::process::id()));
        let p = path.clone();
        std::thread::spawn(move || server::run(&p, ServerOptions { idle_exit: Duration::from_millis(500) }));
        let ctx = egui::Context::default();
        let mut tab = ControlTab::new(true, false, false);
        tab.socket = path.clone();
        for _ in 0..100 {
            tab.attach(&ctx);
            if tab.client.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let m = Machine { port: "sim:grbl?unlocked=1&speed=300".into(), ..Machine::default() };
        tab.connect(&ctx, &m);
        assert!(wait(&mut tab, 3.0, |t| t.snap.conn.is_connected() && t.snap.status.state.is_idle()));

        // program z projektu: dwie operacje i ręczna zmiana narzędzia (M0)
        let prog = "G17 G21 G90 G94\nG54\n(Operacja: Wiercenie)\n(Zaloz narzedzie T6: Wiertlo 6 mm)\nM3 S10000\nG0 X10 Y10 Z5\nG1 Z-3 F300\nG0 Z5\nM5\n(Operacja: Profil)\n(Zmien narzedzie na T2: Frez 3 mm)\nM0\nM3 S18000\nG1 X40 Y10 Z-1 F1200\nG1 X40 Y30\nG0 Z5\nM5\nM30\n";
        tab.set_project(7, "test".into(), Ok(vec![(String::new(), prog.into())]));
        let (shown, parsed) = tab.parsed(&m).expect("brak programu");
        assert_eq!(parsed.ops.len(), 2);
        tab.load_and_start(&ctx, &shown, 0, Vec::new());
        assert!(wait(&mut tab, 10.0, |t| matches!(job_state(t), Some(JobState::Paused(_)))), "{:?}", job_state(&tab));
        let Some(JobState::Paused(info)) = job_state(&tab) else { unreachable!() };
        assert_eq!(info.tool, Some(2));
        assert!(tab.can_move(), "w pauzie wolno ruszać ręcznie");
        tab.send(&ctx, Request::Resume);
        assert!(wait(&mut tab, 10.0, |t| job_state(t) == Some(JobState::Done)));
        assert_eq!(tab.dialog, Some(Dialog::JobEnd), "po końcu programu okno podsumowania");

        // sprawdzanie w sterowniku: wynik w tym samym oknie
        tab.dialog = None;
        tab.send(&ctx, Request::LoadJob { name: shown.name.clone(), lines: (*shown.lines).clone() });
        tab.send(&ctx, Request::Check);
        assert!(wait(&mut tab, 10.0, |t| matches!(job_state(t), Some(JobState::Checked { .. }))), "{:?}", job_state(&tab));
        assert_eq!(job_state(&tab), Some(JobState::Checked { errors: vec![] }));
        assert_eq!(tab.dialog, Some(Dialog::JobEnd));
        tab.send(&ctx, Request::Disconnect);
    }
}
