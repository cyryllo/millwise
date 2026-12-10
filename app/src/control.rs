//! Zakładka „Sterowanie”: połączenie z maszyną GRBL / FluidNC kablem USB,
//! pozycja maszyny i konsola. Maszyną steruje osobny proces (`millwise --sender`,
//! crate `cam-cnc`) — okno tylko pokazuje jego stan i wysyła mu polecenia.
//!
//! Rozmiary przycisków i pól są dobrane pod ekran dotykowy (co najmniej 44 px).

use crate::ui_kit;
use cam_cnc::client::{self, Client, Snapshot};
use cam_cnc::grbl::MachineState;
use cam_cnc::ports::{self, PortInfo};
use cam_cnc::proto::*;
use cam_i18n::tr;
use cam_post::{Controller, Machine, ToolChange};
use eframe::egui::{self, Color32, RichText, Stroke};

/// Prędkości portu do wyboru [bit/s]. GRBL i FluidNC domyślnie: 115200.
pub const BAUDS: [u32; 5] = [115200, 230400, 250000, 500000, 921600];

pub const BLUE: Color32 = Color32::from_rgb(61, 127, 224);
pub const GREEN: Color32 = Color32::from_rgb(70, 190, 110);
pub const AMBER: Color32 = Color32::from_rgb(224, 166, 61);
pub const RED: Color32 = Color32::from_rgb(224, 82, 77);
const GREY: Color32 = Color32::from_gray(130);

/// Wysokość przycisku pod palec.
const TOUCH: f32 = 44.0;
const TOUCH_BIG: f32 = 56.0;

pub struct ControlTab {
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
        ConnError::NoResponse => {
            tr!("Sterownik nie odpowiada — sprawdź prędkość portu i czy maszyna jest włączona.").into()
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
pub fn touch_button(ui: &mut egui::Ui, text: &str, color: Option<Color32>, enabled: bool, width: f32, h: f32) -> egui::Response {
    let mut b = egui::Button::new(RichText::new(text).size(if h >= TOUCH_BIG { 17.0 } else { 15.0 }))
        .min_size(egui::vec2(width, h))
        .corner_radius(6.0);
    if let Some(c) = color {
        b = b.fill(c.gamma_multiply(0.45)).stroke(Stroke::new(1.0, c));
    }
    ui.add_enabled(enabled, b)
}

/// Krótka nazwa portu do pokazania: `/dev/ttyUSB0`, a dla stałej nazwy z by-id — jej koniec.
pub fn port_label(port: &str) -> String {
    if port.starts_with("sim:") {
        return tr!("Symulowana maszyna").into();
    }
    if let Some(name) = port.strip_prefix("/dev/serial/by-id/") {
        let real = std::fs::canonicalize(port).ok().map(|p| p.display().to_string());
        let short: String = name.trim_start_matches("usb-").chars().take(28).collect();
        return match real {
            Some(r) => format!("{r} · {short}"),
            None => short,
        };
    }
    port.to_string()
}

impl ControlTab {
    pub fn new(enabled: bool, autoconnect: bool) -> Self {
        ControlTab {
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
        }
    }

    /// Podłącza się do działającego już procesu sterującego (np. program pracuje
    /// od poprzedniego uruchomienia okna). Nowego procesu nie uruchamia.
    pub fn attach(&mut self, ctx: &egui::Context) {
        if self.client.is_none() {
            if let Ok(c) = Client::connect(&cam_cnc::server::socket_path(), notifier(ctx)) {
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
            let path = cam_cnc::server::socket_path();
            let res = match client::sender_exe() {
                Some(exe) => Client::connect_or_spawn(&path, &exe, notifier(ctx)),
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
            self.seen_failure = Some(self.snap.conn.clone());
        }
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
        let req = Request::Connect { port: m.port.clone(), baud: m.baud, auto_tool_change: auto_tool_change(m) };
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

    /// Dla zrzutów ekranu (MILLWISE_OPEN=ports).
    pub fn dev_open_ports(&mut self) {
        self.open_ports();
    }

    fn open_ports(&mut self) {
        self.ports = ports::list_ports();
        self.ports_open = true;
    }

    /// Cała zakładka. Zwraca true, gdy zmieniono port lub prędkość maszyny (zapisać).
    pub fn ui(&mut self, ui: &mut egui::Ui, m: &mut Machine, stock: Option<cam_geom::Aabb2>) -> bool {
        let ctx = ui.ctx().clone();
        self.refresh();
        let mut changed = false;
        egui::Panel::left("ctl_left").resizable(false).exact_size(350.0).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(6.0);
                changed |= self.connection_card(ui, &ctx, m);
                ui.add_space(8.0);
                self.position_card(ui);
            });
        });
        egui::Panel::bottom("ctl_console").resizable(true).default_size(260.0).show(ui, |ui| {
            self.console(ui, &ctx);
        });
        egui::CentralPanel::default().show(ui, |ui| {
            let rect = ui.available_rect_before_wrap();
            self.work_view(ui, rect, stock);
        });
        changed |= self.ports_window(&ctx, m);
        self.perm_window(&ctx);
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
                ui.label(RichText::new(format!("{} · {}", m.name, m.controller.label())).size(15.0).strong());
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
                if touch_button(ui, tr!("Rozłącz"), None, !busy, ui.available_width(), TOUCH_BIG)
                    .on_disabled_hover_text(tr!("Najpierw zatrzymaj program"))
                    .clicked()
                {
                    self.send(ctx, Request::Disconnect);
                }
                if let ConnState::Connected { port, baud, firmware } = &conn {
                    let fw = if firmware.fluidnc { format!("FluidNC {}", firmware.version) } else { format!("GRBL {}", firmware.version) };
                    let via = if port.starts_with("sim:") { String::new() } else { "USB · ".into() };
                    ui.label(RichText::new(format!("{via}{} · {baud} · {fw}", port_label(port))).small().color(ui_kit::LABEL));
                }
                return;
            }

            // wybór portu: duże pole, dotknięcie otwiera listę
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("Port USB")).color(ui_kit::LABEL));
                let text = if m.port.is_empty() { tr!("wybierz port…").to_string() } else { port_label(&m.port) };
                let w = ui.available_width();
                if touch_button(ui, &text, None, true, w, TOUCH).on_hover_text(tr!("Lista portów USB")).clicked() {
                    self.open_ports();
                }
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("Prędkość")).color(ui_kit::LABEL));
                ui.spacing_mut().interact_size.y = TOUCH;
                egui::ComboBox::from_id_salt("ctl_baud")
                    .width(ui.available_width() - 8.0)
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
            if touch_button(ui, tr!("Połącz"), Some(BLUE), true, ui.available_width(), TOUCH_BIG).clicked() {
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
        });
        changed
    }

    fn position_card(&mut self, ui: &mut egui::Ui) {
        let connected = self.snap.conn.is_connected();
        let st = &self.snap.status;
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
                            ui.set_width(ui.available_width() - 4.0);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(v).monospace().size(26.0).strong().color(color));
                            });
                        });
                });
                if let Some(mp) = st.mpos.filter(|_| connected) {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        ui.label(RichText::new(tr!("maszyna {}", format!("{:.3}", mp[i]))).monospace().small().color(ui_kit::LABEL));
                    });
                }
            }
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
    }

    fn console(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let connected = self.snap.conn.is_connected();
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui_kit::title(ui, tr!("Konsola"));
        });
        let input_h = TOUCH + 12.0;
        let h = (ui.available_height() - input_h).max(40.0);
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
    fn work_view(&self, ui: &mut egui::Ui, rect: egui::Rect, stock: Option<cam_geom::Aabb2>) {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::from_rgb(22, 24, 27));
        let tool = self.snap.status.wpos.filter(|_| self.snap.conn.is_connected());
        // obszar do pokazania [mm]
        let (mut x0, mut y0, mut x1, mut y1) = (-20.0f64, -20.0f64, 120.0f64, 80.0f64);
        if let Some(b) = stock {
            x0 = x0.min(b.min.x - 15.0);
            y0 = y0.min(b.min.y - 15.0);
            x1 = x1.max(b.max.x + 15.0);
            y1 = y1.max(b.max.y + 15.0);
        }
        if let Some(t) = tool {
            x0 = x0.min(t[0] - 20.0);
            y0 = y0.min(t[1] - 20.0);
            x1 = x1.max(t[0] + 20.0);
            y1 = y1.max(t[1] + 20.0);
        }
        let inner = rect.shrink(30.0);
        let k = (inner.width() as f64 / (x1 - x0)).min(inner.height() as f64 / (y1 - y0));
        let cx = (x0 + x1) / 2.0;
        let cy = (y0 + y1) / 2.0;
        let to = |x: f64, y: f64| {
            egui::pos2(inner.center().x + ((x - cx) * k) as f32, inner.center().y - ((y - cy) * k) as f32)
        };
        // siatka co 10 mm (albo 50 mm przy małej skali)
        let step = if k * 10.0 < 8.0 { 50.0 } else { 10.0 };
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
        if let Some(b) = stock {
            let r = egui::Rect::from_two_pos(to(b.min.x, b.min.y), to(b.max.x, b.max.y));
            painter.rect(r, 2.0, Color32::from_rgb(43, 47, 53), Stroke::new(1.0, Color32::from_rgb(69, 75, 84)), egui::StrokeKind::Inside);
        }
        let o = to(0.0, 0.0);
        painter.line_segment([o, to(20.0, 0.0)], Stroke::new(2.0, Color32::from_rgb(224, 80, 80)));
        painter.line_segment([o, to(0.0, 20.0)], Stroke::new(2.0, GREEN));
        painter.circle_filled(o, 5.0, Color32::WHITE);
        painter.text(o + egui::vec2(-6.0, 8.0), egui::Align2::RIGHT_TOP, "X0 Y0", egui::FontId::proportional(12.0), ui_kit::LABEL);
        if let Some(t) = tool {
            let p = to(t[0], t[1]);
            let c = Color32::from_rgb(255, 90, 90);
            painter.circle(p, 10.0, c.gamma_multiply(0.2), Stroke::new(2.0, c));
            painter.line_segment([p - egui::vec2(16.0, 0.0), p + egui::vec2(16.0, 0.0)], Stroke::new(1.5, c));
            painter.line_segment([p - egui::vec2(0.0, 16.0), p + egui::vec2(0.0, 16.0)], Stroke::new(1.5, c));
        }
        painter.text(
            rect.left_top() + egui::vec2(12.0, 10.0),
            egui::Align2::LEFT_TOP,
            tr!("Widok z góry · układ przedmiotu (zero X0 Y0) · siatka {} mm", format!("{step:.0}")),
            egui::FontId::proportional(12.0),
            ui_kit::LABEL,
        );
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
