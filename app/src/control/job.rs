//! Wykonywanie programu w zakładce „Sterowanie”: źródło programu (projekt albo
//! plik), postęp, podgląd ścieżki, Start / Wstrzymaj / Stop, pauza na zmianę
//! narzędzia, „Zacznij od…”, objazd obrysu, sprawdzanie programu w sterowniku
//! oraz okna po błędzie, alarmie, stopie i końcu programu.

use super::*;
use cam_cnc::gcode::{self, Parsed};
use std::sync::Arc;

/// Program pokazany w zakładce: nazwa, linie, czy to zamrożona kopia w procesie sterującym.
pub(super) struct Shown {
    pub name: String,
    pub lines: Arc<Vec<String>>,
    pub frozen: bool,
}

/// Opis błędu GRBL / FluidNC (`error:N`).
pub fn error_text(code: u32) -> String {
    match code {
        1 => tr!("słowo G-code bez litery").into(),
        2 => tr!("zły format liczby").into(),
        3 => tr!("nieznane polecenie $").into(),
        8 => tr!("polecenie $ tylko w stanie Bezczynna").into(),
        9 => tr!("G-code zablokowany w alarmie lub w ruchu ręcznym").into(),
        11 => tr!("za długa linia").into(),
        15 => tr!("ruch ręczny poza polem roboczym").into(),
        20 => tr!("nieobsługiwane polecenie G-code").into(),
        22 => tr!("nie ustawiono posuwu (F)").into(),
        24 => tr!("dwa polecenia w linii wymagają osi").into(),
        25 => tr!("powtórzone słowo w linii").into(),
        26 => tr!("brak osi w poleceniu, które ich wymaga").into(),
        33 => tr!("niemożliwy łuk albo cel ruchu").into(),
        36 => tr!("niewykorzystane słowa w linii").into(),
        n => tr!("błąd {}", n),
    }
}

fn mmss(s: f64) -> String {
    let s = s.max(0.0).round() as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// Wiersz listy kontrolnej: duże pole do zaznaczenia palcem.
fn check_row(ui: &mut egui::Ui, on: bool, auto: bool, text: &str, note: &str) -> bool {
    let stroke = if on { GREEN.gamma_multiply(0.6) } else { Color32::from_rgb(58, 63, 71) };
    let resp = egui::Frame::new()
        .fill(Color32::from_rgb(38, 41, 46))
        .stroke(Stroke::new(1.0, stroke))
        .corner_radius(8.0)
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
                let p = ui.painter();
                if on {
                    p.rect_filled(r, 6.0, GREEN);
                    let s = Stroke::new(3.0, Color32::from_rgb(16, 32, 20));
                    p.line_segment([r.left_center() + egui::vec2(6.0, 0.0), r.center_bottom() + egui::vec2(-2.0, -7.0)], s);
                    p.line_segment([r.center_bottom() + egui::vec2(-2.0, -7.0), r.right_top() + egui::vec2(-6.0, 7.0)], s);
                } else {
                    p.rect_stroke(r, 6.0, Stroke::new(2.0, Color32::from_gray(110)), egui::StrokeKind::Inside);
                }
                ui.label(RichText::new(text).size(15.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(note).small().color(ui_kit::LABEL));
                });
            });
        })
        .response;
    !auto && resp.interact(egui::Sense::click()).clicked()
}

impl ControlTab {
    /// Program z projektu: wołane przez okno, gdy ścieżki się zmieniły.
    pub fn set_project(&mut self, key: u64, name: String, files: Result<Vec<(String, String)>, String>) {
        self.project_key = Some(key);
        self.project_busy = false;
        self.project_name = name;
        match files {
            Ok(f) => {
                self.project_files = f.into_iter().map(|(s, t)| (s, Arc::new(t.lines().map(String::from).collect()))).collect();
                self.project_error = None;
                self.project_pick = self.project_pick.min(self.project_files.len().saturating_sub(1));
            }
            Err(e) => {
                self.project_files.clear();
                self.project_error = Some(e);
            }
        }
    }

    /// Źródło programu: bieżący projekt (przycisk „Obrabiaj”); w trakcie pracy bez zmian.
    pub fn use_project(&mut self) {
        if !self.job_active() {
            self.source = 0;
        }
    }

    pub fn project_key(&self) -> Option<u64> {
        self.project_key
    }

    /// Ścieżki 3D jeszcze się liczą — programu z projektu chwilowo nie ma.
    pub fn set_project_busy(&mut self) {
        self.project_busy = true;
    }

    fn job_state(&self) -> Option<JobState> {
        self.snap.job.as_ref().map(|j| j.state.clone())
    }

    /// Co pokazać: w trakcie pracy zamrożoną kopię z procesu sterującego,
    /// inaczej program z wybranego źródła.
    pub(super) fn shown(&self) -> Option<Shown> {
        if self.job_active() {
            if let Some((name, lines)) = &self.snap.program {
                return Some(Shown { name: name.clone(), lines: lines.clone(), frozen: true });
            }
        }
        if self.source == 1 {
            return self.file.as_ref().map(|(n, l)| Shown { name: n.clone(), lines: l.clone(), frozen: false });
        }
        if self.source == 2 {
            if let Some((n, l)) = &self.next {
                return Some(Shown { name: n.clone(), lines: l.clone(), frozen: false });
            }
        }
        let (suffix, lines) = self.project_files.get(self.project_pick)?;
        let name = if suffix.is_empty() { self.project_name.clone() } else { format!("{}_{}", self.project_name, suffix) };
        Some(Shown { name, lines: lines.clone(), frozen: false })
    }

    /// Podgląd (przeliczany tylko przy zmianie programu).
    pub(super) fn parsed(&mut self, m: &Machine) -> Option<(Shown, Arc<Parsed>)> {
        let shown = self.shown()?;
        let key = Arc::as_ptr(&shown.lines) as usize;
        if self.parsed.as_ref().is_none_or(|(k, _)| *k != key) {
            let rapid = if m.rapid_xy > 0.0 { m.rapid_xy } else { 3000.0 };
            self.parsed = Some((key, Arc::new(gcode::parse(&shown.lines, rapid))));
        }
        Some((shown, self.parsed.as_ref().unwrap().1.clone()))
    }

    /// Linie potwierdzone przez sterownik — gdy pokazany program to ten w procesie sterującym.
    pub(super) fn done_lines(&self, shown: &Shown) -> Option<usize> {
        let (name, lines) = self.snap.program.as_ref()?;
        let same = shown.frozen || (*name == shown.name && lines.len() == shown.lines.len());
        same.then(|| self.snap.job.as_ref().map(|j| j.done)).flatten()
    }

    pub(super) fn load_and_start(&mut self, ctx: &egui::Context, shown: &Shown, from: usize, preamble: Vec<String>) {
        if self.source == 2 {
            // następny program rusza — kolejka pusta, potem znowu bieżący projekt
            self.next = None;
            self.source = 0;
        }
        self.strip_dismissed = false;
        self.send(ctx, Request::LoadJob { name: shown.name.clone(), lines: (*shown.lines).clone() });
        if from == 0 && preamble.is_empty() {
            self.send(ctx, Request::Start { from: 0 });
        } else {
            self.send(ctx, Request::StartAt { from, preamble });
        }
        self.stop_requested = false;
    }

    /// Stan programu się zmienił: okna po błędzie, alarmie, stopie, końcu.
    pub(super) fn job_transitions(&mut self) {
        let now = self.job_state();
        if now == self.last_job_state {
            return;
        }
        let prev = std::mem::replace(&mut self.last_job_state, now.clone());
        let Some(state) = now else { return };
        // pierwsze spojrzenie po podłączeniu okna: tylko zapamiętaj stan
        if prev.is_none() && !matches!(state, JobState::Error { .. } | JobState::Paused(_)) {
            return;
        }
        self.attention = match state {
            JobState::Paused(_) | JobState::Error { .. } | JobState::Alarm { .. } | JobState::Lost => Some(egui::UserAttentionType::Critical),
            JobState::Done => Some(egui::UserAttentionType::Informational),
            _ => None,
        };
        if state.is_active() {
            self.strip_dismissed = false;
        }
        if state == JobState::Done && self.next.is_some() {
            self.source = 2; // następny program gotowy do startu
        }
        match state {
            JobState::Error { .. } => self.dialog = Some(Dialog::JobError),
            JobState::Stopped if self.stop_requested => self.dialog = Some(Dialog::JobEnd),
            JobState::Alarm { .. } | JobState::Lost | JobState::Done | JobState::Checked { .. } => {
                self.dialog = Some(Dialog::JobEnd)
            }
            JobState::Running if matches!(self.dialog, Some(Dialog::JobError)) => self.dialog = None,
            _ => {}
        }
    }

    /// Zrzuty ekranu: start programu, gdy maszyna jest gotowa.
    pub fn dev_autorun(&mut self, ctx: &egui::Context) {
        if !self.dev_autorun || !self.snap.conn.is_connected() || !self.snap.status.state.is_idle() {
            return;
        }
        if let Some(s) = self.shown() {
            self.dev_autorun = false;
            self.load_and_start(ctx, &s, 0, Vec::new());
        }
    }

    /// Spacja: wstrzymaj / wznów program.
    pub(super) fn job_keys(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() || !ctx.input(|i| i.key_pressed(egui::Key::Space)) {
            return;
        }
        match self.job_state() {
            Some(JobState::Running) => self.send(ctx, Request::Hold),
            Some(JobState::Holding) => self.send(ctx, Request::Resume),
            _ => {}
        }
    }

    /// Dolny panel: źródło programu, postęp, G-code / konsola, przyciski.
    pub(super) fn program_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, m: &Machine) {
        let connected = self.snap.conn.is_connected();
        let active = self.job_active();
        let parsed = self.parsed(m);
        let job = self.snap.job.clone();
        let st = self.snap.status.state;
        // dwie kolumny: z lewej źródło, opis, postęp i przyciski; z prawej kod / konsola
        let full = ui.available_rect_before_wrap().shrink2(egui::vec2(0.0, 6.0));
        let lw = (full.width() * 0.42).clamp(380.0, 480.0);
        let left = egui::Rect::from_min_size(full.min, egui::vec2(lw, full.height()));
        let right = egui::Rect::from_min_max(egui::pos2(left.right() + 12.0, full.top()), full.max);
        let total = parsed.as_ref().map_or(0, |(s, _)| s.lines.len());
        let done = parsed.as_ref().and_then(|(s, _)| self.done_lines(s)).unwrap_or(0);
        let have = parsed.is_some();
        let state = job.as_ref().map(|j| j.state.clone());
        let holding = matches!(state, Some(JobState::Holding));
        let idle_ok = connected && !active && st.is_idle() && have;
        let mut start = false;
        let mut from_dialog = false;
        let mut outline = false;
        let mut check = false;
        let mut pick_file = false;
        ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
            // --- od góry: źródło, opis, postęp ---
            ui_kit::title(ui, tr!("Program"));
            if active {
                let name = parsed.as_ref().map_or(String::new(), |(s, _)| s.name.clone());
                egui::Frame::new().fill(BLUE.gamma_multiply(0.3)).stroke(Stroke::new(1.0, BLUE)).corner_radius(16.0).inner_margin(egui::Margin::symmetric(14, 8)).show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(tr!("Wykonywany: {}", name)).size(15.0).color(Color32::WHITE)).truncate());
                });
                ui.label(RichText::new(tr!("kopia — zmiany w projekcie jej nie dotyczą")).small().color(ui_kit::LABEL));
            } else {
                let mut opts = vec![tr!("Z bieżącego projektu").to_string(), tr!("Plik G-code…").into()];
                if let Some((n, _)) = &self.next {
                    opts.push(tr!("Następny: {}", n));
                } else if self.source == 2 {
                    self.source = 0;
                }
                let mut sel = self.source;
                segmented(ui, &opts, &mut sel, true, TOUCH);
                if sel != self.source {
                    if sel == 1 && self.file.is_none() {
                        pick_file = true;
                    } else {
                        self.source = sel;
                    }
                }
                if self.source == 1 && touch_button(ui, tr!("Inny plik…"), None, true, 140.0, TOUCH).clicked() {
                    pick_file = true;
                }
                if self.source == 0 && self.project_files.len() > 1 {
                    // strony płyty jako duże kafelki: nazwa, operacje i czas
                    let info = self.side_info(m);
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let n = self.project_files.len() as f32;
                        let w = ((ui.available_width() - 6.0 * (n - 1.0)) / n).floor();
                        for i in 0..self.project_files.len() {
                            let label = side_label(&self.project_files[i].0);
                            let (ops, est) = info.get(i).copied().unwrap_or((0, 0.0));
                            let sub = format!("{} · {}", tr!("{} operacji", ops), tr!("ok. {}", mmss(est)));
                            if side_tile(ui, &label, &sub, i == self.project_pick, w).clicked() {
                                self.project_pick = i;
                            }
                        }
                    });
                }
            }
            // karta programu: nazwa, znaczek pola roboczego, opis
            ui.add_space(4.0);
            egui::Frame::new()
                .fill(Color32::from_rgb(35, 38, 43))
                .stroke(Stroke::new(1.0, Color32::from_rgb(52, 57, 64)))
                .corner_radius(8.0)
                .inner_margin(egui::Margin::symmetric(12, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    match &parsed {
                        Some((s, p)) => {
                            ui.horizontal(|ui| {
                                let fits = self.fits(p, m);
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    match &fits {
                                        Ok(()) => chip(ui, tr!("mieści się w polu"), GREEN),
                                        Err((short, _)) => chip(ui, short, RED),
                                    }
                                    .on_hover_text(match &fits {
                                        Ok(()) => tr!("mieści się w polu roboczym").to_string(),
                                        Err((_, t)) => t.clone(),
                                    });
                                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                        ui.add(egui::Label::new(RichText::new(&s.name).size(16.0).color(Color32::WHITE)).truncate()).on_hover_text(&s.name);
                                    });
                                });
                            });
                            let ops = if p.ops.is_empty() { String::new() } else { format!(" · {}", tr!("{} operacji", p.ops.len())) };
                            ui.label(RichText::new(format!("{}{ops} · {}", tr!("{} linii", s.lines.len()), tr!("ok. {}", mmss(p.est_s)))).size(12.5).color(Color32::from_rgb(154, 162, 173)));
                        }
                        None => {
                            let why = if self.source == 1 {
                                tr!("wybierz plik G-code").to_string()
                            } else if self.project_busy {
                                tr!("ścieżki 3D jeszcze się liczą…").to_string()
                            } else {
                                self.project_error.clone().unwrap_or_else(|| tr!("brak operacji w projekcie").into())
                            };
                            ui.add(egui::Label::new(RichText::new(why).size(13.0).color(AMBER)).wrap());
                        }
                    }
                });
            // --- postęp ---
            ui.add_space(4.0);
            let frac = if total > 0 { done as f32 / total as f32 } else { 0.0 };
            let color = match job.as_ref().map(|j| &j.state) {
                Some(JobState::Alarm { .. } | JobState::Error { .. } | JobState::Lost) => RED,
                Some(JobState::Holding | JobState::Pausing(_) | JobState::Paused(_)) => AMBER,
                _ => GREEN,
            };
            let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 12.0), egui::Sense::hover());
            ui.painter().rect_filled(r, 6.0, Color32::from_rgb(20, 21, 24));
            ui.painter().rect_filled(egui::Rect::from_min_size(r.min, egui::vec2(r.width() * frac, r.height())), 6.0, color);
            let elapsed = job.as_ref().filter(|_| done > 0).map_or(0.0, |j| j.elapsed_ms as f64 / 1000.0);
            let est = parsed.as_ref().map_or(0.0, |(_, p)| p.est_s);
            let mut t = format!("{} · {} / {}", tr!("linia {} / {}", done, total), mmss(elapsed), tr!("ok. {}", mmss(est)));
            if let Some((_, p)) = &parsed {
                if let Some(i) = p.op_at(done) {
                    t.push_str(&format!(" · {} {}/{}: {}", tr!("operacja"), i + 1, p.ops.len(), p.ops[i].1));
                }
            }
            ui.add(egui::Label::new(RichText::new(t).small().color(ui_kit::LABEL)).wrap());
            if let Some(JobState::Pausing(_)) = job.as_ref().map(|j| &j.state) {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(tr!("Kończę ruchy przed pauzą…")).small().color(AMBER));
                });
            }
            // --- przyciski: przyklejone do dołu kolumny ---
            // Start i Wstrzymaj obok siebie, Stop na całą szerokość, pod kreską trzy pomocnicze
            let gap = 6.0;
            let (start_h, stop_h, small_h) = (50.0, 42.0, 46.0);
            ui.add_space((ui.available_height() - (start_h + stop_h + small_h + 3.0 * gap + 26.0)).max(4.0));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let w = ((ui.available_width() - gap) / 2.0).floor();
                let (label, enabled) = if holding { (tr!("Wznów"), true) } else { (tr!("Start"), idle_ok) };
                let r = touch_icon_button(ui, Some(Icon::Play), label, Some(GREEN), enabled, w, start_h);
                let r = if st == MachineState::Alarm && !holding { r.on_disabled_hover_text(tr!("Maszyna jest w alarmie — odblokuj ją albo zbazuj")) } else { r };
                if r.clicked() {
                    start = true;
                }
                if touch_icon_button(ui, Some(Icon::Pause), tr!("Wstrzymaj"), Some(AMBER), matches!(state, Some(JobState::Running)), w, start_h)
                    .on_hover_text(tr!("Spacja"))
                    .clicked()
                {
                    self.send(ctx, Request::Hold);
                }
            });
            ui.add_space(gap);
            let moving = matches!(st, MachineState::Run | MachineState::Jog | MachineState::Hold(_) | MachineState::Home);
            if touch_icon_button(ui, Some(Icon::Stop), tr!("Stop"), Some(RED), connected && (active || moving), ui.available_width(), stop_h).clicked() {
                self.stop_requested = true;
                self.send(ctx, Request::Stop);
            }
            ui.add_space(gap);
            ui.separator();
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let w = ((ui.available_width() - 2.0 * gap) / 3.0).floor();
                if touch_icon_button(ui, Some(Icon::StartFrom), tr!("Zacznij od…"), None, idle_ok, w, small_h).clicked() {
                    from_dialog = true;
                }
                if touch_icon_button(ui, Some(Icon::Outline), tr!("Objedź obrys"), None, idle_ok, w, small_h)
                    .on_hover_text(tr!("Przejazd po prostokącie obejmującym program — czy trafi w materiał i ominie zaciski"))
                    .clicked()
                {
                    outline = true;
                }
                if touch_icon_button(ui, Some(Icon::Check), tr!("Sprawdź program"), None, idle_ok, w, small_h)
                    .on_hover_text(tr!("$C — sterownik czyta cały program bez ruchu i zgłasza błędne linie"))
                    .clicked()
                {
                    check = true;
                }
            });
        });
        if pick_file {
            self.pick_file();
        }
        // --- z prawej: G-code, konsola albo makra na całą wysokość ---
        ui.scope_builder(egui::UiBuilder::new().max_rect(right), |ui| {
            ui.allocate_ui_with_layout(egui::vec2(330.0, 38.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let opts = [tr!("G-code").to_string(), tr!("Konsola").into(), tr!("Makra").into()];
                let mut sel = self.panel_tab;
                segmented(ui, &opts, &mut sel, true, 38.0);
                self.panel_tab = sel;
            });
            ui.add_space(4.0);
            let box_h = (ui.available_height() - if self.panel_tab == 1 { TOUCH + 8.0 } else { 0.0 }).max(60.0);
            if self.panel_tab == 0 {
                egui::Frame::new().fill(Color32::from_rgb(20, 21, 24)).corner_radius(4.0).inner_margin(8.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_height(box_h - 16.0);
                    if let Some((s, _)) = &parsed {
                        let rows = ((box_h - 16.0) / 20.0).floor().max(1.0) as usize;
                        let cur = done.min(s.lines.len().saturating_sub(1));
                        let first = cur.saturating_sub(rows / 3);
                        for i in first..(first + rows).min(s.lines.len()) {
                            let text = format!("{:>6}  {}", i + 1, s.lines[i]);
                            let rt = RichText::new(text).monospace().size(13.0);
                            let rt = if i == cur && done > 0 {
                                rt.color(Color32::WHITE).background_color(BLUE.gamma_multiply(0.35))
                            } else if i < done {
                                rt.color(Color32::from_gray(95))
                            } else {
                                rt.color(Color32::from_rgb(207, 214, 224))
                            };
                            ui.add(egui::Label::new(rt).truncate());
                        }
                    }
                });
            } else if self.panel_tab == 1 {
                self.console_body(ui, ctx, box_h);
            } else {
                self.macros_body(ui, ctx, m, box_h);
            }
        });
        if start {
            if holding {
                self.send(ctx, Request::Resume);
            } else if self.ask_start {
                self.start_checks = [false; 4];
                self.dialog = Some(Dialog::Start);
            } else if let Some((s, _)) = &parsed {
                self.load_and_start(ctx, s, 0, Vec::new());
            }
        }
        if from_dialog {
            if let Some((_, p)) = &parsed {
                self.from_op = p.op_at(done.max(1) - 1).unwrap_or(0);
            }
            self.dialog = Some(Dialog::StartFrom);
        }
        if outline {
            if self.outline_h <= 0.0 {
                self.outline_h = m.safe_z.max(1.0);
                self.outline_feed = 1500f64.min(m.max_feed_xy.max(100.0));
            }
            self.dialog = Some(Dialog::Outline);
        }
        if check {
            if let Some((s, _)) = &parsed {
                self.send(ctx, Request::LoadJob { name: s.name.clone(), lines: (*s.lines).clone() });
                self.send(ctx, Request::Check);
            }
        }
    }

    /// Operacje i szacowany czas każdego pliku projektu (strony płyty), liczone raz na wersję ścieżek.
    fn side_info(&mut self, m: &Machine) -> Vec<(usize, f64)> {
        let key = self.project_key;
        if self.side_info.as_ref().is_none_or(|(k, v)| *k != key || v.len() != self.project_files.len()) {
            let rapid = if m.rapid_xy > 0.0 { m.rapid_xy } else { 3000.0 };
            let v = self.project_files.iter().map(|(_, l)| { let p = gcode::parse(l, rapid); (p.ops.len(), p.est_s) }).collect();
            self.side_info = Some((key, v));
        }
        self.side_info.as_ref().map(|(_, v)| v.clone()).unwrap_or_default()
    }

    /// Karta „Makra”: przycisk dla każdego aktywnego makra maszyny.
    fn macros_body(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, m: &Machine, h: f32) {
        let ok = self.can_move() && self.snap.status.state.is_idle();
        let mut run: Option<String> = None;
        egui::Frame::new().fill(Color32::from_rgb(20, 21, 24)).corner_radius(4.0).inner_margin(8.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_height(h - 16.0);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let active: Vec<&cam_post::Macro> = m.macros.iter().filter(|x| x.enabled).collect();
                if active.is_empty() {
                    ui.label(RichText::new(tr!("Brak aktywnych makr. Dodaj je albo włącz przykładowe w menu Maszyny › Makra…")).color(ui_kit::LABEL));
                } else if !ok {
                    ui.label(RichText::new(tr!("Makra działają, gdy maszyna jest połączona i stoi.")).small().color(ui_kit::LABEL));
                }
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                    for mc in &active {
                        let r = touch_macro_button(ui, &mc.icon, &mc.name, ok, 170.0, TOUCH_BIG).on_hover_text(&mc.gcode);
                        if r.clicked() {
                            run = Some(mc.gcode.clone());
                        }
                    }
                });
                ui.add_space(8.0);
                if ui.link(tr!("Zarządzaj makrami…")).clicked() {
                    self.open_macros = true;
                }
            });
        });
        if let Some(g) = run {
            let lines: Vec<String> = g.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
            self.command(ctx, &lines);
        }
    }

    fn pick_file(&mut self) {
        let Some(p) = rfd::FileDialog::new().add_filter("G-code", &["nc", "ngc", "gcode", "tap", "gc", "cnc", "txt"]).pick_file() else { return };
        match std::fs::read_to_string(&p) {
            Ok(text) => {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.file = Some((name, Arc::new(text.lines().map(String::from).collect())));
                self.source = 1;
            }
            Err(e) => self.notice = Some(tr!("Nie można odczytać {}: {}", p.display(), e)),
        }
    }

    /// Czy program mieści się w polu roboczym maszyny: wymiary, a po połączeniu także
    /// położenie względem zera przedmiotu (czy żaden ruch nie wychodzi poza zakres osi).
    /// Błąd: (krótki napis na plakietkę, opis).
    fn fits(&self, p: &Parsed, m: &Machine) -> Result<(), (String, String)> {
        let Some((lo, hi)) = p.bounds else { return Ok(()) };
        let size = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
        let travel = [m.travel_x, m.travel_y, m.travel_z];
        for (i, a) in ["X", "Y", "Z"].iter().enumerate() {
            if travel[i] > 0.0 && size[i] > travel[i] + 1e-6 {
                return Err((tr!("za duży na pole").into(), tr!("program większy niż pole robocze w {}: {} > {} mm", *a, num(size[i]), num(travel[i]))));
            }
        }
        // po połączeniu: pole robocze w układzie przedmiotu (z przesunięcia zera)
        const EPS: f64 = 0.01;
        let out = |axis: &str, v: f64, limit: f64| {
            (
                tr!("poza polem").to_string(),
                tr!("program wychodzi poza pole robocze w {}: dojeżdża do {} {}, a maszyna sięga tylko do {} {} — przesuń zero przedmiotu albo detal", axis, axis, num(v), axis, num(limit)),
            )
        };
        if let Some([x0, y0, x1, y1]) = self.machine_area(m) {
            if lo[0] < x0 - EPS {
                return Err(out("X", lo[0], x0));
            }
            if hi[0] > x1 + EPS {
                return Err(out("X", hi[0], x1));
            }
            if lo[1] < y0 - EPS {
                return Err(out("Y", lo[1], y0));
            }
            if hi[1] > y1 + EPS {
                return Err(out("Y", hi[1], y1));
            }
        }
        // Z: góra osi to Z maszyny 0, w dół do −skoku
        if let (Some(wco), true) = (self.snap.status.wco.filter(|_| self.snap.conn.is_connected()), m.travel_z > 0.0) {
            if hi[2] + wco[2] > EPS {
                return Err(out("Z", hi[2], -wco[2]));
            }
            if lo[2] + wco[2] < -m.travel_z - EPS {
                return Err(out("Z", lo[2], -m.travel_z - wco[2]));
            }
        }
        Ok(())
    }

    /// Ścieżka programu na widoku: wykonana część na zielono.
    pub(super) fn paint_program(&self, painter: &egui::Painter, p: &Parsed, done: usize, to: &dyn Fn(f64, f64, f64) -> egui::Pos2) {
        let n = p.segs.len();
        let step = (n / 150_000).max(1);
        let done_c = Stroke::new(2.0, GREEN);
        let todo_c = Stroke::new(1.3, Color32::from_rgb(118, 134, 158));
        let rapid_c = Stroke::new(1.0, Color32::from_rgb(70, 76, 86));
        let mut shapes = Vec::with_capacity(n / step);
        for s in p.segs.iter().step_by(step) {
            let stroke = if s.line < done { if s.rapid { Stroke::new(1.0, GREEN.gamma_multiply(0.4)) } else { done_c } } else if s.rapid { rapid_c } else { todo_c };
            shapes.push(egui::Shape::line_segment([to(s.a[0], s.a[1], s.a[2]), to(s.b[0], s.b[1], s.b[2])], stroke));
        }
        painter.extend(shapes);
    }

    /// Ramka pauzy programu (ręczna zmiana narzędzia).
    pub(super) fn pause_box(&mut self, ctx: &egui::Context, m: &Machine) {
        let Some(JobState::Paused(info)) = self.job_state() else { return };
        if matches!(self.dialog, Some(Dialog::Probe)) {
            return; // okno sondy przykrywa — wraca po jego zamknięciu
        }
        let mut probe = false;
        let mut resume = false;
        let mut stop = false;
        let title = if info.tool.is_some() || info.reason == PauseReason::ToolChange { tr!("Zmiana narzędzia — program wstrzymany") } else { tr!("Pauza programu (M0)") };
        egui::Window::new(RichText::new(title).size(17.0).color(AMBER))
            .id(egui::Id::unique("ctl_pause"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_TOP, [0.0, 50.0])
            .frame(egui::Frame::window(&ctx.global_style()).fill(Color32::from_rgb(43, 37, 22)).stroke(Stroke::new(1.5, AMBER)))
            .show(ctx, |ui| {
                ui.set_width(560.0);
                let head = match info.tool {
                    Some(t) => tr!("Włóż narzędzie T{}", t),
                    None => tr!("Program czeka na Ciebie").into(),
                };
                ui.label(RichText::new(head).size(18.0).strong().color(Color32::WHITE));
                if !info.note.is_empty() {
                    ui.label(RichText::new(&info.note).size(15.0));
                }
                ui.label(RichText::new(tr!("Maszyna stoi, wrzeciono wyłączone. Możesz ruszać ręcznie i mierzyć sondą — zero X/Y zostaje bez zmian.")).small().color(ui_kit::LABEL));
                ui.add_space(6.0);
                steps(ui, &[tr!("Wymień narzędzie.").into(), tr!("Zmierz długość nowego narzędzia sondą Z.").into()]);
                ui.horizontal(|ui| {
                    ui.add_space(36.0);
                    if touch_button(ui, tr!("Sonda Z"), None, true, 160.0, TOUCH).clicked() {
                        probe = true;
                    }
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if touch_button(ui, tr!("Kontynuuj program"), Some(GREEN), self.snap.status.state.is_idle(), 300.0, TOUCH_BIG).clicked() {
                        resume = true;
                    }
                    if touch_button(ui, tr!("Przerwij"), Some(RED), true, 160.0, TOUCH_BIG).clicked() {
                        stop = true;
                    }
                });
            });
        if probe {
            self.open_probe(m, Some(&info));
        }
        if resume {
            self.send(ctx, Request::Resume);
        }
        if stop {
            self.stop_requested = true;
            self.send(ctx, Request::Stop);
        }
    }

    pub(super) fn job_dialog_title(&self, d: Dialog) -> String {
        match d {
            Dialog::Start => tr!("Start programu — sprawdź przed ruszeniem").into(),
            Dialog::StartFrom => tr!("Zacznij od… — wznowienie w środku programu").into(),
            Dialog::Outline => tr!("Objedź obrys programu").into(),
            Dialog::JobError => match self.job_state() {
                Some(JobState::Error { line, .. }) => tr!("Sterownik odrzucił linię {}", line + 1),
                _ => tr!("Błąd programu").into(),
            },
            Dialog::JobEnd => match self.job_state() {
                Some(JobState::Done) => tr!("Program zakończony").into(),
                Some(JobState::Stopped) => tr!("Zatrzymano").into(),
                Some(JobState::Alarm { .. }) => tr!("Program przerwany — alarm").into(),
                Some(JobState::Lost) => tr!("Połączenie zerwane w trakcie programu").into(),
                Some(JobState::Checked { .. }) => tr!("Sprawdzanie programu").into(),
                _ => tr!("Program").into(),
            },
            _ => String::new(),
        }
    }

    /// Treść okien programu. `close` zamyka okno, `next` otwiera inne.
    pub(super) fn job_dialog(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, d: Dialog, m: &Machine, close: &mut bool, next: &mut Option<Dialog>) {
        let parsed = self.parsed(m);
        let right = |ui: &mut egui::Ui, add: &mut dyn FnMut(&mut egui::Ui)| {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| add(ui));
            });
        };
        match d {
            Dialog::Start => {
                let Some((s, p)) = parsed else {
                    *close = true;
                    return;
                };
                ui.label(RichText::new(format!("{} · {} · {}", s.name, tr!("{} linii", s.lines.len()), tr!("ok. {}", mmss(p.est_s)))).size(15.0).strong());
                ui.add_space(4.0);
                let fits = self.fits(&p, m);
                check_row(ui, fits.is_ok(), true, &fits.clone().err().map(|e| e.1).unwrap_or_else(|| tr!("Program mieści się w polu roboczym").into()), tr!("sprawdza program"));
                // narzędzie z komentarza przed pierwszym ruchem programu
                let first_move = p.segs.first().map_or(s.lines.len(), |g| g.line);
                let tool = gcode::tool_before(&s.lines, first_move).map(|(t, note)| if note.is_empty() { format!("T{t}") } else { note });
                let items = [
                    match &tool {
                        Some(t) => tr!("W uchwycie jest właściwe narzędzie: {}", t),
                        None => tr!("W uchwycie jest właściwe narzędzie").into(),
                    },
                    tr!("Zero X, Y i Z ustawione dla tego materiału").into(),
                    tr!("Materiał zamocowany, płytka sondy zdjęta").into(),
                    tr!("Odciąg i osłony włączone").into(),
                ];
                for (i, t) in items.iter().enumerate() {
                    if check_row(ui, self.start_checks[i], false, t, "") {
                        self.start_checks[i] = !self.start_checks[i];
                    }
                }
                ui.label(RichText::new(tr!("Zaznacz palcem każdy punkt. Tego okna nie będzie, gdy wyłączysz „Pytaj przed startem” w ustawieniach.")).small().color(ui_kit::LABEL));
                let ok = fits.is_ok() && self.start_checks.iter().all(|c| *c) && self.snap.status.state.is_idle();
                let mut go = false;
                right(ui, &mut |ui| {
                    if touch_icon_button(ui, Some(Icon::Play), tr!("Start"), Some(GREEN), ok, 200.0, TOUCH_BIG).clicked() {
                        go = true;
                    }
                    if touch_button(ui, tr!("Anuluj"), None, true, 120.0, TOUCH).clicked() {
                        *close = true;
                    }
                });
                if go {
                    self.load_and_start(ctx, &s, 0, Vec::new());
                    *close = true;
                }
            }
            Dialog::StartFrom => {
                let Some((s, p)) = parsed else {
                    *close = true;
                    return;
                };
                let opts = [tr!("Od operacji").to_string(), tr!("Od linii G-code").into()];
                let mut mode = if p.ops.is_empty() { 1 } else { self.from_mode };
                segmented(ui, &opts, &mut mode, !p.ops.is_empty(), TOUCH);
                self.from_mode = mode;
                ui.add_space(4.0);
                let from = if mode == 0 {
                    egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                        for (i, (line, name)) in p.ops.iter().enumerate() {
                            let end = p.ops.get(i + 1).map_or(s.lines.len(), |o| o.0);
                            let on = self.from_op == i;
                            let r = egui::Frame::new()
                                .fill(if on { BLUE.gamma_multiply(0.3) } else { Color32::from_rgb(38, 41, 46) })
                                .stroke(Stroke::new(1.0, if on { BLUE } else { Color32::from_rgb(58, 63, 71) }))
                                .corner_radius(8.0)
                                .inner_margin(egui::Margin::symmetric(14, 8))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(RichText::new(format!("{}. {name}", i + 1)).size(16.0).strong().color(Color32::WHITE));
                                    ui.label(RichText::new(tr!("linie {}–{}", line + 1, end)).small().color(ui_kit::LABEL));
                                })
                                .response
                                .interact(egui::Sense::click());
                            if r.clicked() {
                                self.from_op = i;
                            }
                        }
                    });
                    p.ops.get(self.from_op).map_or(0, |o| o.0)
                } else {
                    if self.from_line < 1.0 {
                        self.from_line = 1.0;
                    }
                    pm_row(ui, tr!("Linia"), &mut self.from_line, 1.0, 1.0..=(s.lines.len().max(1) as f64), "", "");
                    self.from_line.round() as usize - 1
                };
                let pre = gcode::resume_preamble(&s.lines, from, m.safe_z, m.spindle_delay, m.max_feed_z.clamp(50.0, 300.0));
                ui.add_space(6.0);
                ui.label(RichText::new(tr!("Przed linią {} Millwise sam:", from + 1)).size(15.0));
                steps(
                    ui,
                    &[
                        tr!("ustawi tryby i układ współrzędnych sprzed tej linii,").into(),
                        tr!("podniesie Z na bezpieczną wysokość i podjedzie nad punkt startu,").into(),
                        tr!("włączy wrzeciono i odczeka, potem zjedzie posuwem do głębokości.").into(),
                    ],
                );
                ui.label(RichText::new(pre.join("  ")).monospace().small().color(ui_kit::LABEL));
                if let Some((t, note)) = gcode::tool_before(&s.lines, from) {
                    let text = if note.is_empty() { format!("T{t}") } else { note };
                    ui.label(RichText::new(tr!("W uchwycie musi być: {}. Jeśli jest inne narzędzie — wymień je i zmierz Z przed startem.", text)).color(AMBER));
                }
                let ok = self.snap.status.state.is_idle() && from < s.lines.len();
                let mut go = false;
                right(ui, &mut |ui| {
                    if touch_button(ui, &tr!("Start od linii {}", from + 1), Some(GREEN), ok, 240.0, TOUCH_BIG).clicked() {
                        go = true;
                    }
                    if touch_button(ui, tr!("Anuluj"), None, true, 120.0, TOUCH).clicked() {
                        *close = true;
                    }
                });
                if go {
                    self.load_and_start(ctx, &s, from, pre);
                    *close = true;
                }
            }
            Dialog::Outline => {
                let Some((_, p)) = parsed else {
                    *close = true;
                    return;
                };
                let Some((lo, hi)) = p.cut_bounds.or(p.bounds) else {
                    *close = true;
                    return;
                };
                ui.label(RichText::new(tr!("Narzędzie przejedzie nad materiałem po prostokącie, który obejmuje cały program. Sprawdzisz, czy wszystko trafi w materiał i ominie zaciski.")).size(15.0));
                ui.label(RichText::new(format!("X {} … {}   Y {} … {}", num(lo[0]), num(hi[0]), num(lo[1]), num(hi[1]))).monospace().size(15.0));
                ui.add_space(4.0);
                pm_row(ui, tr!("Wysokość przejazdu"), &mut self.outline_h, 1.0, 0.5..=100.0, "mm", tr!("nad Z0"));
                pm_row(ui, tr!("Posuw"), &mut self.outline_feed, 250.0, 100.0..=m.max_feed_xy.max(500.0), "mm/min", "");
                let mut go = false;
                right(ui, &mut |ui| {
                    if touch_button(ui, tr!("Jedź po obrysie"), Some(BLUE), self.snap.status.state.is_idle(), 220.0, TOUCH_BIG).clicked() {
                        go = true;
                    }
                    if touch_button(ui, tr!("Anuluj"), None, true, 120.0, TOUCH).clicked() {
                        *close = true;
                    }
                });
                if go {
                    let f = num(self.outline_feed);
                    let (x0, y0, x1, y1) = (num(lo[0]), num(lo[1]), num(hi[0]), num(hi[1]));
                    let cmds = vec![
                        "G90".to_string(),
                        format!("G0Z{}", num(self.outline_h)),
                        format!("G0X{x0}Y{y0}"),
                        format!("G1X{x1}Y{y0}F{f}"),
                        format!("G1X{x1}Y{y1}"),
                        format!("G1X{x0}Y{y1}"),
                        format!("G1X{x0}Y{y0}"),
                    ];
                    self.command(ctx, &cmds);
                    *close = true;
                }
            }
            Dialog::JobError => {
                let Some(JobState::Error { line, code }) = self.job_state() else {
                    *close = true;
                    return;
                };
                let text = self.snap.program.as_ref().and_then(|(_, l)| l.get(line).cloned()).unwrap_or_default();
                egui::Frame::new().fill(Color32::from_rgb(20, 21, 24)).corner_radius(4.0).inner_margin(10.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(format!("{:>6}  {text}", line + 1)).monospace().size(15.0));
                });
                ui.label(RichText::new(format!("error:{code} — {}", error_text(code))).size(15.0).color(RED));
                ui.label(RichText::new(tr!("Maszyna jest wstrzymana. Linia nie została wykonana — dalsza praca może dać zły detal.")).size(15.0));
                let mut cont = false;
                let mut stop = false;
                right(ui, &mut |ui| {
                    if touch_button(ui, tr!("Zatrzymaj"), Some(RED), true, 180.0, TOUCH_BIG).clicked() {
                        stop = true;
                    }
                    if touch_button(ui, tr!("Kontynuuj mimo błędu"), None, true, 220.0, TOUCH).clicked() {
                        cont = true;
                    }
                });
                if cont {
                    self.send(ctx, Request::Resume);
                    *close = true;
                }
                if stop {
                    self.stop_requested = true;
                    self.send(ctx, Request::Stop);
                    *close = true;
                }
            }
            Dialog::JobEnd => {
                let job = self.snap.job.clone();
                let Some(j) = job else {
                    *close = true;
                    return;
                };
                let op = parsed.as_ref().and_then(|(_, p)| p.op_at(j.done.saturating_sub(1)).map(|i| p.ops[i].1.clone()));
                let mut home = false;
                let mut from = false;
                let mut unlock = false;
                match &j.state {
                    JobState::Done => {
                        ui.label(RichText::new(tr!("{} — gotowe w {}.", j.name, mmss(j.elapsed_ms as f64 / 1000.0))).size(16.0).color(GREEN));
                    }
                    JobState::Stopped => {
                        let where_ = match &op {
                            Some(o) => tr!("Maszyna zatrzymana na linii {}, w operacji „{}”. Wrzeciono wyłączone.", j.done, o),
                            None => tr!("Maszyna zatrzymana na linii {}. Wrzeciono wyłączone.", j.done),
                        };
                        ui.label(RichText::new(where_).size(16.0));
                        ui.label(RichText::new(tr!("Pozycja jest zachowana. Jeśli maszyna stanęła gwałtownie przy dużym posuwie, mogła zgubić kroki — w razie wątpliwości zbazuj ją.")).color(AMBER));
                        home = true;
                        from = true;
                    }
                    JobState::Alarm { code } => {
                        ui.label(RichText::new(alarm_text(*code)).size(16.0).color(RED));
                        ui.label(RichText::new(tr!("Program przerwany na linii {}.", j.done)).size(15.0));
                        unlock = true;
                        from = true;
                    }
                    JobState::Lost => {
                        ui.label(RichText::new(tr!("Program przerwany na linii {}. Sprawdź kabel USB i zasilanie sterownika, połącz ponownie i zbazuj maszynę.", j.done)).size(16.0).color(RED));
                    }
                    JobState::Checked { errors } => {
                        if errors.is_empty() {
                            ui.label(RichText::new(tr!("Sprawdzono {} linii — sterownik nie zgłosił błędów.", j.total)).size(16.0).color(GREEN));
                        } else {
                            ui.label(RichText::new(tr!("Sterownik odrzucił {} linii:", errors.len())).size(16.0).color(RED));
                            let lines = self.snap.program.as_ref().map(|(_, l)| l.clone());
                            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                                for (line, code) in errors.iter().take(50) {
                                    let t = lines.as_ref().and_then(|l| l.get(*line).cloned()).unwrap_or_default();
                                    ui.label(RichText::new(format!("{:>6}  {t}", line + 1)).monospace());
                                    ui.label(RichText::new(format!("        error:{code} — {}", error_text(*code))).small().color(RED));
                                }
                            });
                        }
                    }
                    _ => {
                        *close = true;
                        return;
                    }
                }
                right(ui, &mut |ui| {
                    if touch_button(ui, "OK", None, true, 120.0, TOUCH_BIG).clicked() {
                        *close = true;
                    }
                    if from && touch_button(ui, tr!("Zacznij od…"), None, true, 150.0, TOUCH).clicked() {
                        *next = Some(Dialog::StartFrom);
                    }
                    if home && touch_button(ui, tr!("Bazuj"), None, true, 120.0, TOUCH).clicked() {
                        *next = Some(Dialog::Home);
                    }
                    if unlock && touch_button(ui, tr!("Odblokuj…"), None, true, 140.0, TOUCH).clicked() {
                        *next = Some(Dialog::Unlock);
                    }
                });
                if *next == Some(Dialog::StartFrom) {
                    self.from_mode = 1;
                    self.from_line = j.done.max(1) as f64;
                }
            }
            _ => {}
        }
    }
}

/// Co zrobić po kliknięciu w pasku pracy maszyny (w innych zakładkach).
pub enum StripAction {
    /// Przejdź do zakładki Sterowanie.
    Open,
    /// Zamroź bieżący projekt jako następny program.
    SetNext,
}

/// Wybór w oknie zamykania programu, gdy maszyna pracuje.
pub enum CloseChoice {
    /// Zamknij okno — proces sterujący dokończy program.
    CloseWindow,
    /// Zatrzymaj maszynę i zamknij.
    StopAndClose,
}

impl ControlTab {
    /// Pasek widać, gdy program pracuje, czeka albo właśnie się skończył.
    pub fn show_strip(&self) -> bool {
        if !self.enabled {
            return false;
        }
        match self.job_state() {
            Some(s) if s.is_active() || s == JobState::Stopping => true,
            Some(JobState::Done | JobState::Stopped | JobState::Alarm { .. } | JobState::Lost) => !self.strip_dismissed,
            _ => false,
        }
    }

    /// Następny program: zamrożona kopia G-code bieżącego projektu.
    pub fn set_next(&mut self, name: String, files: Result<Vec<(String, String)>, String>) {
        match files {
            Ok(f) if !f.is_empty() => {
                let i = self.project_pick.min(f.len() - 1);
                let (suffix, text) = &f[i];
                let n = if suffix.is_empty() { name } else { format!("{name}_{suffix}") };
                self.next = Some((n, Arc::new(text.lines().map(String::from).collect())));
            }
            Ok(_) => self.notice = Some(tr!("Brak programu do wykonania.").into()),
            Err(e) => self.notice = Some(e),
        }
    }

    /// Okno potrzebuje programu z projektu (zakładka niewidoczna, ale trzeba
    /// wystartować program przy zrzutach ekranu).
    pub fn wants_project(&self) -> bool {
        self.dev_autorun
    }

    /// Prośba o uwagę (miganie okna na pasku zadań): program czeka albo się skończył.
    pub fn take_attention(&mut self, ctx: &egui::Context) {
        if let Some(a) = self.attention.take() {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(a));
        }
    }

    /// Pasek pracy maszyny nad zakładkami projektu.
    pub fn job_strip(&mut self, ui: &mut egui::Ui, m: &Machine, can_set_next: bool) -> Option<StripAction> {
        let ctx = ui.ctx().clone();
        self.refresh();
        let state = self.job_state()?;
        let parsed = self.parsed(m);
        let job = self.snap.job.clone()?;
        let (text, color): (String, Color32) = match &state {
            JobState::Running => (tr!("praca").into(), BLUE),
            JobState::Holding => (tr!("wstrzymana").into(), AMBER),
            JobState::Pausing(_) => (tr!("kończy ruchy przed pauzą…").into(), AMBER),
            JobState::Paused(info) => match info.tool {
                Some(t) => (tr!("czeka na zmianę narzędzia T{}", t), AMBER),
                None => (tr!("pauza programu — czeka na Ciebie").into(), AMBER),
            },
            JobState::Error { .. } => (tr!("sterownik odrzucił linię — czeka na decyzję").into(), RED),
            JobState::Stopping => (tr!("zatrzymywanie…").into(), RED),
            JobState::Done => (tr!("program zakończony").into(), GREEN),
            JobState::Stopped => (tr!("zatrzymano").into(), AMBER),
            JobState::Alarm { .. } => (tr!("alarm — program przerwany").into(), RED),
            JobState::Lost => (tr!("połączenie zerwane").into(), RED),
            _ => return None,
        };
        let mut action = None;
        let mut req = None;
        egui::Frame::new()
            .fill(color.gamma_multiply(0.14))
            .stroke(Stroke::new(1.0, color.gamma_multiply(0.8)))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(TOUCH);
                    let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 6.0, color);
                    ui.label(RichText::new(format!("{} — {text}", m.name)).size(15.0).strong().color(Color32::WHITE));
                    let op = parsed.as_ref().and_then(|(_, p)| p.op_at(job.done).map(|i| format!(" · {} {}/{}: {}", tr!("operacja"), i + 1, p.ops.len(), p.ops[i].1)));
                    ui.label(RichText::new(format!("{}{}", job.name, op.unwrap_or_default())).color(ui_kit::LABEL));
                    let frac = if job.total > 0 { job.done as f32 / job.total as f32 } else { 0.0 };
                    let (r, _) = ui.allocate_exact_size(egui::vec2(200.0, 10.0), egui::Sense::hover());
                    ui.painter().rect_filled(r, 5.0, Color32::from_rgb(20, 21, 24));
                    ui.painter().rect_filled(egui::Rect::from_min_size(r.min, egui::vec2(r.width() * frac, r.height())), 5.0, color);
                    let est = parsed.as_ref().map_or(0.0, |(_, p)| p.est_s);
                    ui.label(
                        RichText::new(format!("{:.0}% · {} / {}", frac * 100.0, mmss(job.elapsed_ms as f64 / 1000.0), tr!("ok. {}", mmss(est))))
                            .small()
                            .color(ui_kit::LABEL),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if touch_button(ui, tr!("Sterowanie ›"), Some(BLUE), true, 140.0, TOUCH).clicked() {
                            action = Some(StripAction::Open);
                        }
                        if state.is_active() || state == JobState::Stopping {
                            if touch_icon_button(ui, Some(Icon::Stop), tr!("Stop"), Some(RED), true, 100.0, TOUCH).clicked() {
                                self.stop_requested = true;
                                req = Some(Request::Stop);
                            }
                            match state {
                                JobState::Running => {
                                    if touch_icon_button(ui, Some(Icon::Pause), tr!("Wstrzymaj"), Some(AMBER), true, 140.0, TOUCH).clicked() {
                                        req = Some(Request::Hold);
                                    }
                                }
                                JobState::Holding => {
                                    if touch_icon_button(ui, Some(Icon::Play), tr!("Wznów"), Some(GREEN), true, 140.0, TOUCH).clicked() {
                                        req = Some(Request::Resume);
                                    }
                                }
                                _ => {}
                            }
                            match &self.next {
                                Some((n, _)) => {
                                    if touch_button(ui, tr!("Zmień"), None, can_set_next, 80.0, TOUCH)
                                        .on_hover_text(tr!("Następnym programem będzie bieżący projekt"))
                                        .clicked()
                                    {
                                        action = Some(StripAction::SetNext);
                                    }
                                    ui.label(RichText::new(tr!("następny: {}", n)).small().color(GREEN));
                                }
                                None => {
                                    if touch_button(ui, tr!("Ustaw jako następny"), None, can_set_next, 180.0, TOUCH)
                                        .on_hover_text(tr!("Zamroź G-code tego projektu — będzie gotowy do startu, gdy maszyna skończy"))
                                        .on_disabled_hover_text(tr!("Projekt nie ma jeszcze gotowego G-code"))
                                        .clicked()
                                    {
                                        action = Some(StripAction::SetNext);
                                    }
                                }
                            }
                        } else if touch_button(ui, "OK", None, true, 70.0, TOUCH).clicked() {
                            self.strip_dismissed = true;
                        }
                    });
                });
            });
        if let Some(r) = req {
            self.send(&ctx, r);
        }
        action
    }

    /// Zamykanie okna, gdy program pracuje: pytanie z wyborem.
    pub fn close_dialog(&mut self, ctx: &egui::Context) -> Option<CloseChoice> {
        if !self.close_ask {
            return None;
        }
        let mut choice = None;
        let mut back = false;
        egui::Window::new(RichText::new(tr!("Zamknąć okno Millwise? Maszyna pracuje")).size(17.0))
            .id(egui::Id::unique("ctl_close"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(640.0);
                let progress = self.snap.job.as_ref().map(|j| if j.total > 0 { j.done * 100 / j.total } else { 0 }).unwrap_or(0);
                egui::Frame::new().fill(GREEN.gamma_multiply(0.12)).stroke(Stroke::new(1.0, GREEN)).corner_radius(8.0).inner_margin(12.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(tr!("Maszyną steruje osobny proces — program ({}%) będzie wykonywany dalej, także po zamknięciu okna.", progress))
                            .size(15.0)
                            .color(Color32::from_rgb(169, 226, 187)),
                    );
                });
                ui.add_space(6.0);
                ui.label(RichText::new(tr!("Po ponownym otwarciu Millwise sam połączy się z tym procesem i pokaże postęp.")).size(15.0));
                egui::Frame::new().fill(RED.gamma_multiply(0.12)).stroke(Stroke::new(1.0, RED)).corner_radius(8.0).inner_margin(10.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(tr!("Nie zostawiaj pracującej maszyny bez nadzoru.")).color(Color32::from_rgb(241, 176, 173)));
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if touch_button(ui, tr!("Wróć"), None, true, 120.0, TOUCH_BIG).clicked() {
                        back = true;
                    }
                    if touch_button(ui, tr!("Zamknij okno — maszyna pracuje dalej"), None, true, 300.0, TOUCH_BIG).clicked() {
                        choice = Some(CloseChoice::CloseWindow);
                    }
                    if touch_button(ui, tr!("Zatrzymaj i zamknij"), Some(RED), true, 190.0, TOUCH_BIG).clicked() {
                        choice = Some(CloseChoice::StopAndClose);
                    }
                });
            });
        if back || choice.is_some() {
            self.close_ask = false;
        }
        if let Some(CloseChoice::StopAndClose) = choice {
            self.send(ctx, Request::Stop);
        }
        choice
    }
}

/// „strona_A” → „Strona A”.
fn side_label(suffix: &str) -> String {
    let t = suffix.replace('_', " ");
    let mut c = t.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => t,
    }
}

/// Kafelek strony płyty: nazwa i opis pod nią, zaznaczony w niebieskiej ramce.
fn side_tile(ui: &mut egui::Ui, title: &str, sub: &str, selected: bool, w: f32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 46.0), egui::Sense::click());
    let (fill, stroke) = if selected {
        (Color32::from_rgb(31, 61, 90), Stroke::new(1.5, BLUE))
    } else if resp.hovered() {
        (Color32::from_rgb(44, 48, 54), Stroke::new(1.0, Color32::from_rgb(64, 70, 79)))
    } else {
        (Color32::from_rgb(37, 40, 45), Stroke::new(1.0, Color32::from_rgb(52, 57, 64)))
    };
    let p = ui.painter();
    p.rect(r, 8.0, fill, stroke, egui::StrokeKind::Inside);
    p.text(egui::pos2(r.left() + 12.0, r.top() + 15.0), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(15.0), Color32::from_gray(235));
    p.text(egui::pos2(r.left() + 12.0, r.top() + 32.0), egui::Align2::LEFT_CENTER, sub, egui::FontId::proportional(11.5), Color32::from_rgb(138, 145, 156));
    resp
}

/// Znaczek: kropka i krótki napis w zaokrąglonej ramce (rysowany — stały rozmiar w każdym układzie).
fn chip(ui: &mut egui::Ui, text: &str, c: Color32) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(12.0), c);
    let size = egui::vec2(galley.size().x + 32.0, 24.0);
    let (r, resp) = ui.allocate_exact_size(size, egui::Sense::hover());
    let p = ui.painter();
    p.rect(r, 12.0, c.gamma_multiply(0.15), Stroke::new(1.0, c.gamma_multiply(0.6)), egui::StrokeKind::Inside);
    p.circle_filled(egui::pos2(r.left() + 12.0, r.center().y), 4.0, c);
    p.galley(egui::pos2(r.left() + 22.0, r.center().y - galley.size().y / 2.0), galley, c);
    resp
}
