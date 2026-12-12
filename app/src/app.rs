use cam_i18n::tr;
use crate::doc::{AlignMode, Document};
use crate::history::History;
use crate::sim_panel::SimState;
use crate::storage;
use crate::toolbar::{Group, Sub, Toolbar, ToolbarAction};
use crate::ui_kit;
use crate::ui_machines::MachinesWindow;
use crate::ui_ops::{self, OpsAction, OpsUi};
use crate::ui_tools::ToolsWindow;
use crate::view2d::{colors, op_color, Interaction, View2D, ViewEvent};
use crate::view3d::{View3D, ViewKind};
use cam_geom::Vec2;
use cam_ops::{CutParams, Operation, ToolLibrary};
use cam_post::{Machine, MachineLibrary};
use eframe::egui::{self, Color32, RichText};
use std::path::{Path, PathBuf};

/// Właściciel praw autorskich wyświetlany w „O programie”.
const COPYRIGHT_HOLDER: &str = "Cyryl Sochacki";

/// Czy plik to model STL (po rozszerzeniu).
fn is_stl(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("stl"))
}

/// Czy plik daje model 3D: STL albo obraz (płaskorzeźba ze zdjęcia).
fn is_model_file(p: &Path) -> bool {
    is_stl(p) || cam_io::is_image_path(p)
}

/// Rozszerzenia w oknach wyboru plików.
const OPEN_EXTS: [&str; 14] =
    ["dxf", "DXF", "stl", "STL", "png", "PNG", "jpg", "JPG", "jpeg", "JPEG", "bmp", "BMP", "millwise", "camsoft"];
const IMAGE_EXTS: [&str; 8] = ["png", "PNG", "jpg", "JPG", "jpeg", "JPEG", "bmp", "BMP"];

/// Ustawienia narzędzia „Tekst” i podgląd zarysów liter (względem punktu wstawienia).
struct TextTool {
    text: String,
    height: f64,
    spacing: f64,
    font: crate::text::FontChoice,
    preview: Vec<Vec<Vec2>>,
    /// Dla jakich ustawień policzono podgląd.
    preview_key: Option<(String, u64, u64, crate::text::FontChoice)>,
    error: Option<String>,
}

impl Default for TextTool {
    fn default() -> Self {
        TextTool {
            text: "Millwise".into(),
            height: 10.0,
            spacing: 0.0,
            font: crate::text::FontChoice::Ubuntu,
            preview: Vec::new(),
            preview_key: None,
            error: None,
        }
    }
}

impl TextTool {
    fn contours(&self) -> Result<Vec<cam_geom::Contour>, String> {
        let bytes = self.font.bytes()?;
        crate::text::text_contours(&bytes, &self.text, self.height, self.spacing)
    }

    /// Przelicza podgląd, gdy zmieniły się ustawienia.
    fn refresh(&mut self) {
        let key = (self.text.clone(), self.height.to_bits(), self.spacing.to_bits(), self.font.clone());
        if self.preview_key.as_ref() == Some(&key) {
            return;
        }
        self.preview_key = Some(key);
        match self.contours() {
            Ok(cs) => {
                self.preview = cs.iter().map(|c| c.verts.iter().map(|v| v.p).collect()).collect();
                self.error = None;
            }
            Err(e) => {
                self.preview.clear();
                self.error = Some(e);
            }
        }
    }
}

/// Projekt 2D — praca na krzywych i operacjach; Model 3D — model i operacje 3D
/// w widoku przestrzennym; Symulacja — tylko podgląd obróbki.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ViewMode {
    Project,
    Model,
    Visual,
    /// Sterowanie maszyną (moduł włączany w ustawieniach).
    Control,
}

/// Parametry narzędzi edycji (panel nad rysunkiem).
struct EditParams {
    dx: f64,
    dy: f64,
    angle: f64,
    scale_pct: f64,
    cols: usize,
    rows: usize,
    gap_x: f64,
    gap_y: f64,
}

impl Default for EditParams {
    fn default() -> Self {
        Self { dx: 10.0, dy: 0.0, angle: 90.0, scale_pct: 100.0, cols: 2, rows: 1, gap_x: 5.0, gap_y: 5.0 }
    }
}

pub struct CamApp {
    doc: Document,
    tools: ToolLibrary,
    tools_window: ToolsWindow,
    machines: MachineLibrary,
    machines_window: MachinesWindow,
    macros_window: crate::ui_macros::MacrosWindow,
    /// Ostatnio otwierane pliki (menu Plik), najnowszy pierwszy.
    recent: Vec<PathBuf>,
    toolbar: Toolbar,
    /// Operacja, do której kliknięcia dodają krzywe (None = zostanie utworzona przy pierwszym kliknięciu).
    pick_target: Option<usize>,
    edit: EditParams,
    view2d: View2D,
    view3d: View3D,
    /// Widok zakładki „Model 3D” (własna kamera).
    view_model: View3D,
    sim: SimState,
    mode: ViewMode,
    /// Zakładka robocza (Projekt 2D albo Model 3D), do której wraca zamknięta symulacja.
    work_mode: ViewMode,
    ops_ui: OpsUi,
    error: Option<String>,
    info: Option<String>,
    gcode_preview: Option<Vec<String>>,
    about_open: bool,
    shortcuts_open: bool,
    /// Płaskorzeźba: ustawienia w trakcie przeciągania (siatka liczy się po puszczeniu).
    relief_edit: Option<cam_io::ReliefParams>,
    /// Kształt z krzywych: jak wyżej.
    shape_edit: Option<cam_io::ShapeParams>,
    /// Podgląd płaskorzeźby (adres obrazu, ustawienia, tekstura).
    relief_thumb: Option<(usize, cam_io::ReliefParams, egui::TextureHandle)>,
    /// Wysokość obrysu modelu 3D („Obrys powyżej Z”).
    outline_z: f64,
    /// Grafika, przez którą działa okno (do „O programie”).
    graphics: String,
    logo: Option<egui::TextureHandle>,
    history: History,
    show_history: bool,
    /// Edycja zmiany z parametrami (szyk, skala, obrót) wybranej w historii: krok sprzed niej.
    param_edit: Option<usize>,
    /// Pomiar: punkty A i B.
    measure: (Option<Vec2>, Option<Vec2>),
    /// Narzędzie „Tekst”: treść, wysokość, odstęp, czcionka i podgląd.
    text_tool: TextTool,
    /// Okno automatyzacji (Some = otwarte).
    auto: Option<crate::automation::AutoOptions>,
    /// Element projektu rozwinięty na liście po prawej.
    open_source: Option<usize>,
    /// Krok historii, do którego panel ostatnio przewinął listę.
    history_seen: u64,
    /// Schowek krzywych (Ctrl+C / Ctrl+X → Ctrl+V): kontur i nazwa warstwy.
    clipboard: Vec<crate::doc::ClipItem>,
    /// Zakładka „Sterowanie” i połączenie z procesem sterującym maszyną.
    control: crate::control::ControlTab,
    /// Okno „Ustawienia programu” i jego dział (0 ogólne, 1 widok, 2 moduły).
    settings_open: bool,
    settings_page: u8,
    /// Zamknięcie okna potwierdzone (maszyna pracuje dalej albo została zatrzymana).
    close_confirmed: bool,
    /// Niezapisane zmiany: co zrobić po pytaniu „Zapisać?”.
    unsaved_ask: Option<AfterSave>,
    /// Zamykanie po odpowiedzi na pytanie o niezapisane zmiany.
    quit_confirmed: bool,
}

impl CamApp {
    pub fn new(cc: &eframe::CreationContext<'_>, files: Vec<PathBuf>) -> Self {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        // paski przewijania obok treści, nie na niej (pływające zasłaniały napisy przy prawej krawędzi)
        cc.egui_ctx.all_styles_mut(|st| st.spacing.scroll = egui::style::ScrollStyle::solid());
        let (mut tools, mut tools_warning) = storage::load_tools();
        // biblioteka sprzed zestawu podstawowego: brakujące narzędzia dochodzą raz
        let mut tools_info = None;
        if let Some(n) = tools.upgrade_defaults() {
            if let Err(e) = storage::save_tools(&tools) {
                tools_warning = tools_warning.or(Some(format!("{e:#}")));
            }
            if n > 0 {
                tools_info = Some(tr!("Do biblioteki narzędzi dodano zestaw podstawowy (frezy płaskie, kulowe, V i wiertła 3 / 4 / 6 mm): {} narzędzi.", n));
            }
        }
        let (machines, machines_warning) = storage::load_machines();
        let doc = Document::default();
        let history = History::new(&doc, tr!("Nowy projekt"));
        let mut app = Self {
            doc,
            tools,
            tools_window: ToolsWindow::default(),
            machines,
            machines_window: MachinesWindow::default(),
            macros_window: Default::default(),
            recent: storage::load_recent(),
            toolbar: Toolbar::default(),
            pick_target: None,
            edit: EditParams::default(),
            view2d: View2D::default(),
            view3d: View3D::default(),
            view_model: View3D::default(),
            sim: SimState::with_gpu(storage::saved_gpu_sim()),
            mode: ViewMode::Project,
            work_mode: ViewMode::Project,
            ops_ui: OpsUi::default(),
            error: tools_warning.or(machines_warning),
            info: tools_info,
            gcode_preview: None,
            about_open: false,
            shortcuts_open: false,
            outline_z: -1.0,
            relief_edit: None,
            shape_edit: None,
            relief_thumb: None,
            graphics: cc
                .wgpu_render_state
                .as_ref()
                .map(|rs| {
                    let i = rs.adapter.get_info();
                    format!("{:?} · {}", i.backend, i.name)
                })
                .unwrap_or_else(|| "—".into()),
            logo: None,
            history,
            show_history: true,
            param_edit: None,
            measure: (None, None),
            auto: None,
            text_tool: TextTool::default(),
            open_source: None,
            history_seen: u64::MAX,
            clipboard: Vec::new(),
            control: crate::control::ControlTab::new(
                storage::saved_bool("machine_control", false),
                storage::saved_bool("control_autoconnect", false),
                storage::saved_bool("control_ask_start", true),
            ),
            settings_open: false,
            settings_page: 0,
            close_confirmed: false,
            unsaved_ask: None,
            quit_confirmed: false,
        };
        let m = app.machine();
        app.control.startup(&cc.egui_ctx, &m);
        let mut files = files.into_iter();
        if let Some(p) = files.next() {
            app.open_any(p);
        }
        let more: Vec<PathBuf> = files.collect();
        if !more.is_empty() {
            app.add_files(more);
            app.info = None;
        }
        // dla programisty / zrzutów ekranu: MILLWISE_OPEN=3d,tools,machines
        if let Ok(v) = std::env::var("MILLWISE_OPEN") {
            for w in v.split(',') {
                match w.trim() {
                    "3d" => app.mode = ViewMode::Visual,
                    "bottom" => app.view3d.bottom_view = true,
                    w if w.starts_with("simat=") => {
                        app.mode = ViewMode::Visual;
                        app.sim.jump_to_fraction = w[6..].parse().ok();
                    }
                    "model" => app.mode = ViewMode::Model,
                    "control" => {
                        app.control.enabled = true;
                        app.mode = ViewMode::Control;
                    }
                    "settings" => {
                        app.settings_open = true;
                        app.settings_page = 2;
                    }
                    // zrzuty ekranu: połączenie z podanym portem (np. sim:grbl), bez zapisu maszyny
                    w if w.starts_with("connect=") => {
                        let mut m = app.machine();
                        m.port = w[8..].to_string();
                        app.control.enabled = true;
                        app.mode = ViewMode::Control;
                        app.control.connect(&cc.egui_ctx, &m);
                    }
                    w if w.starts_with("dialog=") => app.control.dev_dialog(&w[7..]),
                    "projecttab" => app.mode = ViewMode::Project,
                    "closeask" => app.control.close_ask = true,
                    "unsaved" => app.unsaved_ask = Some(AfterSave::New),
                    "ports" => {
                        app.control.enabled = true;
                        app.mode = ViewMode::Control;
                        app.control.dev_open_ports();
                    }
                    "hidepaths" => app.sim.show_paths = false,
                    "simpaths" => app.sim.choose_paths(),
                    w if w.starts_with("tool=") => {
                        let n = w[5..].parse().unwrap_or(1);
                        app.tools_window.open_number(&app.tools, n);
                    }
                    "nopaths" => {
                        app.sim.show_paths = false;
                        app.sim.show_model = false;
                    }
                    "simend" => {
                        app.mode = ViewMode::Visual;
                        app.sim.jump_to_end = true;
                    }
                    "tools" => app.tools_window.open = true,
                    "machines" => app.machines_window.open = true,
                    "spindle" => app.machines_window.open_spindle(),
                    "macros" => app.macros_window.open = true,
                    "about" => app.about_open = true,
                    "keys" => app.shortcuts_open = true,
                    "auto" => app.open_automation(),
                    "rough3d" => {
                        app.toolbar.set(Sub::Rough3D);
                        app.ensure_target();
                    }
                    "cutout" => {
                        app.toolbar.set(Sub::Cutout3D);
                        app.pick_target = None;
                        let ctx = cc.egui_ctx.clone();
                        app.create_cutout(&ctx);
                    }
                    "waterline" => {
                        app.toolbar.set(Sub::Finish3D);
                        app.pick_target = None;
                        if let Some(i) = app.ensure_target() {
                            if let cam_ops::OpKind::Finish3D(p) = &mut app.doc.ops[i].kind {
                                p.strategy = cam_ops::Finish3DStrategy::Waterline;
                            }
                        }
                    }
                    "shape" => {
                        for i in 0..app.doc.contours.len() {
                            let v = app.doc.contours[i].contour.closed;
                            app.doc.set_selected(i, v);
                        }
                        app.create_shape(&cc.egui_ctx);
                    }
                    "spiral" => {
                        app.toolbar.set(Sub::Finish3D);
                        app.pick_target = None;
                        if let Some(i) = app.ensure_target() {
                            if let cam_ops::OpKind::Finish3D(p) = &mut app.doc.ops[i].kind {
                                p.strategy = cam_ops::Finish3DStrategy::Spiral;
                            }
                        }
                    }
                    "combined" => {
                        app.toolbar.set(Sub::Finish3D);
                        app.pick_target = None;
                        if let Some(i) = app.ensure_target() {
                            if let cam_ops::OpKind::Finish3D(p) = &mut app.doc.ops[i].kind {
                                p.strategy = cam_ops::Finish3DStrategy::Combined;
                            }
                        }
                    }
                    "finish3d" => {
                        app.toolbar.set(Sub::Finish3D);
                        app.pick_target = None;
                        app.ensure_target();
                    }
                    "silhouette" => {
                        app.doc.model_outline(None);
                    }
                    w if w.starts_with("outline=") => {
                        let z = w[8..].parse().unwrap_or(-1.0);
                        app.doc.model_outline(Some(z));
                    }
                    w if w.starts_with("op=") => {
                        app.doc.selected_op = w[3..].parse().ok().filter(|&i: &usize| i < app.doc.ops.len());
                    }
                    _ => {}
                }
            }
        }
        app
    }

    fn machine(&self) -> Machine {
        self.machines.active().cloned().unwrap_or_default()
    }

    /// Zapamiętuje plik na liście „Ostatnio otwierane”.
    fn remember_recent(&mut self, path: &Path) {
        if path.exists() {
            storage::push_recent(&mut self.recent, path);
            storage::save_recent(&self.recent);
        }
    }

    /// Nowy projekt, otwarcie pliku albo zamknięcie — najpierw pytanie o
    /// niezapisane zmiany bieżącego projektu.
    fn request(&mut self, ctx: &egui::Context, action: AfterSave) {
        if self.history.modified(&self.doc) {
            self.unsaved_ask = Some(action);
        } else {
            self.run_after(ctx, action);
        }
    }

    fn run_after(&mut self, ctx: &egui::Context, action: AfterSave) {
        match action {
            AfterSave::New => self.new_project(),
            AfterSave::Open(None) => self.open_dialog(),
            AfterSave::Open(Some(p)) => self.open_any(p),
            AfterSave::Quit => {
                self.quit_confirmed = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    /// Pusty projekt (ustawienia półfabrykatu domyślne).
    fn new_project(&mut self) {
        self.set_doc(Document::default());
        self.history.reset(&self.doc, tr!("Nowy projekt"));
        self.mode = ViewMode::Project;
        self.info = Some(tr!("Nowy projekt").into());
    }

    /// Okno „Zapisać zmiany?” przed nowym projektem, otwarciem pliku albo zamknięciem.
    fn unsaved_dialog(&mut self, ctx: &egui::Context) {
        let Some(action) = self.unsaved_ask.clone() else { return };
        let what = match action {
            AfterSave::New => tr!("przed utworzeniem nowego projektu"),
            AfterSave::Open(_) => tr!("przed otwarciem innego pliku"),
            AfterSave::Quit => tr!("przed zamknięciem programu"),
        };
        let mut choice = None;
        egui::Window::new(tr!("Niezapisane zmiany"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, -40.0])
            .show(ctx, |ui| {
                ui.set_width(420.0);
                ui.label(RichText::new(tr!("Projekt „{}” ma niezapisane zmiany.", self.doc.file_name())).size(15.0).strong());
                ui.label(tr!("Zapisać je {}?", what));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button(RichText::new(tr!("Zapisz")).strong()).clicked() {
                        choice = Some(0);
                    }
                    if ui.button(tr!("Nie zapisuj")).clicked() {
                        choice = Some(1);
                    }
                    if ui.button(tr!("Anuluj")).clicked() {
                        choice = Some(2);
                    }
                });
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            choice = Some(2);
        }
        match choice {
            Some(0) => {
                self.unsaved_ask = None;
                // zapis anulowany w oknie wyboru pliku albo nieudany: zostajemy przy projekcie
                if self.save_project(false) {
                    self.run_after(ctx, action);
                }
            }
            Some(1) => {
                self.unsaved_ask = None;
                self.run_after(ctx, action);
            }
            Some(_) => self.unsaved_ask = None,
            None => {}
        }
    }

    fn open_any(&mut self, path: PathBuf) {
        self.remember_recent(&path);
        // .camsoft — projekty z wcześniejszej wersji (przed zmianą nazwy)
        let is_project = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("millwise") || e.eq_ignore_ascii_case("camsoft"));
        if is_project {
            self.open_project(&path);
        } else if is_model_file(&path) {
            // STL albo zdjęcie otwierane jako nowy projekt z samym modelem
            let mut doc = Document::default();
            doc.stock = std::mem::take(&mut self.doc.stock);
            doc.stock.model = None;
            doc.stock.two_sided = None;
            doc.path = Some(path.clone());
            doc.finish_load();
            self.set_doc(doc);
            self.add_model(&path);
            self.doc.place_at_origin();
            self.doc.edit_label = None;
            self.history.reset(&self.doc, tr!("Otwarto {}", self.doc.file_name()));
        } else {
            self.open_dxf(path);
        }
    }

    /// Wczytuje STL albo zdjęcie (płaskorzeźba) jako model 3D bieżącego projektu
    /// (zastępuje poprzedni model).
    fn add_model(&mut self, path: &Path) -> bool {
        let name = path.file_name().map_or("model.stl".into(), |n| n.to_string_lossy().into_owned());
        let model = if cam_io::is_image_path(path) {
            cam_io::load_image(path).map(|img| {
                let params = cam_io::ReliefParams::for_image(&img);
                crate::model3d::Model3D::from_relief(name, img, params)
            })
        } else {
            cam_io::load_stl(path).map(|mesh| crate::model3d::Model3D::new(name, mesh, 1.0))
        };
        match model {
            Ok(model) => {
                self.doc.set_model(model);
                self.view2d.fit_requested = true;
                self.view3d.fit_requested = true;
                self.view_model.fit_requested = true;
                // model 3D: od razu widok przestrzenny
                self.mode = ViewMode::Model;
                true
            }
            Err(e) => {
                self.error = Some(format!("{}: {e:#}", path.display()));
                false
            }
        }
    }

    fn open_dxf(&mut self, path: PathBuf) {
        match Document::load_dxf(&path) {
            Ok(mut doc) => {
                doc.stock = std::mem::take(&mut self.doc.stock);
                // rysunek zawsze w tym samym miejscu: lewy dolny róg półfabrykatu = 0,0
                doc.place_at_origin();
                self.set_doc(doc);
            }
            Err(e) => self.error = Some(format!("{e:#}")),
        }
    }

    fn open_project(&mut self, path: &Path) {
        match storage::load_project(path, &mut self.tools) {
            Ok((doc, lib_changed)) => {
                if lib_changed {
                    self.save_tools();
                    self.info = Some(tr!("Do biblioteki dodano narzędzia z projektu.").into());
                }
                self.set_doc(doc);
            }
            Err(e) => self.error = Some(format!("{e:#}")),
        }
    }

    fn set_doc(&mut self, doc: Document) {
        self.doc = doc;
        self.param_edit = None;
        self.open_source = None;
        // ustawienie przy wczytaniu (np. zero w 0,0) nie jest krokiem historii
        self.doc.edit_label = None;
        self.doc.step_param = None;
        self.history.reset(&self.doc, tr!("Otwarto {}", self.doc.file_name()));
        self.stop_mode();
        self.gcode_preview = None;
        self.view2d.fit_requested = true;
        self.view3d.fit_requested = true;
    }

    fn save_tools(&mut self) {
        if let Err(e) = storage::save_tools(&self.tools) {
            self.error = Some(tr!("Nie można zapisać biblioteki narzędzi: {:#}", e));
        }
    }

    fn save_machines(&mut self) {
        if let Err(e) = storage::save_machines(&self.machines) {
            self.error = Some(tr!("Nie można zapisać maszyn: {:#}", e));
        }
    }

    fn open_dialog(&mut self) {
        let mut dlg = rfd::FileDialog::new()
            .add_filter(tr!("DXF, STL, zdjęcia i projekty"), &OPEN_EXTS)
            .add_filter("DXF", &["dxf", "DXF"])
            .add_filter("STL", &["stl", "STL"])
            .add_filter(tr!("Zdjęcie — płaskorzeźba (JPG, PNG, BMP)"), &IMAGE_EXTS)
            .add_filter("Projekt Millwise", &["millwise", "camsoft"]);
        if let Some(dir) = self.doc.project_path.as_ref().or(self.doc.path.as_ref()).and_then(|p| p.parent()) {
            dlg = dlg.set_directory(dir);
        }
        if let Some(p) = dlg.pick_file() {
            self.open_any(p);
        }
    }

    /// Plik → Dodaj: dokłada wybrane pliki DXF i projekty do bieżącego projektu.
    fn add_dialog(&mut self) {
        let mut dlg = rfd::FileDialog::new()
            .set_title(tr!("Dodaj do projektu"))
            .add_filter(tr!("DXF, STL, zdjęcia i projekty"), &OPEN_EXTS)
            .add_filter("DXF", &["dxf", "DXF"])
            .add_filter("STL", &["stl", "STL"])
            .add_filter(tr!("Zdjęcie — płaskorzeźba (JPG, PNG, BMP)"), &IMAGE_EXTS)
            .add_filter("Projekt Millwise", &["millwise", "camsoft"]);
        if let Some(dir) = self.doc.project_path.as_ref().or(self.doc.path.as_ref()).and_then(|p| p.parent()) {
            dlg = dlg.set_directory(dir);
        }
        if let Some(paths) = dlg.pick_files() {
            self.add_files(paths);
        }
    }

    /// Dodaje pliki jako kolejne elementy; do pustego projektu pierwszy plik jest po prostu otwierany.
    fn add_files(&mut self, paths: Vec<PathBuf>) {
        let mut added = Vec::new();
        for path in paths {
            self.remember_recent(&path);
            if self.doc.contours.is_empty() && self.doc.ops.is_empty() && self.doc.stock.model.is_none() {
                self.open_any(path);
                continue;
            }
            if is_model_file(&path) {
                if self.add_model(&path) {
                    added.push(tr!("{}: model 3D", self.doc.stock.model.as_ref().map_or(String::new(), |m| m.name.clone())));
                }
                continue;
            }
            let is_project =
                path.extension().is_some_and(|e| e.eq_ignore_ascii_case("millwise") || e.eq_ignore_ascii_case("camsoft"));
            let loaded = if is_project {
                storage::load_project(&path, &mut self.tools).map(|(d, lib_changed)| {
                    if lib_changed {
                        self.save_tools();
                    }
                    d
                })
            } else {
                Document::load_dxf(&path)
            };
            match loaded {
                Ok(other) => {
                    let name = other.file_name();
                    let machine = self.machine();
                    let width = machine.travel_x - 2.0 * self.doc.stock.margin;
                    let (n, ops) = self.doc.merge(other, Some(width));
                    added.push(if ops > 0 { tr!("{}: {} krzywych, {} operacji", name, n, ops) } else { tr!("{}: {} krzywych", name, n) });
                }
                Err(e) => self.error = Some(format!("{}: {e:#}", path.display())),
            }
        }
        if !added.is_empty() {
            self.open_source = self.doc.sources.len().checked_sub(1);
            self.stop_mode();
            self.view2d.fit_requested = true;
            self.info = Some(tr!("Dodano do projektu:\n{}\n\nNowe elementy stoją obok dotychczasowych i są zaznaczone — można je od razu przesunąć.",
                added.join("\n")
            ));
        }
    }

    fn file_stem(&self) -> String {
        self.doc
            .project_path
            .as_ref()
            .or(self.doc.path.as_ref())
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "program".into())
    }

    /// Zapisuje projekt; `true`, gdy się udało.
    fn save_project(&mut self, ask: bool) -> bool {
        let path = match (&self.doc.project_path, ask) {
            (Some(p), false) => p.clone(),
            _ => {
                let mut dlg = rfd::FileDialog::new()
                    .add_filter("Projekt Millwise", &["millwise"])
                    .set_file_name(format!("{}.millwise", self.file_stem()));
                if let Some(dir) = self.doc.path.as_ref().and_then(|p| p.parent()) {
                    dlg = dlg.set_directory(dir);
                }
                let Some(mut p) = dlg.save_file() else { return false };
                if p.extension().is_none() {
                    p.set_extension("millwise");
                }
                p
            }
        };
        match storage::save_project(&self.doc, &self.tools, &path) {
            Ok(()) => {
                self.remember_recent(&path);
                self.doc.project_path = Some(path.clone());
                self.history.mark_saved(&mut self.doc);
                self.info = Some(tr!("Zapisano projekt {}", path.display()));
                true
            }
            Err(e) => {
                self.error = Some(format!("{e:#}"));
                false
            }
        }
    }

    /// Ścieżki gotowe do G-code: czeka na operacje 3D liczone w tle.
    fn ensure_complete(&mut self) {
        self.ensure_generated();
        if self.doc.computing_3d() {
            self.doc.wait_3d();
            self.ensure_generated();
        }
    }

    /// „Obrabiaj”: zakładka Sterowanie z programem z bieżącego projektu.
    fn open_machining(&mut self) {
        if !self.control.enabled {
            return;
        }
        self.stop_mode();
        self.ensure_complete();
        self.control.use_project();
        self.mode = ViewMode::Control;
    }

    fn export_gcode(&mut self) {
        self.ensure_complete();
        let machine = self.machine();
        let files = match self.doc.gcode(&self.tools, &machine) {
            Ok(f) => f,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        let ext = machine.extension().to_string();
        let mut dlg = rfd::FileDialog::new()
            .add_filter("G-code", &[ext.as_str(), "nc", "ngc", "gcode", "tap"])
            .set_file_name(format!("{}.{ext}", self.file_stem()));
        if let Some(dir) = self.doc.project_path.as_ref().or(self.doc.path.as_ref()).and_then(|p| p.parent()) {
            dlg = dlg.set_directory(dir);
        }
        let Some(p) = dlg.save_file() else { return };
        let mut written = Vec::new();
        for (suffix, text) in &files {
            let path = if suffix.is_empty() {
                p.clone()
            } else {
                let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                p.with_file_name(format!("{stem}_{suffix}.{ext}"))
            };
            if let Err(e) = std::fs::write(&path, text) {
                self.error = Some(tr!("Nie można zapisać {}: {}", path.display(), e));
                return;
            }
            written.push(path.display().to_string());
        }
        self.info = Some(tr!("Zapisano G-code:\n{}", written.join("\n")));
    }

    fn ensure_generated(&mut self) {
        // w oknie programu operacje 3D liczą się w tle
        self.doc.background3d = true;
        self.doc.poll_3d();
        if self.doc.ops_dirty {
            let machine = self.machine();
            self.doc.regenerate(&self.tools, Some(&machine));
            if self.gcode_preview.is_some() {
                self.gcode_preview = self.preview_lines().ok();
            }
        }
    }

    fn preview_lines(&self) -> Result<Vec<String>, String> {
        let files = self.doc.gcode(&self.tools, &self.machine())?;
        let mut lines = Vec::new();
        for (suffix, text) in files {
            if !suffix.is_empty() {
                lines.push(tr!("(===== plik {} =====)", suffix));
            }
            lines.extend(text.lines().map(String::from));
        }
        Ok(lines)
    }

    // ---------- tryby paska narzędzi ----------

    fn stop_mode(&mut self) {
        self.toolbar.reset();
        self.pick_target = None;
        self.measure = (None, None);
    }

    fn now(ctx: &egui::Context) -> f64 {
        ctx.input(|i| i.time)
    }

    fn handle_toolbar(&mut self, action: ToolbarAction, ctx: &egui::Context) {
        match action {
            ToolbarAction::Create => {
                self.pick_target = None;
                if self.doc.stock.model.is_some() {
                    self.mode = ViewMode::Model;
                    if self.toolbar.current() == Sub::Cutout3D {
                        self.create_cutout(ctx);
                    } else {
                        self.create_3d_op(ctx);
                    }
                }
            }
            ToolbarAction::Changed => {
                self.pick_target = None;
                // grupa 3D — zakładka modelu; inne grupy potrzebują rysunku 2D
                if self.toolbar.group == Group::Model3D && self.doc.stock.model.is_some() {
                    self.mode = ViewMode::Model;
                } else if self.toolbar.group != Group::Model3D && self.mode == ViewMode::Model {
                    self.mode = ViewMode::Project;
                }
            }
            ToolbarAction::Command(sub) => {
                let ok = match sub {
                    Sub::FlipH => self.doc.flip_selected(true),
                    Sub::FlipV => self.doc.flip_selected(false),
                    Sub::ZeroBL | Sub::ZeroCenter | Sub::ZeroTL => {
                        if let Some(sb) = self.doc.stock_box() {
                            let p = match sub {
                                Sub::ZeroBL => sb.min,
                                Sub::ZeroTL => Vec2::new(sb.min.x, sb.max.y),
                                _ => sb.center(),
                            };
                            self.doc.set_zero(p);
                            self.view2d.fit_requested = true;
                            self.view2d.flash(tr!("Zero programu: {}", sub.label().to_lowercase()), Self::now(ctx));
                        }
                        true
                    }
                    Sub::Shape3D => {
                        self.create_shape(ctx);
                        true
                    }
                    _ => true,
                };
                if !ok {
                    self.view2d.flash(tr!("Najpierw zaznacz krzywe"), Self::now(ctx));
                }
            }
        }
    }

    /// Wypukły kształt 3D z zaznaczonych zamkniętych krzywych — nowy model projektu
    /// (zastępuje poprzedni), stojący dokładnie na krzywych.
    fn create_shape(&mut self, ctx: &egui::Context) {
        let now = Self::now(ctx);
        let polys: Vec<Vec<[f64; 2]>> = self
            .doc
            .selected_indices()
            .into_iter()
            .map(|i| &self.doc.contours[i].contour)
            .filter(|c| c.closed && c.verts.len() >= 2)
            .map(|c| c.flatten(0.01).into_iter().map(|q| [q.x, q.y]).collect::<Vec<_>>())
            .filter(|p: &Vec<[f64; 2]>| p.len() >= 3)
            .collect();
        if polys.is_empty() {
            self.mode = ViewMode::Project;
            self.view2d.flash(tr!("Zaznacz zamknięte krzywe (np. napis albo logo), z których ma powstać kształt 3D"), now);
            return;
        }
        let n = polys.len();
        let params = cam_io::ShapeParams::for_shapes(&polys);
        let Some(model) = crate::model3d::Model3D::from_shape(tr!("Kształt z krzywych ({})", n), polys, params) else { return };
        self.doc.set_model_in_place(model);
        self.shape_edit = None;
        self.view_model.fit_requested = true;
        self.view3d.fit_requested = true;
        self.mode = ViewMode::Model;
    }

    /// Wstawia napis: lewy koniec linii bazowej pierwszego wiersza w punkcie `p`.
    fn place_text(&mut self, p: Vec2, ctx: &egui::Context) {
        let now = Self::now(ctx);
        let t = &self.text_tool;
        match t.contours() {
            Ok(cs) if !cs.is_empty() => {
                let first_line = t.text.lines().next().unwrap_or("").to_string();
                let items: Vec<crate::doc::ClipItem> = cs
                    .into_iter()
                    .map(|contour| crate::doc::ClipItem { contour, layer: "TEKST".into(), source: tr!("Tekst: {}", first_line) })
                    .collect();
                let n = items.len();
                self.doc.add_contours(&items, p);
                self.doc.label(crate::history::Mark::new(crate::icons::Icon::Text).badge(crate::history::Badge::Add), tr!("Napis: {}", first_line));
                self.view2d.flash(tr!("Wstawiono napis ({} krzywych, zaznaczone) — teraz np. Grawer albo Kieszeń", n), now);
            }
            Ok(_) => self.view2d.flash(tr!("Wpisz tekst"), now),
            Err(e) => self.error = Some(e),
        }
    }

    /// Narzędzie „Narożniki”: klik krzywej włącza lub wyłącza uszka (dog-bone)
    /// w operacjach wewnętrznych (profil wewnętrzny, kieszeń), do których należy.
    fn toggle_corners(&mut self, i: usize, ctx: &egui::Context) {
        use cam_ops::{OpKind, ProfileSide};
        let now = Self::now(ctx);
        let ops: Vec<usize> = (0..self.doc.ops.len())
            .filter(|&k| self.doc.ops[k].contours.contains(&i))
            .filter(|&k| match &self.doc.ops[k].kind {
                OpKind::Profile(p) => p.side == ProfileSide::Inside,
                OpKind::Pocket(_) => true,
                _ => false,
            })
            .collect();
        let Some(&first) = ops.first() else {
            self.view2d.flash(tr!("Ta krzywa nie należy do profilu wewnętrznego ani kieszeni"), now);
            return;
        };
        let on = match &self.doc.ops[first].kind {
            OpKind::Profile(p) => !p.corners,
            OpKind::Pocket(p) => !p.corners,
            _ => false,
        };
        for &k in &ops {
            match &mut self.doc.ops[k].kind {
                OpKind::Profile(p) => p.corners = on,
                OpKind::Pocket(p) => p.corners = on,
                _ => {}
            }
        }
        self.doc.ops_dirty = true;
        let names: Vec<String> = ops.iter().map(|&k| self.doc.ops[k].name.clone()).collect();
        let state = if on { tr!("włączone") } else { tr!("wyłączone") };
        let mark = crate::history::Mark::op(first, &self.doc.ops[first], crate::history::Badge::Edit);
        self.doc.label(mark, tr!("Uszka w narożnikach {}: {}", state, names.join(", ")));
        self.view2d.flash(tr!("Uszka w narożnikach {}: {}", state, names.join(", ")), now);
    }

    /// Kliknięcie obok (w puste miejsce rysunku): koniec dodawania krzywych i
    /// zamknięcie ustawień operacji. Zmiany są już zapisane w projekcie; operację
    /// otwiera ponownie kliknięcie na liście po lewej albo w historii.
    fn close_op_editor(&mut self, ctx: &egui::Context) {
        let target = self.pick_target.filter(|&t| t < self.doc.ops.len());
        if self.toolbar.current().op_template(1.0).is_some() && target.is_none() {
            return; // wybrany rodzaj operacji, ale operacji jeszcze nie ma — czekamy na krzywą
        }
        let Some(i) = target.or(self.doc.selected_op) else { return };
        let name = self.doc.ops.get(i).map(|o| o.name.clone()).unwrap_or_default();
        if target.is_some() {
            self.stop_mode(); // koniec dodawania krzywych; inne tryby (np. Przesuń) zostają
        }
        self.doc.selected_op = None;
        self.doc.revision += 1;
        self.view2d.flash(tr!("Zapisano: {}", name), Self::now(ctx));
    }

    /// Edycja zmiany wybranej w historii (szyk, skala, obrót): nowe wartości od razu ją przebudowują.
    fn param_edit_panel(&mut self, ctx: &egui::Context, view: egui::Rect) {
        use crate::doc::ParamEdit;
        let Some(base) = self.param_edit else { return };
        // historia poszła gdzie indziej (cofnięcie, inny krok) — koniec edycji
        let pos = self.history.pos();
        let Some(info) = self.history.param_edit(base + 1).cloned().filter(|_| pos == base || pos == base + 1) else {
            self.param_edit = None;
            return;
        };
        let later = self.history.len().saturating_sub(base + 2);
        let e = &mut self.edit;
        let mut changed = false;
        let mut close = false;
        egui::Area::new(egui::Id::unique("param_edit"))
            .fixed_pos(view.min + egui::vec2(10.0, 10.0))
            .order(egui::Order::Middle)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(17, 19, 22, 235))
                    .stroke(egui::Stroke::new(1.5, Color32::from_rgb(61, 127, 224)))
                    .corner_radius(8.0)
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                        ui.horizontal(|ui| match info {
                            ParamEdit::Array { .. } => {
                                ui.strong(tr!("Edycja szyku"));
                                ui.label(tr!("kolumny"));
                                changed |= ui.add(egui::DragValue::new(&mut e.cols).range(1..=100)).changed();
                                ui.label(tr!("wiersze"));
                                changed |= ui.add(egui::DragValue::new(&mut e.rows).range(1..=100)).changed();
                                ui.label(tr!("odstęp X"));
                                changed |= ui.add(egui::DragValue::new(&mut e.gap_x).speed(0.1).suffix(" mm")).changed();
                                ui.label("Y");
                                changed |= ui.add(egui::DragValue::new(&mut e.gap_y).speed(0.1).suffix(" mm")).changed();
                                close = ui.button(tr!("Gotowe")).clicked();
                            }
                            ParamEdit::Scale { .. } => {
                                ui.strong(tr!("Edycja skalowania"));
                                changed |= ui.add(egui::DragValue::new(&mut e.scale_pct).range(1.0..=10000.0).speed(0.5).suffix(" %")).changed();
                                close = ui.button(tr!("Gotowe")).clicked();
                            }
                            ParamEdit::Rotate { .. } => {
                                ui.strong(tr!("Edycja obrotu"));
                                changed |= ui.add(egui::DragValue::new(&mut e.angle).speed(0.5).suffix("°")).changed();
                                close = ui.button(tr!("Gotowe")).clicked();
                            }
                        });
                        let note = if later > 0 {
                            tr!("Uwaga: zmiana usunie {} późniejszych kroków historii (jak cofnięcie i zrobienie od nowa).", later)
                        } else {
                            tr!("Nowe wartości od razu przebudowują zmianę; w historii zostaje jeden krok.").to_string()
                        };
                        ui.label(RichText::new(note).small().color(if later > 0 { Color32::from_rgb(230, 180, 80) } else { ui_kit::LABEL }));
                    });
            });
        if changed {
            self.history.revert_to(&mut self.doc, base);
            self.doc.selected = vec![false; self.doc.contours.len()];
            for &i in info.selection() {
                if let Some(s) = self.doc.selected.get_mut(i) {
                    *s = true;
                }
            }
            let e = &self.edit;
            match info {
                ParamEdit::Array { .. } => {
                    if self.doc.array_with_gaps(e.cols, e.rows, e.gap_x, e.gap_y) {
                        let (c, r) = (e.cols, e.rows);
                        self.doc.label(crate::history::Mark::new(crate::icons::Icon::Array), tr!("Szyk {} × {}", c, r));
                    }
                }
                ParamEdit::Scale { .. } => {
                    self.doc.scale_selected(e.scale_pct / 100.0);
                }
                ParamEdit::Rotate { .. } => {
                    self.doc.rotate_selected(e.angle);
                }
            }
        }
        if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.param_edit = None;
        }
    }

    /// Nowa operacja 3D od razu po wybraniu wariantu: bez krzywych obejmuje cały
    /// półfabrykat, a zaznaczone krzywe zamknięte stają się jej granicami.
    fn create_3d_op(&mut self, ctx: &egui::Context) {
        let Some(i) = self.ensure_target() else { return };
        let sel: Vec<usize> = self.doc.selected_indices().into_iter().filter(|&k| self.doc.contours[k].contour.closed).collect();
        self.doc.add_op_contours(i, &sel);
        self.doc.selected_op = Some(i);
        let name = self.doc.ops[i].name.clone();
        let msg = if sel.is_empty() {
            tr!("Dodano: {} (cały półfabrykat)", name)
        } else {
            tr!("Dodano: {} (granice: {} krz.)", name, sel.len())
        };
        self.view2d.flash(msg, Self::now(ctx));
    }

    /// Wycięcie detalu po sylwetce modelu: krzywa sylwetki (istniejąca albo nowa,
    /// warstwa MODEL) i profil zewnętrzny z mostkami na całą grubość, na końcu programu.
    fn create_cutout(&mut self, ctx: &egui::Context) {
        let now = Self::now(ctx);
        let src = tr!("Model: sylwetka");
        let outer = |doc: &Document, k: usize| {
            let c = &doc.contours[k];
            doc.layers.get(c.layer).is_some_and(|l| l.name == "MODEL")
                && doc.sources.get(c.source).is_some_and(|s| s == src)
                && c.contour.closed
                && c.contour.signed_area() > 0.0
        };
        let mut idx: Vec<usize> = (0..self.doc.contours.len()).filter(|&k| outer(&self.doc, k)).collect();
        if idx.is_empty() {
            let n0 = self.doc.contours.len();
            self.doc.model_outline(None);
            idx = (n0..self.doc.contours.len()).filter(|&k| outer(&self.doc, k)).collect();
        }
        if idx.is_empty() {
            self.view2d.flash(tr!("Nie udało się wyznaczyć sylwetki modelu"), now);
            return;
        }
        let Some(i) = self.ensure_target() else { return };
        self.doc.add_op_contours(i, &idx);
        // zaznaczenie sylwetki nie może zostać granicą następnej operacji 3D
        self.doc.clear_selection();
        self.doc.selected_op = Some(i);
        self.view2d.flash(tr!("Dodano: {} (po sylwetce modelu, z mostkami)", self.doc.ops[i].name), now);
    }

    /// Operacja docelowa dla klikania; tworzy nową z szablonu wariantu, jeśli trzeba.
    fn ensure_target(&mut self) -> Option<usize> {
        if let Some(t) = self.pick_target.filter(|&t| t < self.doc.ops.len()) {
            return Some(t);
        }
        let machine = self.machine();
        let (kind, depth, label) = self.toolbar.current().op_template(self.doc.stock.thickness)?;
        let tool = self.ops_ui.palette_tool.and_then(|id| self.tools.get(id)).or(self.tools.tools.first())?;
        // V-carving potrzebuje freza stożkowego — weź pierwszy taki z biblioteki, jeśli wybrany nie jest
        let is_v = |t: &cam_ops::Tool| matches!(t.kind, cam_ops::ToolKind::VBit { .. } | cam_ops::ToolKind::Engraver { .. });
        let tool = if matches!(kind, cam_ops::OpKind::VCarve(_)) && !is_v(tool) {
            self.tools.tools.iter().find(|t| is_v(t)).unwrap_or(tool)
        } else {
            tool
        };
        // wycięcie: frez płaski
        let tool = if self.toolbar.current() == Sub::Cutout3D && !matches!(tool.kind, cam_ops::ToolKind::FlatEnd) {
            self.tools.tools.iter().find(|t| matches!(t.kind, cam_ops::ToolKind::FlatEnd)).unwrap_or(tool)
        } else {
            tool
        };
        // wykańczanie 3D: najlepiej frez kulowy (albo z promieniem naroża)
        let is_round = |t: &cam_ops::Tool| matches!(t.kind, cam_ops::ToolKind::BallEnd | cam_ops::ToolKind::BullNose { .. } | cam_ops::ToolKind::TaperedBall { .. });
        let tool = if matches!(kind, cam_ops::OpKind::Finish3D(_)) && !is_round(tool) {
            self.tools.tools.iter().find(|t| matches!(t.kind, cam_ops::ToolKind::BallEnd)).unwrap_or(tool)
        } else {
            tool
        };
        let mut cut = CutParams { depth, safe_z: machine.safe_z, ..Default::default() };
        cut.apply_tool(tool, &self.doc.stock.material);
        // obróbka 3D: domyślnie do najniższej powierzchni widocznej z góry — bez przecinania półfabrykatu
        if cam_ops::needs_model(&kind) {
            if let Some(low) = self.doc.stock.model.as_ref().and_then(|m| m.heights()).and_then(|h| h.lowest_top()) {
                cut.depth = (-low).clamp(0.1, self.doc.stock.thickness.max(0.1));
            }
        }
        let n = self.doc.ops.iter().filter(|o| o.name.starts_with(label)).count() + 1;
        let op = Operation { side: cam_ops::Side::A, name: format!("{label} {n}"), enabled: true, kind, tool_id: tool.id, cut, contours: vec![] };
        let i = self.doc.add_op(op);
        self.pick_target = Some(i);
        Some(i)
    }

    fn handle_view_events(&mut self, events: Vec<ViewEvent>, ctx: &egui::Context) {
        for ev in events {
            match ev {
                ViewEvent::Contour(i) if self.toolbar.current() == Sub::Corners => self.toggle_corners(i, ctx),
                ViewEvent::Contour(i) => {
                    if let Some(t) = self.ensure_target() {
                        if let Err(e) = self.doc.toggle_op_contour(t, i) {
                            self.view2d.flash(e, Self::now(ctx));
                        }
                    } else {
                        self.error = Some(tr!("Biblioteka narzędzi jest pusta — dodaj narzędzie.").into());
                    }
                }
                ViewEvent::Box(found) => {
                    if let Some(t) = self.ensure_target() {
                        self.doc.add_op_contours(t, &found);
                    }
                }
                ViewEvent::Point(p) if self.toolbar.current() == Sub::Text => self.place_text(p, ctx),
                ViewEvent::Point(p) if self.toolbar.current() == Sub::Measure => {
                    self.measure = match self.measure {
                        (Some(a), None) => (Some(a), Some(p)),
                        _ => (Some(p), None),
                    };
                }
                ViewEvent::Point(p) => {
                    if self.toolbar.current() == Sub::ZeroPick {
                        self.doc.set_zero(p);
                        self.view2d.fit_requested = true;
                        self.view2d.flash(tr!("Nowe zero w punkcie X {:.3} Y {:.3}", p.x, p.y), Self::now(ctx));
                        self.stop_mode();
                    }
                }
                ViewEvent::Moved(d) => {
                    self.doc.move_selected(d);
                }
                ViewEvent::Empty => {
                    // klik obok: zamyka okienko narzędzia edycji (szyk, obrót, skala…) i edycję z historii
                    self.param_edit = None;
                    let sub = self.toolbar.current();
                    if sub != Sub::Select && sub.op_template(1.0).is_none() {
                        self.stop_mode();
                    }
                    self.close_op_editor(ctx);
                }
            }
        }
    }

    /// Panel opcji aktywnego narzędzia nad rysunkiem 2D.
    fn tool_options(&mut self, ctx: &egui::Context, view: egui::Rect) {
        let sub = self.toolbar.current();
        if sub == Sub::Select {
            return;
        }
        // zakładka modelu: wariant 3D po lewej od razu dodaje operację — bez paska
        let no_target = self.pick_target.filter(|&t| t < self.doc.ops.len()).is_none();
        if self.mode == ViewMode::Model && sub.group() == Group::Model3D && no_target && self.doc.stock.model.is_some() {
            return;
        }
        let color = if sub.op_template(1.0).is_some() {
            self.pick_target.map_or(sub.group().color(), op_color)
        } else {
            sub.group().color()
        };
        let mut close = false;
        let now = Self::now(ctx);
        let mut nothing_selected = false;
        let mut create3d = false;
        let mode3d = self.mode == ViewMode::Model;
        egui::Area::new(egui::Id::unique("tool_options"))
            .fixed_pos(view.min + egui::vec2(10.0, 10.0))
            .order(egui::Order::Middle)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(17, 19, 22, 235))
                    .stroke(egui::Stroke::new(1.5, color))
                    .corner_radius(8.0)
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.set_max_width((view.width() - 40.0).max(200.0));
                        // okienko rośnie w prawo razem z wartościami, zamiast zawijać pola
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                        let e = &mut self.edit;
                        let doc = &mut self.doc;
                        let mut apply = |ok: bool| {
                            if !ok {
                                nothing_selected = true;
                            }
                        };
                        match sub {
                            Sub::Move => {
                                ui.horizontal(|ui| {
                                    ui.strong(tr!("Przesuń"));
                                    ui.label(RichText::new(tr!("przeciągnij zaznaczone myszą lub:")).weak());
                                    ui.label("ΔX");
                                    ui.add(egui::DragValue::new(&mut e.dx).speed(0.1).suffix(" mm"));
                                    ui.label("ΔY");
                                    ui.add(egui::DragValue::new(&mut e.dy).speed(0.1).suffix(" mm"));
                                    if ui.button(tr!("Przesuń")).clicked() {
                                        apply(doc.move_selected(Vec2::new(e.dx, e.dy)));
                                    }
                                });
                            }
                            Sub::Text => {
                                let tt = &mut self.text_tool;
                                ui.horizontal(|ui| {
                                    ui.strong(tr!("Tekst"));
                                    ui.add(egui::TextEdit::multiline(&mut tt.text).desired_rows(1).desired_width(220.0))
                                        .on_hover_text(tr!("Nowy wiersz: Enter"));
                                    ui.label(tr!("wysokość"));
                                    ui.add(egui::DragValue::new(&mut tt.height).range(0.5..=1000.0).speed(0.1).suffix(" mm"))
                                        .on_hover_text(tr!("Wysokość wielkich liter"));
                                    ui.label(tr!("odstęp"));
                                    ui.add(egui::DragValue::new(&mut tt.spacing).range(-50.0..=200.0).speed(0.05).suffix(" mm"));
                                    egui::ComboBox::from_id_salt("text_font").selected_text(tt.font.label()).show_ui(ui, |ui| {
                                        ui.selectable_value(&mut tt.font, crate::text::FontChoice::Ubuntu, "Ubuntu");
                                        ui.selectable_value(&mut tt.font, crate::text::FontChoice::Hack, tr!("Hack (stała szerokość)"));
                                        if ui.selectable_label(matches!(tt.font, crate::text::FontChoice::File(_)), tr!("Z pliku…")).clicked() {
                                            if let Some(p) = rfd::FileDialog::new().add_filter("Czcionka", &["ttf", "otf", "TTF", "OTF"]).pick_file() {
                                                tt.font = crate::text::FontChoice::File(p);
                                            }
                                        }
                                    });
                                });
                                tt.refresh();
                                let hint = match &tt.error {
                                    Some(e) => RichText::new(e.clone()).small().color(Color32::LIGHT_RED),
                                    None => RichText::new(tr!("Kliknij na rysunku, aby wstawić napis (lewy dolny róg w punkcie kliknięcia, przyciąga do wierzchołków).")).small().weak(),
                                };
                                ui.label(hint);
                            }
                            Sub::Measure => {
                                let m = self.measure;
                                ui.horizontal(|ui| {
                                    ui.strong(tr!("Zmierz"));
                                    match m {
                                        (Some(a), Some(b)) => {
                                            let d = b - a;
                                            let ang = d.y.atan2(d.x).to_degrees();
                                            ui.label(RichText::new(format!("{:.3} mm", d.length())).strong().color(Color32::from_rgb(250, 200, 70)));
                                            ui.label(tr!("ΔX {:.3}   ΔY {:.3}   kąt {:.2}°", d.x, d.y, ang));
                                            ui.label(RichText::new(tr!("klik — nowy pomiar")).weak());
                                        }
                                        (Some(_), None) => {
                                            ui.label(tr!("kliknij drugi punkt"));
                                        }
                                        _ => {
                                            ui.label(tr!("kliknij pierwszy punkt (przyciąga do wierzchołków i środków okręgów)"));
                                        }
                                    }
                                });
                            }
                            Sub::Corners => {
                                ui.horizontal(|ui| {
                                    ui.strong(tr!("Narożniki"));
                                    ui.label(tr!("kliknij krzywą profilu wewnętrznego albo kieszeni — uszka w jej narożnikach włączą się lub wyłączą"));
                                });
                                ui.label(
                                    RichText::new(tr!("Frez dojeżdża do samego rogu (okrągłe wybranie), więc kwadratowy element wchodzi do końca."))
                                        .small()
                                        .weak(),
                                );
                            }
                            Sub::Rotate => {
                                ui.horizontal(|ui| {
                                    ui.strong(tr!("Obróć zaznaczone wokół ich środka"));
                                    ui.add(egui::DragValue::new(&mut e.angle).speed(0.5).suffix("°"));
                                    if ui.button(tr!("Obróć")).clicked() {
                                        apply(doc.rotate_selected(e.angle));
                                    }
                                    for a in [-90.0, 90.0, 180.0] {
                                        if ui.button(format!("{a:+.0}°")).clicked() {
                                            apply(doc.rotate_selected(a));
                                        }
                                    }
                                });
                            }
                            Sub::Scale => {
                                ui.horizontal(|ui| {
                                    ui.strong(tr!("Skaluj zaznaczone"));
                                    ui.add(egui::DragValue::new(&mut e.scale_pct).range(0.1..=10000.0).speed(0.5).suffix(" %"));
                                    if ui.button(tr!("Skaluj")).clicked() {
                                        apply(doc.scale_selected(e.scale_pct / 100.0));
                                    }
                                });
                            }
                            Sub::Align => {
                                ui.horizontal(|ui| {
                                    ui.strong(tr!("Wyrównaj zaznaczone"));
                                    for (m, l) in [
                                        (AlignMode::Left, tr!("Do lewej")),
                                        (AlignMode::CenterX, tr!("Środek X")),
                                        (AlignMode::Right, tr!("Do prawej")),
                                        (AlignMode::Top, tr!("Do góry")),
                                        (AlignMode::CenterY, tr!("Środek Y")),
                                        (AlignMode::Bottom, tr!("Do dołu")),
                                    ] {
                                        if ui.button(l).clicked() {
                                            apply(doc.align_selected(m));
                                        }
                                    }
                                });
                            }
                            Sub::Array => {
                                ui.horizontal(|ui| {
                                    ui.strong(tr!("Szyk"));
                                    ui.label(tr!("kolumny"));
                                    ui.add(egui::DragValue::new(&mut e.cols).range(1..=100));
                                    ui.label(tr!("wiersze"));
                                    ui.add(egui::DragValue::new(&mut e.rows).range(1..=100));
                                    ui.label(tr!("odstęp X"));
                                    ui.add(egui::DragValue::new(&mut e.gap_x).speed(0.1).suffix(" mm"));
                                    ui.label("Y");
                                    ui.add(egui::DragValue::new(&mut e.gap_y).speed(0.1).suffix(" mm"));
                                    if ui.button(tr!("Utwórz szyk")).clicked() && !doc.array_with_gaps(e.cols, e.rows, e.gap_x, e.gap_y) {
                                        nothing_selected = doc.selected_count() == 0;
                                    }
                                });
                                ui.label(RichText::new(tr!("Odstęp liczony między krawędziami kopii; kopie trafiają też do operacji oryginału.")).small().weak());
                            }
                            Sub::ZeroPick => {
                                ui.horizontal(|ui| {
                                    ui.strong(tr!("Zero programu:"));
                                    ui.label(tr!("kliknij punkt (przyciąga do środków okręgów, wierzchołków i narożników zaokrągleń)"));
                                    if ui.button(tr!("Anuluj")).clicked() {
                                        close = true;
                                    }
                                });
                            }
                            s if s.group() == Group::Model3D && doc.stock.model.is_none() => {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(tr!("Obróbka 3D potrzebuje modelu — wczytaj plik STL (Plik › Otwórz albo Dodaj)")).strong().color(Color32::WHITE));
                                    if ui.button(tr!("Anuluj")).clicked() {
                                        close = true;
                                    }
                                });
                            }
                            s if s.group() == Group::Model3D && self.pick_target.filter(|&t| t < doc.ops.len()).is_none() => {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(tr!("3D › {}", s.label())).strong().color(Color32::WHITE));
                                    if ui
                                        .button(tr!("Dodaj operację"))
                                        .on_hover_text(tr!("Bez krzywych operacja obejmuje cały półfabrykat; zaznaczone krzywe zamknięte stają się granicami"))
                                        .clicked()
                                    {
                                        create3d = true;
                                    }
                                    let hint = if mode3d {
                                        tr!("granice: krzywe w zakładce Projekt 2D")
                                    } else {
                                        tr!("albo kliknij krzywe — granice obróbki")
                                    };
                                    ui.label(RichText::new(hint).weak());
                                    if ui.button(tr!("Anuluj")).clicked() {
                                        close = true;
                                    }
                                });
                            }
                            s if mode3d && s.group() == Group::Model3D => {
                                let target = self.pick_target.filter(|&t| t < doc.ops.len());
                                ui.horizontal(|ui| {
                                    let is3d = target.is_some_and(|t| cam_ops::needs_model(&doc.ops[t].kind));
                                    if let Some(t) = target {
                                        ui.label(RichText::new(doc.ops[t].name.clone()).strong().color(Color32::WHITE));
                                    }
                                    let hint = if is3d { tr!("granice: krzywe w zakładce Projekt 2D") } else { tr!("krzywe: w zakładce Projekt 2D") };
                                    ui.label(RichText::new(hint).weak());
                                    if ui.button(tr!("Zakończ (Enter)")).clicked() {
                                        close = true;
                                    }
                                });
                            }
                            s if s.op_template(1.0).is_some() => {
                                let target = self.pick_target.filter(|&t| t < doc.ops.len());
                                ui.horizontal(|ui| {
                                    let title = match target {
                                        Some(t) => tr!("Dodawanie do: {}", doc.ops[t].name),
                                        None => tr!("{} › {} — kliknij krzywą, aby utworzyć operację", s.group().label(), s.label()),
                                    };
                                    ui.label(RichText::new(title).strong().color(Color32::WHITE));
                                    ui.label(RichText::new(tr!("klik = dodaj/usuń · ramka = wiele")).weak());
                                    if ui.button(tr!("Zakończ (Enter)")).clicked() {
                                        close = true;
                                    }
                                });
                            }
                            _ => {}
                        }
                    });
            });
        if nothing_selected {
            self.view2d.flash(tr!("Najpierw zaznacz krzywe"), now);
        }
        if create3d {
            self.create_3d_op(ctx);
        }
        if close {
            self.stop_mode();
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, KeyboardShortcut, Modifiers};
        let cmd = |k| KeyboardShortcut::new(Modifiers::COMMAND, k);
        let cmd_shift = |k| KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, k);
        let pressed = |s: KeyboardShortcut| ctx.input_mut(|i| i.consume_shortcut(&s));
        if pressed(cmd(Key::N)) {
            self.request(ctx, AfterSave::New);
        }
        if pressed(cmd(Key::O)) {
            self.request(ctx, AfterSave::Open(None));
        }
        if pressed(cmd(Key::I)) {
            self.add_dialog();
        }
        // z Shiftem najpierw: Ctrl+S pasuje też do Ctrl+Shift+S
        if pressed(cmd_shift(Key::S)) {
            self.save_project(true);
        }
        if pressed(cmd(Key::S)) {
            self.save_project(false);
        }
        if pressed(cmd(Key::E)) {
            self.export_gcode();
        }
        // w polu tekstowym skróty edycji należą do pola (cofanie tekstu, kopiowanie)
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let now = Self::now(ctx);
        if pressed(cmd_shift(Key::Z)) || pressed(cmd(Key::Y)) {
            self.redo(now);
        }
        if pressed(cmd(Key::Z)) {
            self.undo(now);
        }
        if self.mode == ViewMode::Project {
            if pressed(cmd(Key::A)) {
                self.select_all();
            }
            if pressed(cmd(Key::C)) {
                self.copy(now);
            }
            if pressed(cmd(Key::X)) {
                self.cut(now);
            }
            if pressed(cmd(Key::V)) {
                self.paste(now);
            }
        }
        let (esc, enter, tab, f, del) = ctx.input(|i| {
            (
                i.key_pressed(Key::Escape),
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::Tab),
                i.key_pressed(Key::F),
                i.key_pressed(Key::Delete),
            )
        });
        if self.mode == ViewMode::Control {
            // zakładka sterowania: klawisze należą do konsoli i ruchu ręcznego
        } else if self.mode == ViewMode::Visual {
            if esc || tab {
                self.mode = self.work_mode;
                self.sim.playing = false;
            }
            if ctx.input(|i| i.key_pressed(Key::Space)) {
                self.sim.playing = !self.sim.playing;
            }
        } else {
            if esc || enter {
                if self.toolbar.current() != Sub::Select || self.pick_target.is_some() {
                    self.stop_mode();
                } else if esc {
                    self.doc.clear_selection();
                }
            }
            if tab {
                self.mode = ViewMode::Visual;
            }
        }
        if f {
            self.view2d.fit_requested = true;
            self.view3d.fit_requested = true;
            self.view_model.fit_requested = true;
        }
        if del && self.mode == ViewMode::Project {
            self.delete(now);
        }
    }

    // ---------- edycja: historia i schowek ----------

    fn undo(&mut self, now: f64) {
        match self.history.undo(&mut self.doc) {
            Some(label) => {
                self.stop_mode();
                self.view2d.flash(tr!("Cofnięto: {}", label), now);
            }
            None => self.view2d.flash(tr!("Nie ma czego cofnąć"), now),
        }
    }

    fn redo(&mut self, now: f64) {
        match self.history.redo(&mut self.doc) {
            Some(label) => {
                self.stop_mode();
                self.view2d.flash(tr!("Ponowiono: {}", label), now);
            }
            None => self.view2d.flash(tr!("Nie ma czego ponowić"), now),
        }
    }

    fn select_all(&mut self) {
        for i in 0..self.doc.contours.len() {
            if self.doc.is_visible(i) {
                self.doc.set_selected(i, true);
            }
        }
    }

    fn copy(&mut self, now: f64) -> bool {
        let items = self.doc.copy_selected();
        if items.is_empty() {
            self.view2d.flash(tr!("Najpierw zaznacz krzywe"), now);
            return false;
        }
        self.view2d.flash(tr!("Skopiowano krzywe: {}", items.len()), now);
        self.clipboard = items;
        true
    }

    fn cut(&mut self, now: f64) {
        if self.copy(now) {
            let n = self.doc.delete_selected();
            self.doc.label(crate::history::Mark::new(crate::icons::Icon::Cut), tr!("Wycięto krzywe ({})", n));
            self.stop_mode();
            self.view2d.flash(tr!("Wycięto krzywe: {}", n), now);
        }
    }

    /// Wkleja schowek: środkiem w miejsce kursora, gdy jest nad rysunkiem, inaczej w to samo miejsce.
    fn paste(&mut self, now: f64) {
        if self.clipboard.is_empty() {
            self.view2d.flash(tr!("Schowek jest pusty"), now);
            return;
        }
        let d = match (self.view2d.cursor_world, self.clipboard.iter().map(|c| c.contour.bbox()).reduce(|a, b| a.union(&b))) {
            (Some(p), Some(bb)) => p - bb.center(),
            _ => Vec2::new(0.0, 0.0),
        };
        self.stop_mode();
        self.doc.add_contours(&self.clipboard, d);
        self.view2d.flash(tr!("Wklejono krzywe: {}", self.clipboard.len()), now);
    }

    /// Delete: zaznaczone krzywe, a gdy żadnej nie ma — zaznaczona operacja.
    fn delete(&mut self, now: f64) {
        if self.doc.selected_count() > 0 {
            let n = self.doc.delete_selected();
            self.stop_mode();
            self.view2d.flash(tr!("Usunięto krzywe: {}", n), now);
        } else if let Some(i) = self.doc.selected_op {
            self.doc.remove_op(i);
            self.stop_mode();
        }
    }

    /// Historia zmian: rząd ikon od najstarszej do najnowszej; opis po najechaniu, klik = powrót.
    fn history_panel(&mut self, ui: &mut egui::Ui) {
        let now = Self::now(ui.ctx());
        let serial = self.history.serial;
        let mut jump = None;
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.label(RichText::new(tr!("HISTORIA")).small().strong().color(Color32::from_gray(150)));
            if ui.add_enabled(self.history.can_undo(), egui::Button::new(tr!("Cofnij"))).on_hover_text("Ctrl+Z").clicked() {
                self.undo(now);
            }
            if ui.add_enabled(self.history.can_redo(), egui::Button::new(tr!("Ponów"))).on_hover_text("Ctrl+Y").clicked() {
                self.redo(now);
            }
            ui.separator();
            egui::ScrollArea::horizontal()
                .auto_shrink([false, false])
                .max_height(32.0)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    let pos = self.history.pos();
                    for (gi, g) in self.history.groups().into_iter().enumerate() {
                        let current = (g.first..=g.last).contains(&pos);
                        let undone = g.first > pos;
                        let count = g.last - g.first + 1;
                        let (rect, resp) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::click());
                        let painter = ui.painter();
                        let accent = Color32::from_rgb(61, 127, 224);
                        let (bg, stroke) = if current {
                            (Color32::from_rgb(31, 51, 80), egui::Stroke::new(1.5, accent))
                        } else if resp.hovered() {
                            (Color32::from_rgb(52, 57, 64), egui::Stroke::new(1.0, Color32::from_gray(120)))
                        } else {
                            (Color32::from_rgb(35, 38, 43), egui::Stroke::new(1.0, Color32::from_rgb(52, 57, 64)))
                        };
                        painter.rect(rect, 6.0, bg, stroke, egui::StrokeKind::Inside);
                        if let Some(op) = g.mark.op {
                            let bar = egui::Rect::from_min_max(
                                egui::pos2(rect.left() + 5.0, rect.bottom() - 4.0),
                                egui::pos2(rect.right() - if count > 1 { 15.0 } else { 5.0 }, rect.bottom() - 2.0),
                            );
                            painter.rect_filled(bar, 1.0, op_color(op));
                        }
                        let mut p = painter.clone();
                        if undone {
                            p.set_opacity(0.35);
                        }
                        crate::icons::draw(&p, rect.shrink(6.0), g.mark.icon);
                        draw_badge(&p, rect, g.mark.badge);
                        if count > 1 {
                            let c = egui::pos2(rect.right() - 7.0, rect.bottom() - 7.0);
                            p.circle(c, 6.5, Color32::from_rgb(17, 19, 22), egui::Stroke::new(1.0, Color32::from_gray(120)));
                            p.text(c, egui::Align2::CENTER_CENTER, count.to_string(), egui::FontId::proportional(9.5), Color32::WHITE);
                        }
                        // numer ikony, a kroki w niej jako 4.1, 4.2, …
                        let mut tip = String::new();
                        for (k, label) in g.labels.iter().enumerate() {
                            let n = g.first + k;
                            if count == 1 {
                                tip.push_str(&format!("{}. {label}", gi + 1));
                            } else {
                                tip.push_str(&format!("{}.{}  {label}", gi + 1, k + 1));
                            }
                            if n > pos {
                                tip.push_str(tr!("  (cofnięte)"));
                            }
                            tip.push('\n');
                        }
                        let open = g.mark.op.is_some() && g.mark.badge != crate::history::Badge::Remove;
                        let param = self.history.param_edit(g.last).is_some();
                        tip.push_str(match (pos == g.last, undone || current, open || param) {
                            (_, _, true) if param => tr!("kliknij, aby zmienić parametry"),
                            (true, _, true) => tr!("(stan obecny) — kliknij, aby edytować operację"),
                            (true, _, false) => tr!("(stan obecny)"),
                            (false, true, _) => tr!("kliknij, aby przywrócić"),
                            (false, false, _) => tr!("kliknij, aby wrócić do tego stanu"),
                        });
                        let resp = resp.on_hover_text(tip);
                        if current && self.history_seen != serial {
                            resp.scroll_to_me(Some(egui::Align::Center));
                            self.history_seen = serial;
                        }
                        if resp.clicked() {
                            jump = Some((g.last, g.mark.op.filter(|_| g.mark.badge != crate::history::Badge::Remove)));
                        }
                    }
                });
            });
        });
        // klik: powrót do końca grupy (jeśli trzeba) i otwarcie ustawień jej operacji
        if let Some((step, op)) = jump {
            if step != self.history.pos() && self.history.jump(&mut self.doc, step) {
                self.stop_mode();
            }
            if let Some(op) = op.filter(|&o| o < self.doc.ops.len()) {
                self.stop_mode();
                self.doc.selected_op = Some(op);
                self.doc.revision += 1;
            }
            // szyk, skala, obrót: otwórz parametry do zmiany
            if let Some(p) = self.history.param_edit(step).cloned() {
                self.stop_mode();
                match p {
                    crate::doc::ParamEdit::Array { cols, rows, gap_x, gap_y, .. } => {
                        (self.edit.cols, self.edit.rows, self.edit.gap_x, self.edit.gap_y) = (cols, rows, gap_x, gap_y);
                    }
                    crate::doc::ParamEdit::Scale { pct, .. } => self.edit.scale_pct = pct,
                    crate::doc::ParamEdit::Rotate { deg, .. } => self.edit.angle = deg,
                }
                self.param_edit = Some(step - 1);
            }
        }
    }

    fn menu(&mut self, ui: &mut egui::Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(tr!("Plik"), |ui| {
                if ui.button(tr!("Nowy projekt  (Ctrl+N)")).clicked() {
                    self.request(ui.ctx(), AfterSave::New);
                }
                if ui.button(tr!("Otwórz DXF / projekt…  (Ctrl+O)")).clicked() {
                    self.request(ui.ctx(), AfterSave::Open(None));
                }
                if ui
                    .button(tr!("Dodaj DXF / projekt…  (Ctrl+I)"))
                    .on_hover_text(tr!("Dołóż kolejne pliki do bieżącego projektu (można wybrać kilka naraz)"))
                    .clicked()
                {
                    self.add_dialog();
                }
                // ostatnio otwierane: nazwa pliku, pełna ścieżka w podpowiedzi; brakujące wyszarzone
                if !self.recent.is_empty() {
                    ui.separator();
                    ui.label(RichText::new(tr!("Ostatnio otwierane")).small().color(ui_kit::LABEL));
                    let mut open: Option<PathBuf> = None;
                    for p in &self.recent {
                        let name = p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned());
                        let dir = p.parent().map(|d| d.display().to_string()).unwrap_or_default();
                        let exists = p.exists();
                        let r = ui
                            .add_enabled(exists, egui::Button::new(name).right_text(RichText::new(short_dir(&dir)).small().color(ui_kit::LABEL)))
                            .on_hover_text(p.display().to_string())
                            .on_disabled_hover_text(tr!("Nie ma już tego pliku: {}", p.display()));
                        if r.clicked() {
                            open = Some(p.clone());
                        }
                    }
                    if ui.button(RichText::new(tr!("Wyczyść listę")).small()).clicked() {
                        self.recent.clear();
                        storage::save_recent(&self.recent);
                    }
                    if let Some(p) = open {
                        ui.close();
                        self.request(ui.ctx(), AfterSave::Open(Some(p)));
                    }
                }
                ui.separator();
                if ui.button(tr!("Zapisz projekt  (Ctrl+S)")).clicked() {
                    self.save_project(false);
                }
                if ui.button(tr!("Zapisz projekt jako…  (Ctrl+Shift+S)")).clicked() {
                    self.save_project(true);
                }
                ui.separator();
                if ui.button(tr!("Eksportuj G-code…  (Ctrl+E)")).clicked() {
                    self.export_gcode();
                }
                ui.separator();
                if ui.button(tr!("Ustawienia programu…")).clicked() {
                    self.settings_open = true;
                }
                ui.separator();
                if ui.button(tr!("Zakończ")).clicked() {
                    ui.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button(tr!("Edycja"), |ui| {
                let now = Self::now(ui.ctx());
                let sel = self.doc.selected_count() > 0;
                let project = self.mode == ViewMode::Project;
                if ui.add_enabled(self.history.can_undo(), egui::Button::new(tr!("Cofnij  (Ctrl+Z)"))).clicked() {
                    self.undo(now);
                }
                if ui.add_enabled(self.history.can_redo(), egui::Button::new(tr!("Ponów  (Ctrl+Y)"))).clicked() {
                    self.redo(now);
                }
                ui.separator();
                if ui.add_enabled(project && sel, egui::Button::new(tr!("Wytnij  (Ctrl+X)"))).clicked() {
                    self.cut(now);
                }
                if ui.add_enabled(project && sel, egui::Button::new(tr!("Kopiuj  (Ctrl+C)"))).clicked() {
                    self.copy(now);
                }
                if ui.add_enabled(project && !self.clipboard.is_empty(), egui::Button::new(tr!("Wklej  (Ctrl+V)"))).clicked() {
                    self.paste(now);
                }
                if ui.add_enabled(project && sel, egui::Button::new(tr!("Usuń krzywe  (Delete)"))).clicked() {
                    self.delete(now);
                }
                ui.separator();
                if ui.add_enabled(project, egui::Button::new(tr!("Zaznacz wszystko  (Ctrl+A)"))).clicked() {
                    self.select_all();
                }
                if ui.add_enabled(project && sel, egui::Button::new(tr!("Odznacz  (Esc)"))).clicked() {
                    self.doc.clear_selection();
                }
            });
            ui.menu_button(tr!("Widok"), |ui| {
                ui.radio_value(&mut self.mode, ViewMode::Project, tr!("Projekt 2D  (Tab)"));
                ui.add_enabled_ui(self.doc.stock.model.is_some(), |ui| ui.radio_value(&mut self.mode, ViewMode::Model, tr!("Model 3D")));
                ui.radio_value(&mut self.mode, ViewMode::Visual, tr!("Symulacja  (Tab)"));
                ui.separator();
                let mut gpu = self.sim.gpu_enabled;
                if ui
                    .checkbox(&mut gpu, tr!("Symulacja materiału na karcie graficznej (GPU)"))
                    .on_hover_text(tr!("Płynny ubytek materiału przy dużych programach. Na słabej karcie (np. zintegrowanej) wyłącz — wtedy symulację liczy procesor."))
                    .changed()
                {
                    self.sim.set_gpu_enabled(gpu);
                    storage::save_gpu_sim(gpu);
                }
                ui.separator();
                if ui.button(tr!("Dopasuj  (F)")).clicked() {
                    self.view2d.fit_requested = true;
                    self.view3d.fit_requested = true;
                }
                ui.separator();
                ui.checkbox(&mut self.show_history, tr!("Historia zmian"));
                ui.separator();
                ui.menu_button("Język / Language", |ui| {
                    for l in cam_i18n::Lang::ALL {
                        if ui.radio(cam_i18n::lang() == l, l.name()).clicked() {
                            cam_i18n::set_lang(l);
                            storage::save_language(l);
                            self.doc.ops_dirty = true; // ostrzeżenia operacji w nowym języku
                            ui.close();
                        }
                    }
                });
            });
            ui.menu_button(tr!("Narzędzia"), |ui| {
                if ui.button(tr!("Biblioteka narzędzi…")).clicked() {
                    self.tools_window.open = true;
                }
                if ui.button(tr!("Automatyzacja…")).clicked() {
                    self.open_automation();
                }
            });
            ui.menu_button(tr!("Maszyny"), |ui| {
                if ui.button(tr!("Maszyny…")).clicked() {
                    self.machines_window.open = true;
                }
                if ui.button(tr!("Makra…")).on_hover_text(tr!("Makra aktywnej maszyny — przyciski w zakładce Sterowanie")).clicked() {
                    self.macros_window.open = true;
                }
                ui.separator();
                let ids: Vec<(u32, String)> = self.machines.machines.iter().map(|m| (m.id, m.name.clone())).collect();
                let locked = self.control.locks_machine();
                for (id, name) in ids {
                    if ui
                        .add_enabled(!locked, egui::RadioButton::new(self.machines.active == id, name))
                        .on_disabled_hover_text(tr!("Maszyna jest połączona — rozłącz ją w zakładce Sterowanie, aby zmienić maszynę."))
                        .clicked()
                    {
                        self.machines.active = id;
                        self.save_machines();
                        self.doc.ops_dirty = true;
                    }
                }
            });
            ui.menu_button(tr!("Pomoc"), |ui| {
                if ui.button(tr!("Skróty klawiszowe")).clicked() {
                    self.shortcuts_open = true;
                }
                if ui.button(tr!("O programie")).clicked() {
                    self.about_open = true;
                }
            });
            ui.separator();
            ui.selectable_value(&mut self.mode, ViewMode::Project, RichText::new(tr!("  Projekt 2D  ")).strong());
            if self.doc.stock.model.is_some() {
                ui.selectable_value(&mut self.mode, ViewMode::Model, RichText::new(tr!("  Model 3D  ")).strong())
                    .on_hover_text(tr!("Model, półfabrykat i ścieżki w widoku przestrzennym"));
            }
            ui.selectable_value(&mut self.mode, ViewMode::Visual, RichText::new(tr!("  Symulacja  ")).strong());
            if self.control.enabled {
                // kropka stanu maszyny rysowana obok napisu (czcionka nie ma znaku ●)
                let dot = self.control.dot_color();
                let selected = self.mode == ViewMode::Control;
                let mut job = egui::text::LayoutJob::default();
                let color = if selected { ui.visuals().selection.stroke.color } else { ui.visuals().widgets.inactive.text_color() };
                // odstęp przed napisem na kropkę stanu
                job.append(tr!("Sterowanie"), 16.0, egui::TextFormat::simple(egui::TextStyle::Button.resolve(ui.style()), color));
                let r = ui.add(egui::Button::selectable(selected, job));
                let x = r.rect.left() + ui.spacing().button_padding.x + 6.0;
                ui.painter().circle_filled(egui::pos2(x, r.rect.center().y), 4.5, dot);
                if r.clicked() {
                    self.mode = ViewMode::Control;
                }
                let name = self.machine().name;
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    self.control.menu_chip(ui, &name);
                });
            }
        });
    }

    /// Aktywna maszyna: wyraźna ramka na górze prawego panelu, z wyborem maszyny.
    fn machine_card(&mut self, ui: &mut egui::Ui) {
        let Some(m) = self.machines.active().cloned() else {
            ui_kit::card(ui, |ui| {
                ui_kit::title(ui, tr!("Maszyna"));
                if ui.button(tr!("Dodaj maszynę…")).clicked() {
                    self.machines_window.open = true;
                }
            });
            return;
        };
        let accent = Color32::from_rgb(61, 127, 224);
        let mut pick = None;
        let mut open = false;
        ui_kit::accent_card(ui, accent, |ui| {
            ui.horizontal(|ui| {
                ui_kit::title(ui, tr!("Maszyna"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    open = ui.small_button(tr!("Ustawienia…")).on_hover_text(tr!("Pole robocze, posuwy, sterownik, zmiana narzędzia")).clicked();
                });
            });
            let others: Vec<(u32, String)> = self.machines.machines.iter().map(|m| (m.id, m.name.clone())).collect();
            let locked = self.control.locks_machine();
            ui.horizontal(|ui| {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(60.0, 44.0), egui::Sense::click());
                crate::icons::draw_machine(ui.painter(), r, m.kind);
                if resp.on_hover_text(m.kind.label()).clicked() {
                    open = true;
                }
                ui.vertical(|ui| {
                    if others.len() > 1 && !locked {
                        egui::ComboBox::from_id_salt("active_machine")
                            .width(ui.available_width() - 8.0)
                            .selected_text(RichText::new(&m.name).size(16.0).strong().color(Color32::WHITE))
                            .show_ui(ui, |ui| {
                                for (id, name) in &others {
                                    if ui.selectable_label(*id == m.id, name).clicked() {
                                        pick = Some(*id);
                                    }
                                }
                            });
                    } else if locked {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&m.name).size(16.0).strong().color(Color32::WHITE));
                            crate::control::dot_label(ui, crate::control::GREEN, true, RichText::new(tr!("połączona")).small().color(crate::control::GREEN));
                        })
                        .response
                        .on_hover_text(tr!("Maszyna jest połączona — rozłącz ją w zakładce Sterowanie, aby zmienić maszynę."));
                    } else {
                        ui.label(RichText::new(&m.name).size(16.0).strong().color(Color32::WHITE));
                    }
                    ui.label(RichText::new(format!("{} mm", m.summary())).color(ui_kit::LABEL));
                });
            });
        });
        if open {
            self.machines_window.open = true;
        }
        if let Some(id) = pick.filter(|&id| id != m.id) {
            self.machines.active = id;
            self.save_machines();
            self.doc.ops_dirty = true;
        }
    }

    fn side_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        self.machine_card(ui);
        ui.add_space(6.0);
        self.stock_card(ui);
        if self.doc.stock.model.is_some() {
            ui.add_space(6.0);
            self.model_card(ui);
        }
        ui.add_space(6.0);
        self.two_sided_card(ui);
        ui.add_space(6.0);
        self.elements_card(ui);
        ui.add_space(6.0);
        self.layers_and_curves(ui);
    }

    /// Elementy projektu (wczytane i dodane pliki): zwarta lista; klik rozwija krótką informację.
    fn elements_card(&mut self, ui: &mut egui::Ui) {
        let doc = &mut self.doc;
        let counts = doc.source_counts();
        let shown: Vec<usize> = (0..doc.sources.len()).filter(|&i| counts[i] > 0).collect();
        let mut add = false;
        let mut toggle = None;
        let mut select_src = None;
        let mut delete_src = None;
        ui_kit::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui_kit::title(ui, tr!("Elementy"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    add = ui
                        .small_button(tr!("+ Dodaj…"))
                        .on_hover_text(tr!("Dodaj DXF lub projekt (Ctrl+I); pliki można też upuścić na okno"))
                        .clicked();
                });
            });
            if shown.is_empty() && doc.stock.model.is_none() {
                ui.label(RichText::new(tr!("Otwórz albo dodaj plik DXF lub projekt.")).small().color(ui_kit::LABEL));
            }
            for &i in &shown {
                let open = self.open_source == Some(i);
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::click());
                let painter = ui.painter_at(rect);
                let bg = if open {
                    Color32::from_rgb(31, 51, 80)
                } else if resp.hovered() {
                    Color32::from_rgb(45, 49, 56)
                } else {
                    Color32::TRANSPARENT
                };
                painter.rect_filled(rect, 4.0, bg);
                // trójkąt: rozwinięty / zwinięty
                let c = egui::pos2(rect.left() + 9.0, rect.center().y);
                let tri = if open {
                    vec![c + egui::vec2(-4.0, -2.5), c + egui::vec2(4.0, -2.5), c + egui::vec2(0.0, 3.0)]
                } else {
                    vec![c + egui::vec2(-2.5, -4.0), c + egui::vec2(3.0, 0.0), c + egui::vec2(-2.5, 4.0)]
                };
                painter.add(egui::Shape::convex_polygon(tri, Color32::from_gray(170), egui::Stroke::NONE));
                painter.text(
                    egui::pos2(rect.right() - 6.0, rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    tr!("{} krz.", counts[i]),
                    egui::FontId::proportional(11.0),
                    ui_kit::LABEL,
                );
                painter.with_clip_rect(rect.shrink2(egui::vec2(0.0, 0.0)).with_max_x(rect.right() - 50.0)).text(
                    egui::pos2(rect.left() + 20.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    &doc.sources[i],
                    egui::FontId::proportional(13.5),
                    Color32::WHITE,
                );
                if resp.on_hover_text(&doc.sources[i]).clicked() {
                    toggle = Some(i);
                }
                if open {
                    // krótka informacja o elemencie
                    let mine: Vec<usize> = (0..doc.contours.len()).filter(|&k| doc.contours[k].source == i).collect();
                    let bb = mine.iter().map(|&k| doc.contours[k].bbox).reduce(|a, b| a.union(&b));
                    let mut layers: Vec<&str> = Vec::new();
                    for &k in &mine {
                        if let Some(l) = doc.layers.get(doc.contours[k].layer) {
                            if !layers.contains(&l.name.as_str()) {
                                layers.push(&l.name);
                            }
                        }
                    }
                    let ops: Vec<&str> =
                        doc.ops.iter().filter(|o| o.contours.iter().any(|k| mine.contains(k))).map(|o| o.name.as_str()).collect();
                    egui::Frame::new().inner_margin(egui::Margin { left: 20, right: 4, top: 2, bottom: 4 }).show(ui, |ui| {
                        let line = |ui: &mut egui::Ui, label: &str, text: String| {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.label(RichText::new(label).small().color(ui_kit::LABEL));
                                ui.label(RichText::new(text).small());
                            });
                        };
                        if let Some(b) = bb {
                            let sz = b.size();
                            line(ui, tr!("Wymiary"), format!("{:.1} × {:.1} mm", sz.x, sz.y));
                        }
                        if !layers.is_empty() {
                            line(ui, tr!("Warstwy"), layers.join(", "));
                        }
                        line(ui, tr!("Operacje"), if ops.is_empty() { tr!("brak").into() } else { ops.join(", ") });
                        ui.horizontal(|ui| {
                            if ui.small_button(tr!("Zaznacz")).on_hover_text(tr!("Zaznacz krzywe elementu, np. żeby go przesunąć")).clicked() {
                                select_src = Some(i);
                            }
                            if shown.len() > 1 && ui.small_button(tr!("Usuń")).on_hover_text(tr!("Usuń krzywe tego elementu z projektu")).clicked() {
                                delete_src = Some(i);
                            }
                        });
                    });
                }
            }
            let units = doc.path.is_some() && !doc.unit_name.is_empty();
            if units || !doc.warnings.is_empty() {
                ui.add_space(2.0);
                if units {
                    ui.label(RichText::new(tr!("Jednostki DXF: {}", doc.unit_name)).small().color(ui_kit::LABEL));
                }
                for w in &doc.warnings {
                    ui.label(RichText::new(tr!("Uwaga: {}", w)).small().color(Color32::from_rgb(230, 180, 80)));
                }
            }
        });
        if let Some(i) = toggle {
            self.open_source = if self.open_source == Some(i) { None } else { Some(i) };
        }
        if let Some(i) = select_src {
            self.doc.select_source(i);
        }
        if let Some(i) = delete_src {
            self.doc.select_source(i);
            self.doc.delete_selected();
            let name = self.doc.sources[i].clone();
            self.doc.label(crate::history::Mark::new(crate::icons::Icon::Delete), tr!("Usunięto element: {}", name));
            self.open_source = None;
            self.stop_mode();
        }
        if add {
            self.add_dialog();
        }
    }

    /// Model 3D: wymiary, jednostki, skala, obrót, naddatek nad modelem.
    fn model_card(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        let mut remove = false;
        let mut fit_stock = false;
        let mut outline: Option<Option<f64>> = None;
        let thickness = self.doc.stock.thickness;
        let mut relief_apply: Option<cam_io::ReliefParams> = None;
        let mut shape_apply: Option<cam_io::ShapeParams> = None;
        // podgląd mapy wysokości po filtrach (przeliczany po każdej zmianie ustawień, też w trakcie przeciągania)
        if let Some(r) = self.doc.stock.model.as_ref().and_then(|m| m.relief.as_ref()) {
            let p = self.relief_edit.unwrap_or(r.params);
            let key = std::sync::Arc::as_ptr(&r.image) as usize;
            if self.relief_thumb.as_ref().is_none_or(|t| t.0 != key || t.1 != p) {
                let (w, h, px) = cam_io::relief_preview(&r.image, &p, 240);
                let ci = egui::ColorImage::from_gray([w, h], &px);
                self.relief_thumb = Some((key, p, ui.ctx().load_texture("relief_thumb", ci, egui::TextureOptions::LINEAR)));
            }
        }
        let thumb = self.relief_thumb.as_ref().map(|t| t.2.clone());
        let Some(m) = self.doc.stock.model.as_mut() else { return };
        ui_kit::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui_kit::title(
                    ui,
                    if m.relief.is_some() {
                        tr!("Płaskorzeźba")
                    } else if m.shape.is_some() {
                        tr!("Kształt z krzywych")
                    } else {
                        tr!("Model 3D")
                    },
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    remove = ui.small_button(tr!("Usuń")).on_hover_text(tr!("Usuń model z projektu")).clicked();
                });
            });
            ui.add(egui::Label::new(RichText::new(&m.name).color(Color32::WHITE)).truncate());
            let s = m.size();
            ui.label(RichText::new(tr!("{:.1} × {:.1} × {:.1} mm  ·  {} trójkątów", s[0], s[1], s[2], m.mesh.tris.len())).small().color(ui_kit::LABEL));
            if let (Some(r), Some(t)) = (&m.relief, &thumb) {
                let size = t.size_vec2();
                let k = (ui.available_width().min(240.0) / size.x).min(150.0 / size.y);
                ui.add(egui::Image::new(t).fit_to_exact_size(size * k))
                    .on_hover_text(tr!("Podgląd wysokości po filtrach: jaśniej = wyżej"));
                // ustawienia: zmiana przeciąganiem liczona po puszczeniu myszy (podgląd od razu)
                let mut p = self.relief_edit.unwrap_or(r.params);
                // Cell: zmieniane w funkcji wiersza i poza nią
                let commit = std::cell::Cell::new(false);
                let editing = std::cell::Cell::new(false);
                // wiersz liczby; `k` — mnożnik wyświetlania (100 dla procentów)
                let row = |ui: &mut egui::Ui, label: &str, hint: &str, v: &mut f64, range: std::ops::RangeInclusive<f64>, speed: f64, suffix: &str, k: f64| {
                    ui_kit::label(ui, label);
                    let mut shown = *v * k;
                    let r = (*range.start() * k)..=(*range.end() * k);
                    let resp = ui.add(egui::DragValue::new(&mut shown).range(r).speed(speed).suffix(suffix).max_decimals(3)).on_hover_text(hint);
                    if resp.changed() {
                        *v = shown / k;
                    }
                    if resp.dragged() || resp.has_focus() {
                        editing.set(true);
                    }
                    if (resp.changed() && !resp.dragged()) || resp.drag_stopped() || resp.lost_focus() {
                        commit.set(true);
                    }
                    ui.end_row();
                };
                egui::Grid::new("relief_size").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                    row(ui, tr!("Szerokość (X)"), tr!("Wysokość (Y) wynika z proporcji zdjęcia"), &mut p.width, 1.0..=5000.0, 0.5, " mm", 1.0);
                    ui_kit::label(ui, tr!("Wysokość (Y)"));
                    ui.label(format!("{:.1} mm", p.height(&r.image)));
                    ui.end_row();
                    row(ui, tr!("Głębokość"), tr!("Różnica wysokości między najciemniejszym a najjaśniejszym miejscem"), &mut p.depth, 0.0..=200.0, 0.05, " mm", 1.0);
                    row(ui, tr!("Podstawa"), tr!("Materiał pod najniższym miejscem płaskorzeźby"), &mut p.base, 0.0..=500.0, 0.1, " mm", 1.0);
                    row(ui, tr!("Dokładność siatki"), tr!("Odstęp punktów siatki: mniejszy = więcej szczegółów, ale wolniej (najwyżej 1000 punktów na dłuższym boku)"), &mut p.cell, 0.02..=5.0, 0.01, " mm", 1.0);
                });
                let cell = p.effective_cell(&r.image);
                if cell > p.cell + 1e-9 {
                    ui.label(RichText::new(tr!("Siatka co {:.3} mm (najwyżej 1000 punktów na boku)", cell)).small().color(ui_kit::LABEL));
                }
                egui::CollapsingHeader::new(tr!("Obraz")).id_salt("relief_image").show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui.small_button(tr!("Auto poziomy")).on_hover_text(tr!("Najciemniejsze miejsca na dno, najjaśniejsze na górę — pełna głębokość bez pojedynczych skrajnych pikseli")).clicked() {
                            let (lo, hi) = cam_io::auto_levels(&r.image, &p);
                            (p.black, p.white) = (lo, hi);
                            commit.set(true);
                        }
                        if ui.small_button(tr!("Bez filtrów")).on_hover_text(tr!("Przywraca obraz bez zmian (rozmiar i głębokość zostają)")).clicked() {
                            let d = cam_io::ReliefParams::default();
                            p = cam_io::ReliefParams { width: p.width, depth: p.depth, base: p.base, cell: p.cell, smooth: 0.0, ..d };
                            commit.set(true);
                        }
                    });
                    egui::Grid::new("relief_image").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                        row(ui, tr!("Czarny punkt"), tr!("Jasność, od której jest najniżej — ciemniejsze miejsca też na dnie"), &mut p.black, 0.0..=1.0, 0.3, " %", 100.0);
                        row(ui, tr!("Biały punkt"), tr!("Jasność, od której jest najwyżej — jaśniejsze miejsca też na górze"), &mut p.white, 0.0..=1.0, 0.3, " %", 100.0);
                        row(ui, tr!("Gamma"), tr!("Poniżej 1 podnosi ciemne miejsca, powyżej 1 je obniża"), &mut p.gamma, 0.2..=5.0, 0.01, "", 1.0);
                        row(ui, tr!("Odszumianie"), tr!("Mediana: usuwa pojedyncze plamki i ziarno, zostawia ostre krawędzie"), &mut p.denoise, 0.0..=3.0, 0.02, " mm", 1.0);
                        row(ui, tr!("Wygładzanie"), tr!("Rozmycie zdjęcia — usuwa szum i drobne ziarno; większe = łagodniejsze kształty"), &mut p.smooth, 0.0..=10.0, 0.02, " mm", 1.0);
                        row(ui, tr!("Wyostrzanie"), tr!("Wyraźniejsze drobne szczegóły (np. oczy, włosy); za mocne podkreśla też szum"), &mut p.sharpen, 0.0..=1.0, 0.3, " %", 100.0);
                    });
                    if ui.checkbox(&mut p.invert, tr!("Ciemne wyżej (odwróć)")).on_hover_text(tr!("Zwykle jasne miejsca są wyżej; zaznacz dla zdjęć, w których wypukłe jest ciemne")).changed() {
                        commit.set(true);
                    }
                    if ui.checkbox(&mut p.mirror, tr!("Odbicie lustrzane")).on_hover_text(tr!("Lewo ↔ prawo, np. do stempla")).changed() {
                        commit.set(true);
                    }
                });
                egui::CollapsingHeader::new(tr!("Kształt")).id_salt("relief_shape").show(ui, |ui| {
                    egui::Grid::new("relief_shape").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                        row(ui, tr!("Płaskie tło"), tr!("Wszystko niżej niż ten próg trafia płasko na podstawę — tło za postacią albo napisem"), &mut p.background, 0.0..=1.0, 0.3, " %", 100.0);
                        ui_kit::label(ui, tr!("Schodki"));
                        let resp = ui
                            .add(egui::DragValue::new(&mut p.steps).range(0..=30).speed(0.1).custom_formatter(|v, _| if v < 2.0 { tr!("gładko").to_string() } else { format!("{v:.0}") }))
                            .on_hover_text(tr!("Liczba poziomów wysokości, jak warstwice na mapie (0 = gładko)"));
                        if resp.dragged() || resp.has_focus() {
                            editing.set(true);
                        }
                        if (resp.changed() && !resp.dragged()) || resp.drag_stopped() || resp.lost_focus() {
                            commit.set(true);
                        }
                        ui.end_row();
                        row(ui, tr!("Ramka — szerokość"), tr!("Płaska ramka wokół płaskorzeźby (0 = bez ramki)"), &mut p.frame_width, 0.0..=200.0, 0.1, " mm", 1.0);
                        row(ui, tr!("Ramka — wysokość"), tr!("Wysokość ramki nad podstawą"), &mut p.frame_height, 0.0..=200.0, 0.05, " mm", 1.0);
                    });
                    if ui.checkbox(&mut p.oval, tr!("Owal")).on_hover_text(tr!("Tylko owal wpisany w prostokąt (wewnątrz ramki), reszta na podstawie — np. portret")).changed() {
                        commit.set(true);
                    }
                });
                egui::CollapsingHeader::new(tr!("Kadrowanie")).id_salt("relief_crop").show(ui, |ui| {
                    egui::Grid::new("relief_crop").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                        let hint = tr!("Część zdjęcia obcięta z tej strony (najwyżej 45 %)");
                        for (n, label) in [(0, tr!("Z lewej")), (1, tr!("Z prawej")), (2, tr!("Z góry")), (3, tr!("Z dołu"))] {
                            row(ui, label, hint, &mut p.crop[n], 0.0..=0.45, 0.2, " %", 100.0);
                        }
                    });
                });
                if commit.get() && !editing.get() {
                    relief_apply = Some(p);
                    self.relief_edit = None;
                } else if p != r.params {
                    self.relief_edit = Some(p);
                } else {
                    self.relief_edit = None;
                }
            }
            if let Some(sh) = &m.shape {
                let mut p = self.shape_edit.unwrap_or(sh.params);
                let commit = std::cell::Cell::new(false);
                let editing = std::cell::Cell::new(false);
                let row = |ui: &mut egui::Ui, label: &str, hint: &str, v: &mut f64, range: std::ops::RangeInclusive<f64>, speed: f64, suffix: &str| {
                    ui_kit::label(ui, label);
                    let resp = ui.add(egui::DragValue::new(v).range(range).speed(speed).suffix(suffix).max_decimals(3)).on_hover_text(hint);
                    if resp.dragged() || resp.has_focus() {
                        editing.set(true);
                    }
                    if (resp.changed() && !resp.dragged()) || resp.drag_stopped() || resp.lost_focus() {
                        commit.set(true);
                    }
                    ui.end_row();
                };
                use cam_io::ShapeProfile as P;
                ui.horizontal_wrapped(|ui| {
                    for (pr, name, hint) in [
                        (P::Flat, tr!("Płaski"), tr!("Pionowe ścianki i płaska góra")),
                        (P::Round, tr!("Zaokrąglony"), tr!("Krawędź zaokrąglona promieniem, płaska góra")),
                        (P::Bevel, tr!("Skos"), tr!("Krawędź ścięta pod kątem (jak odwrotny V-carving)")),
                        (P::Dome, tr!("Kopuła"), tr!("Najwyżej w środku każdego kształtu — jak poduszka")),
                    ] {
                        if ui.radio_value(&mut p.profile, pr, name).on_hover_text(hint).changed() {
                            commit.set(true);
                        }
                    }
                });
                egui::Grid::new("shape").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                    row(ui, tr!("Wysokość"), tr!("Wysokość kształtu nad podstawą"), &mut p.height, 0.0..=200.0, 0.05, " mm");
                    match p.profile {
                        P::Round => row(ui, tr!("Promień"), tr!("Promień zaokrąglenia krawędzi"), &mut p.radius, 0.05..=100.0, 0.02, " mm"),
                        P::Bevel => row(ui, tr!("Kąt skosu"), tr!("Kąt od poziomu: 45° — tyle samo w górę co w bok"), &mut p.angle, 5.0..=85.0, 0.5, "°"),
                        _ => {}
                    }
                    row(ui, tr!("Podstawa"), tr!("Materiał pod kształtem i tło wokół niego"), &mut p.base, 0.0..=500.0, 0.1, " mm");
                    row(ui, tr!("Margines"), tr!("Tło wokół kształtu z każdej strony"), &mut p.margin, 0.0..=200.0, 0.1, " mm");
                    row(ui, tr!("Dokładność siatki"), tr!("Odstęp punktów siatki: mniejszy = gładsze krawędzie, ale wolniej (najwyżej 1000 punktów na dłuższym boku)"), &mut p.cell, 0.02..=5.0, 0.01, " mm");
                });
                if ui.checkbox(&mut p.inverted, tr!("Wklęsły")).on_hover_text(tr!("Kształt wgłębiony w płaskiej górze — np. misa albo wgłębiony napis")).changed() {
                    commit.set(true);
                }
                ui.label(RichText::new(tr!("Kopia zaznaczonych krzywych — po ich zmianie utwórz kształt od nowa.")).small().color(ui_kit::LABEL));
                if commit.get() && !editing.get() {
                    shape_apply = Some(p);
                    self.shape_edit = None;
                } else if p != sh.params {
                    self.shape_edit = Some(p);
                } else {
                    self.shape_edit = None;
                }
            }
            egui::Grid::new("model3d").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                if m.relief.is_none() && m.shape.is_none() {
                    ui_kit::label(ui, tr!("Jednostki pliku"));
                    ui.horizontal(|ui| {
                        changed |= ui.radio_value(&mut m.units, 1.0, "mm").changed();
                        changed |= ui.radio_value(&mut m.units, 25.4, tr!("cale")).changed();
                    });
                    ui.end_row();
                    ui_kit::label(ui, tr!("Skala"));
                    let mut pct = m.scale * 100.0;
                    if ui.add(egui::DragValue::new(&mut pct).range(1.0..=10000.0).speed(0.5).suffix(" %")).changed() {
                        m.scale = pct / 100.0;
                        changed = true;
                    }
                    ui.end_row();
                }
                // kształt stoi na krzywych — obracanie rozjechałoby go z nimi
                if m.shape.is_none() {
                    ui_kit::label(ui, tr!("Obróć o 90°"));
                    ui.horizontal(|ui| {
                        for (axis, name) in [(0, "X"), (1, "Y"), (2, "Z")] {
                            if ui.button(name).on_hover_text(tr!("Obrót o 90° wokół osi {}", name)).clicked() {
                                m.rotate(axis);
                                changed = true;
                            }
                        }
                    });
                    ui.end_row();
                }
                changed |= ui_kit::num(ui, tr!("Naddatek nad modelem"), &mut m.top_allowance, 0.0..=500.0, 0.1, " mm");
            });
            if (m.stock_thickness() - thickness).abs() > 1e-6 {
                fit_stock = ui
                    .small_button(tr!("Półfabrykat według modelu ({:.1} mm)", m.stock_thickness()))
                    .on_hover_text(tr!("Grubość półfabrykatu = wysokość modelu + naddatek nad nim"))
                    .clicked();
            }
            ui.label(RichText::new(tr!("Góra modelu na Z = −naddatek; zero w lewym dolnym rogu półfabrykatu.")).small().color(ui_kit::LABEL));
            // podcięcia: frez od góry ich nie obrobi
            let under = m.undercut_area();
            if under > 1.0 {
                let fp = m.size()[0] * m.size()[1];
                ui.label(
                    RichText::new(tr!("Model ma podcięcia (ok. {:.0} mm², {:.0}% rzutu) — od góry ich nie obrobisz. Obróć model albo obrabiaj z dwóch stron.",
                        under,
                        100.0 * under / fp.max(1e-9)
                    ))
                    .small()
                    .color(Color32::from_rgb(230, 180, 80)),
                );
            }
            ui.add_space(4.0);
            ui.label(RichText::new(tr!("KRZYWE Z MODELU")).small().strong().color(ui_kit::LABEL));
            if ui
                .button(tr!("Sylwetka na krzywe"))
                .on_hover_text(tr!("Obrys modelu widzianego z góry — np. do wycięcia profilem albo jako granica obróbki"))
                .clicked()
            {
                outline = Some(None);
            }
            ui.horizontal(|ui| {
                if ui
                    .button(tr!("Obrys powyżej Z na krzywe"))
                    .on_hover_text(tr!("Obszar, w którym model jest wyżej niż podane Z — np. kieszeń 2,5D do tej głębokości wokół wyspy"))
                    .clicked()
                {
                    outline = Some(Some(self.outline_z));
                }
                let top = -m.top_allowance;
                let bottom = top - m.size()[2];
                ui.add(egui::DragValue::new(&mut self.outline_z).range(bottom..=top).speed(0.1).prefix("Z ").suffix(" mm"));
            });
        });
        if let Some(p) = shape_apply {
            let before = m.size()[2] + m.top_allowance;
            m.set_shape_params(p);
            if (before - thickness).abs() < 1e-6 {
                fit_stock = true;
            }
            changed = true;
        } else if let Some(p) = relief_apply {
            let before = m.size()[2] + m.top_allowance;
            m.set_relief_params(p);
            // półfabrykat szedł za modelem — idzie dalej (np. po zmianie podstawy)
            if (before - thickness).abs() < 1e-6 {
                fit_stock = true;
            }
            changed = true;
        } else if changed {
            m.refresh();
        }
        if changed {
            self.doc.recompute_bbox();
            self.doc.ops_dirty = true;
            self.doc.revision += 1;
        }
        if fit_stock {
            if let Some(m) = &self.doc.stock.model {
                self.doc.stock.thickness = m.stock_thickness();
                self.doc.revision += 1;
            }
        }
        if let Some(above) = outline {
            let now = Self::now(ui.ctx());
            let n = self.doc.model_outline(above);
            if n == 0 {
                self.view2d.flash(tr!("Model nie wystaje ponad tę wysokość"), now);
            }
        }
        if remove {
            let name = self.doc.stock.model.take().map(|m| m.name).unwrap_or_default();
            self.doc.recompute_bbox();
            self.doc.revision += 1;
            self.doc.label(crate::history::Mark::new(crate::icons::Icon::Delete), tr!("Usunięto model 3D: {}", name));
        }
    }

    /// Obróbka dwustronna: włącznik, oś odwracania, kołki ustalające.
    fn two_sided_card(&mut self, ui: &mut egui::Ui) {
        use crate::doc::{FlipAxis, TwoSided};
        let mut add_pins = false;
        let sb = self.doc.stock_box();
        ui_kit::card(ui, |ui| {
            let mut on = self.doc.stock.two_sided.is_some();
            if ui
                .checkbox(&mut on, RichText::new(tr!("OBRÓBKA DWUSTRONNA")).small().strong().color(ui_kit::LABEL))
                .on_hover_text(tr!("Operacje strony B są odbijane względem osi odwracania; płytę ustawia się na kołkach"))
                .changed()
            {
                self.doc.stock.two_sided = on.then(|| {
                    let pos = sb.map_or(0.0, |b| b.center().x);
                    TwoSided { pos, ..Default::default() }
                });
                self.doc.ops_dirty = true;
                self.doc.revision += 1;
            }
            let Some(t) = self.doc.stock.two_sided.as_mut() else { return };
            let mut changed = false;
            egui::Grid::new("two_sided").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                ui_kit::label(ui, tr!("Odwracanie"));
                ui.horizontal(|ui| {
                    if ui.radio_value(&mut t.axis, FlipAxis::Y, tr!("lewo / prawo")).on_hover_text(tr!("Wokół osi Y")).changed()
                        | ui.radio_value(&mut t.axis, FlipAxis::X, tr!("przód / tył")).on_hover_text(tr!("Wokół osi X")).changed()
                    {
                        if let Some(b) = sb {
                            t.pos = if t.axis == FlipAxis::Y { b.center().x } else { b.center().y };
                        }
                        changed = true;
                    }
                });
                ui.end_row();
                ui_kit::label(ui, if t.axis == FlipAxis::Y { tr!("Oś na X") } else { tr!("Oś na Y") });
                ui.horizontal(|ui| {
                    changed |= ui.add(egui::DragValue::new(&mut t.pos).speed(0.1).suffix(" mm")).changed();
                    if ui.small_button(tr!("środek")).on_hover_text(tr!("Oś przez środek półfabrykatu")).clicked() {
                        if let Some(b) = sb {
                            t.pos = if t.axis == FlipAxis::Y { b.center().x } else { b.center().y };
                            changed = true;
                        }
                    }
                });
                ui.end_row();
                changed |= ui_kit::num(ui, tr!("Kołki Ø"), &mut t.pin_diameter, 1.0..=30.0, 0.1, " mm");
                changed |= ui_kit::num(ui, tr!("W stół ofiarny"), &mut t.pin_extra, 0.0..=30.0, 0.1, " mm");
                changed |= ui_kit::num(ui, tr!("Odstęp od detalu"), &mut t.pin_gap, 0.0..=100.0, 0.1, " mm");
            });
            add_pins = ui
                .button(tr!("Dodaj otwory na kołki"))
                .on_hover_text(tr!("Dwa otwory na osi odwracania, poza detalem, przez materiał i w stół — operacja na początku strony A"))
                .clicked();
            ui.label(
                RichText::new(tr!("Strona B: w ustawieniach operacji. Po odwróceniu płyty na kołki ustaw Z0 na nowej górze."))
                    .small()
                    .color(ui_kit::LABEL),
            );
            if changed {
                self.doc.ops_dirty = true;
                self.doc.revision += 1;
            }
        });
        if add_pins {
            self.add_pins(ui.ctx());
        }
    }

    /// Otwory na kołki ustalające: na osi odwracania, poza detalem, operacja na początku.
    fn add_pins(&mut self, ctx: &egui::Context) {
        let now = Self::now(ctx);
        let Some(t) = self.doc.stock.two_sided.clone() else { return };
        let pins_layer = "KOŁKI";
        if self.doc.contours.iter().any(|c| self.doc.layers.get(c.layer).is_some_and(|l| l.name == pins_layer)) {
            self.view2d.flash(tr!("Otwory na kołki już są (warstwa KOŁKI)"), now);
            return;
        }
        let Some([a, b]) = self.doc.pin_centers() else { return };
        let r = t.pin_diameter * 0.5;
        // narzędzie: wiertło tej średnicy, a gdy go nie ma — frezowanie otworu frezem głównym
        let main = self.ops_ui.palette_tool.and_then(|id| self.tools.get(id)).or(self.tools.tools.first()).cloned();
        let drill = self
            .tools
            .tools
            .iter()
            .find(|x| matches!(x.kind, cam_ops::ToolKind::Drill { .. }) && (x.diameter - t.pin_diameter).abs() <= 0.1)
            .cloned();
        let (tool, sub) = match (drill, main) {
            (Some(d), _) => (d, Sub::DrillPeck),
            (None, Some(m)) if t.pin_diameter > m.diameter * 1.05 => (m, Sub::DrillHelix),
            _ => {
                self.error = Some(tr!("Brak wiertła Ø{} w bibliotece, a frez jest za duży na taki otwór. Dodaj wiertło albo zmień średnicę kołków.",
                    t.pin_diameter
                ));
                return;
            }
        };
        let items: Vec<crate::doc::ClipItem> = [a, b]
            .into_iter()
            .map(|c| crate::doc::ClipItem {
                contour: cam_geom::Contour::circle(c, r),
                layer: pins_layer.into(),
                source: tr!("Kołki ustalające").into(),
            })
            .collect();
        let first = self.doc.contours.len();
        self.doc.add_contours(&items, Vec2::new(0.0, 0.0));
        let Some((kind, _, _)) = sub.op_template(self.doc.stock.thickness) else { return };
        let depth = self.doc.stock.thickness + t.pin_extra;
        let mut cut = CutParams { depth, safe_z: self.machine().safe_z, ..Default::default() };
        cut.apply_tool(&tool, &self.doc.stock.material);
        let op = Operation {
            side: cam_ops::Side::A,
            name: tr!("Kołki ustalające").into(),
            enabled: true,
            kind,
            tool_id: tool.id,
            cut,
            contours: vec![first, first + 1],
        };
        let i = self.doc.add_op(op);
        self.doc.move_op_to(i, 0);
        self.doc.label(
            crate::history::Mark::new(crate::icons::Icon::DrillPeck).badge(crate::history::Badge::Add),
            tr!("Otwory na kołki Ø{}", t.pin_diameter),
        );
        self.view2d.flash(tr!("Dodano otwory na kołki Ø{} (głębokość {} mm)", t.pin_diameter, depth), now);
    }

    fn stock_card(&mut self, ui: &mut egui::Ui) {
        let doc = &mut self.doc;
        let mut materials: Vec<String> = vec!["Drewno".into()];
        for t in &self.tools.tools {
            for p in &t.presets {
                if !materials.contains(&p.material) {
                    materials.push(p.material.clone());
                }
            }
        }
        if !materials.contains(&doc.stock.material) {
            materials.push(doc.stock.material.clone());
        }
        ui_kit::card(ui, |ui| {
            ui_kit::title(ui, tr!("Półfabrykat"));
            egui::Grid::new("stock").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                let a = ui_kit::big_num(ui, tr!("Grubość"), &mut doc.stock.thickness, 0.1..=500.0, 0.1, " mm");
                let b = ui_kit::num(ui, tr!("Naddatek XY"), &mut doc.stock.margin, 0.0..=500.0, 0.1, " mm");
                ui_kit::label(ui, tr!("Materiał"));
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("material").selected_text(cam_i18n::tr_dyn(&doc.stock.material)).show_ui(ui, |ui| {
                        for m in &materials {
                            ui.selectable_value(&mut doc.stock.material, m.clone(), cam_i18n::tr_dyn(m));
                        }
                    });
                    if !doc.ops.is_empty()
                        && ui
                            .small_button(tr!("Do operacji"))
                            .on_hover_text(tr!("Zastosuj obroty, posuwy i krok w dół z biblioteki narzędzi dla tego materiału we wszystkich operacjach"))
                            .clicked()
                    {
                        let m = doc.stock.material.clone();
                        for op in &mut doc.ops {
                            if let Some(t) = self.tools.get(op.tool_id) {
                                op.cut.apply_tool(t, &m);
                            }
                        }
                        doc.ops_dirty = true;
                    }
                });
                ui.end_row();
                if a || b {
                    doc.revision += 1;
                }
            });
            if let Some(sb) = doc.stock_box() {
                let s = sb.size();
                let m = self.machines.active();
                let fits = m.is_none_or(|m| s.x <= m.travel_x && s.y <= m.travel_y);
                let text = tr!("{:.1} × {:.1} × {:.1} mm, Z0 = góra{}",
                    s.x,
                    s.y,
                    doc.stock.thickness,
                    if fits { "" } else { tr!(" — WIĘKSZY NIŻ POLE ROBOCZE") }
                );
                ui.label(RichText::new(text).small().color(if fits { ui_kit::LABEL } else { Color32::LIGHT_RED }));
            }
        });
    }

    /// Warstwy i lista krzywych — zwijane, żeby nie zajmowały miejsca.
    fn layers_and_curves(&mut self, ui: &mut egui::Ui) {
        let doc = &mut self.doc;
        let hovered = self.view2d.hovered;
        ui_kit::card(ui, |ui| {
            if !doc.layers.is_empty() {
                let visible = doc.layers.iter().filter(|l| l.visible).count();
                let head = RichText::new(tr!("WARSTWY  {} / {}", visible, doc.layers.len())).small().strong().color(ui_kit::LABEL);
                egui::CollapsingHeader::new(head).id_salt("layers").default_open(false).show(ui, |ui| {
                    let mut changed = false;
                    ui.horizontal_wrapped(|ui| {
                        for l in &mut doc.layers {
                            changed |= ui.checkbox(&mut l.visible, &l.name).changed();
                        }
                    });
                    if changed {
                        doc.revision += 1;
                    }
                });
            }
            let head = RichText::new(tr!("KRZYWE  {}  ·  zaznaczone {}", doc.contours.len(), doc.selected_count()))
                .small()
                .strong()
                .color(ui_kit::LABEL);
            egui::CollapsingHeader::new(head).id_salt("curves").default_open(false).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.small_button(tr!("Zamknięte")).on_hover_text(tr!("Zaznacz wszystkie zamknięte krzywe")).clicked() {
                        for i in 0..doc.contours.len() {
                            let v = doc.is_visible(i) && doc.contours[i].contour.closed;
                            doc.set_selected(i, v);
                        }
                    }
                    if ui.small_button(tr!("Okręgi")).on_hover_text(tr!("Zaznacz wszystkie okręgi (do wiercenia)")).clicked() {
                        for i in 0..doc.contours.len() {
                            let v = doc.is_visible(i) && doc.contours[i].contour.as_circle().is_some();
                            doc.set_selected(i, v);
                        }
                    }
                    if ui.small_button(tr!("Wszystkie")).clicked() {
                        for i in 0..doc.contours.len() {
                            let v = doc.is_visible(i);
                            doc.set_selected(i, v);
                        }
                    }
                    if ui.small_button(tr!("Odznacz")).clicked() {
                        doc.clear_selection();
                    }
                });
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                egui::ScrollArea::vertical().auto_shrink([false, true]).show_rows(
                    ui,
                    ui.text_style_height(&egui::TextStyle::Body) + 4.0,
                    doc.contours.len(),
                    |ui, range| {
                        for i in range {
                            let c = &doc.contours[i];
                            let kind_color = if c.contour.closed { colors::CLOSED } else { colors::OPEN };
                            let shape = match c.contour.as_circle() {
                                Some((_, r)) => format!("Ø{:.2}", r * 2.0),
                                None if c.contour.closed => "●".into(),
                                None => "○".into(),
                            };
                            let layer = doc.layers.get(c.layer).map_or("", |l| l.name.as_str());
                            let text = RichText::new(format!("#{:<3}{:<7}{:>7.1}  {}", i + 1, shape, c.length, layer))
                                .monospace()
                                .color(if Some(i) == hovered { Color32::WHITE } else { kind_color });
                            let visible = doc.is_visible(i);
                            let r = ui.add_enabled(visible, egui::Button::selectable(doc.selected[i], text));
                            if r.clicked() {
                                let additive = ui.input(|inp| inp.modifiers.command || inp.modifiers.shift);
                                if additive {
                                    let v = !doc.selected[i];
                                    doc.set_selected(i, v);
                                } else {
                                    doc.clear_selection();
                                    doc.set_selected(i, true);
                                }
                            }
                        }
                    },
                );
            });
        });
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            match self.view2d.cursor_world {
                Some(p) => ui.monospace(format!("X {:>9.3}  Y {:>9.3}", p.x, p.y)),
                None => ui.monospace("X        —  Y        —"),
            };
            ui.separator();
            let sub = self.toolbar.current();
            ui.label(tr!("Aktywne: {} › {}", sub.group().label(), sub.label()));
            ui.separator();
            ui.label(tr!("Zaznaczone: {}", self.doc.selected_count()));
            ui.separator();
            ui.label(
                RichText::new(
                    tr!("Tab = Projekt 2D / Symulacja · Ctrl+Z / Ctrl+Y = cofnij / ponów · Esc/Enter = koniec trybu · PPM = przesuń widok · kółko = zoom · F = dopasuj"),
                )
                .weak()
                .small(),
            );
        });
    }

    fn open_automation(&mut self) {
        let saved = storage::load_layer_rules();
        let mut opts = crate::automation::AutoOptions::default();
        for l in &self.doc.layers {
            let c = saved.get(&l.name).copied().unwrap_or_else(|| crate::automation::Category::from_layer_name(&l.name));
            opts.layers.insert(l.name.clone(), c);
        }
        self.auto = Some(opts);
    }

    /// Okno automatyzacji: wybór dla warstw i opcji, podsumowanie, „Zastosuj”.
    fn automation_window(&mut self, ctx: &egui::Context) {
        use crate::automation::{apply, plan, Category};
        let Some(mut opts) = self.auto.take() else { return };
        let machine = self.machine();
        let p = plan(&self.doc, &self.tools, self.ops_ui.palette_tool, machine.safe_z, &opts);
        let used: Vec<usize> = self.doc.ops.iter().flat_map(|o| o.contours.iter().copied()).collect();
        let mut keep = true;
        let mut apply_now = false;
        egui::Window::new(tr!("Automatyzacja"))
            .collapsible(false)
            .resizable(false)
            .default_width(520.0)
            .show(ctx, |ui| {
                ui.label(RichText::new(tr!("Zaznacz, co program ma zrobić. Całość to jeden krok w historii — Ctrl+Z cofa wszystko.")).weak());
                ui.add_space(6.0);
                ui.checkbox(&mut opts.create_ops, RichText::new(tr!("Operacje dla krzywych bez operacji")).strong());
                if opts.create_ops {
                    egui::Frame::new().inner_margin(egui::Margin { left: 24, right: 0, top: 2, bottom: 4 }).show(ui, |ui| {
                        egui::Grid::new("auto_layers").num_columns(3).spacing([12.0, 4.0]).show(ui, |ui| {
                            ui_kit::label(ui, tr!("Warstwa"));
                            ui_kit::label(ui, tr!("Wolne krzywe"));
                            ui_kit::label(ui, tr!("Co zrobić"));
                            ui.end_row();
                            for (li, l) in self.doc.layers.iter().enumerate() {
                                let free = (0..self.doc.contours.len())
                                    .filter(|&i| self.doc.contours[i].layer == li && !used.contains(&i))
                                    .count();
                                ui.label(&l.name);
                                ui.label(free.to_string());
                                let cur = opts.layers.entry(l.name.clone()).or_insert(Category::Auto);
                                egui::ComboBox::from_id_salt(("auto_layer", li)).selected_text(cur.label()).show_ui(ui, |ui| {
                                    for c in Category::ALL {
                                        ui.selectable_value(cur, c, c.label());
                                    }
                                });
                                ui.end_row();
                            }
                        });
                        ui.label(
                            RichText::new(tr!("„z kształtu”: okrąg w rozmiarze wiertła to wiercenie (większy niż frez: frezowanie otworu), kontur zewnętrzny to profil zewnętrzny, kontur w środku detalu to profil wewnętrzny, linia otwarta to grawer. Wybory dla warstw są zapamiętywane."))
                                .small()
                                .weak(),
                        );
                    });
                }
                ui.checkbox(&mut opts.corners, RichText::new(tr!("Uszka w narożnikach")).strong())
                    .on_hover_text(tr!("We wszystkich profilach wewnętrznych i kieszeniach"));
                ui.checkbox(&mut opts.tabs, RichText::new(tr!("Mostki według obwodu")).strong())
                    .on_hover_text(tr!("Profile zewnętrzne: około jeden mostek na 150 mm obwodu, od 2 do 12"));
                ui.checkbox(&mut opts.order, RichText::new(tr!("Kolejność według narzędzi")).strong())
                    .on_hover_text(tr!("Operacje tym samym frezem po sobie, wycinanie detalu na końcu"));
                ui.separator();
                ui_kit::title(ui, tr!("Podsumowanie"));
                for line in p.summary(&opts) {
                    ui.label(line);
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let green = Color32::from_rgb(70, 190, 110);
                    let b = egui::Button::new(RichText::new(tr!("Zastosuj")).strong().color(Color32::WHITE))
                        .fill(green.gamma_multiply(0.3))
                        .stroke(egui::Stroke::new(1.0, green));
                    if ui.add(b).clicked() {
                        apply_now = true;
                    }
                    if ui.button(tr!("Anuluj")).clicked() {
                        keep = false;
                    }
                });
            });
        if apply_now {
            let mut rules = storage::load_layer_rules();
            for (k, v) in &opts.layers {
                rules.insert(k.clone(), *v);
            }
            storage::save_layer_rules(&rules);
            let n = p.new_ops.len();
            apply(&mut self.doc, p, &opts);
            self.stop_mode();
            self.view2d.flash(tr!("Automatyzacja: {} nowych operacji", n), Self::now(ctx));
            keep = false;
        }
        if keep {
            self.auto = Some(opts);
        }
    }

    fn shortcuts_window(&mut self, ctx: &egui::Context) {
        let keys: Vec<(&str, &str)> = vec![
            ("Ctrl+O", tr!("otwórz DXF lub projekt")),
            ("Ctrl+I", tr!("dodaj DXF lub projekt do bieżącego")),
            ("Ctrl+S", tr!("zapisz projekt")),
            ("Ctrl+Shift+S", tr!("zapisz projekt jako…")),
            ("Ctrl+E", tr!("eksportuj G-code")),
            ("", ""),
            ("Ctrl+Z", tr!("cofnij")),
            (tr!("Ctrl+Y, Ctrl+Shift+Z"), tr!("ponów")),
            ("Ctrl+X", tr!("wytnij zaznaczone krzywe")),
            ("Ctrl+C", tr!("kopiuj zaznaczone krzywe")),
            ("Ctrl+V", tr!("wklej (w miejsce kursora)")),
            ("Delete", tr!("usuń zaznaczone krzywe, a bez nich — zaznaczoną operację")),
            ("Ctrl+A", tr!("zaznacz wszystkie krzywe")),
            ("Esc", tr!("zakończ tryb / odznacz")),
            ("Enter", tr!("zakończ tryb")),
            ("", ""),
            ("Tab", tr!("przełącz Projekt 2D / Symulacja")),
            ("F", tr!("dopasuj widok")),
            (tr!("Spacja"), tr!("odtwarzanie symulacji")),
            (tr!("kółko myszy"), tr!("powiększenie")),
            (tr!("prawy / środkowy przycisk"), tr!("przesuwanie widoku")),
            (tr!("Shift / Ctrl + klik"), tr!("dodaj do zaznaczenia")),
        ];
        egui::Window::new(tr!("Skróty klawiszowe"))
            .open(&mut self.shortcuts_open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                egui::Grid::new("keys").num_columns(2).spacing([24.0, 4.0]).show(ui, |ui| {
                    for (k, what) in &keys {
                        if k.is_empty() {
                            ui.end_row();
                            continue;
                        }
                        ui.label(RichText::new(*k).monospace().strong());
                        ui.label(*what);
                        ui.end_row();
                    }
                });
            });
    }

    /// „Plik › Ustawienia programu…”: język, widok i moduły (sterowanie maszyną).
    /// Zmiany działają od razu i są zapisywane.
    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let mut open = true;
        egui::Window::new(tr!("Ustawienia programu"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(170.0);
                        for (i, name) in [tr!("Ogólne"), tr!("Widok"), tr!("Moduły")].into_iter().enumerate() {
                            let b = egui::Button::selectable(self.settings_page == i as u8, RichText::new(name).size(15.0))
                                .min_size(egui::vec2(170.0, 40.0));
                            if ui.add(b).clicked() {
                                self.settings_page = i as u8;
                            }
                        }
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.set_width(560.0);
                        ui.set_min_height(380.0);
                        match self.settings_page {
                            0 => {
                                ui_kit::title(ui, "Język / Language");
                                for l in cam_i18n::Lang::ALL {
                                    let b = egui::Button::selectable(cam_i18n::lang() == l, RichText::new(l.name()).size(15.0))
                                        .min_size(egui::vec2(220.0, 40.0));
                                    if ui.add(b).clicked() {
                                        cam_i18n::set_lang(l);
                                        storage::save_language(l);
                                        self.doc.ops_dirty = true;
                                    }
                                }
                            }
                            1 => {
                                let mut gpu = self.sim.gpu_enabled;
                                if ui
                                    .checkbox(&mut gpu, RichText::new(tr!("Symulacja materiału na karcie graficznej (GPU)")).size(15.0))
                                    .on_hover_text(tr!("Płynny ubytek materiału przy dużych programach. Na słabej karcie (np. zintegrowanej) wyłącz — wtedy symulację liczy procesor."))
                                    .changed()
                                {
                                    self.sim.set_gpu_enabled(gpu);
                                    storage::save_gpu_sim(gpu);
                                }
                                ui.add_space(6.0);
                                ui.checkbox(&mut self.show_history, RichText::new(tr!("Historia zmian")).size(15.0));
                            }
                            _ => self.settings_modules(ui),
                        }
                    });
                });
            });
        if !open {
            self.settings_open = false;
        }
    }

    fn settings_modules(&mut self, ui: &mut egui::Ui) {
        let on = self.control.enabled;
        let locked = self.control.locks_machine();
        let accent = if on { crate::control::GREEN } else { Color32::from_gray(90) };
        ui_kit::accent_card(ui, accent, |ui| {
            let mut v = on;
            let r = ui
                .add_enabled(
                    !(on && locked),
                    egui::Checkbox::new(&mut v, RichText::new(tr!("Sterowanie maszyną (GRBL / FluidNC)")).size(16.0).strong()),
                )
                .on_disabled_hover_text(tr!("Maszyna jest połączona — rozłącz ją, zanim wyłączysz moduł."));
            if r.changed() {
                self.control.enabled = v;
                storage::save_bool("machine_control", v);
                if v {
                    self.mode = ViewMode::Control;
                } else if self.mode == ViewMode::Control {
                    self.mode = ViewMode::Project;
                }
            }
            ui.add_space(4.0);
            ui.label(tr!("Dodaje zakładkę Sterowanie: połączenie z maszyną kablem USB, ruch ręczny, zerowanie, sonda, wysyłanie programu z projektu lub pliku."));
            ui.label(tr!("W danej chwili połączona jest jedna maszyna — ta wybrana jako aktywna. Póki połączenie trwa, aktywnej maszyny nie da się zmienić."));
            ui.label(tr!("Maszyną steruje osobny proces: obróbka trwa, gdy przygotowujesz następny projekt, i nie przerywa się, gdy okno Millwise się zamknie albo zawiesi."));
            ui.label(RichText::new(tr!("Maszyny z LinuxCNC nie są obsługiwane (LinuxCNC ma własny interfejs sterowania).")).color(ui_kit::LABEL));
            if on && locked {
                ui.label(RichText::new(tr!("Maszyna jest połączona — rozłącz ją, zanim wyłączysz moduł.")).color(crate::control::AMBER));
            }
        });
        if on {
            ui.add_space(8.0);
            let mut auto = self.control.autoconnect;
            if ui.checkbox(&mut auto, RichText::new(tr!("Łącz z maszyną automatycznie po starcie programu")).size(15.0)).changed() {
                self.control.autoconnect = auto;
                storage::save_bool("control_autoconnect", auto);
            }
            let mut ask = self.control.ask_start;
            if ui
                .checkbox(&mut ask, RichText::new(tr!("Pytaj przed startem programu (lista kontrolna)")).size(15.0))
                .changed()
            {
                self.control.ask_start = ask;
                storage::save_bool("control_ask_start", ask);
            }
        }
        ui.add_space(10.0);
        egui::Frame::new()
            .fill(crate::control::AMBER.gamma_multiply(0.1))
            .stroke(egui::Stroke::new(1.0, crate::control::AMBER.gamma_multiply(0.6)))
            .corner_radius(6.0)
            .inner_margin(10.0)
            .show(ui, |ui| {
                ui.label(
                    RichText::new(tr!(
                        "Program nie zastępuje wyłącznika awaryjnego. Przycisk Stop w programie zatrzymuje maszynę programowo (reset sterownika) — sprzętowy E-STOP musi być pod ręką."
                    ))
                    .color(Color32::from_rgb(232, 201, 140)),
                );
            });
    }

    fn about_window(&mut self, ctx: &egui::Context) {
        if !self.about_open {
            return;
        }
        let logo = self
            .logo
            .get_or_insert_with(|| {
                let img = egui::ColorImage::from_rgba_unmultiplied(
                    [700, 200],
                    include_bytes!("../../assets/logo/millwise-logo-dark-700x200.rgba"),
                );
                ctx.load_texture("millwise-logo", img, egui::TextureOptions::LINEAR)
            })
            .clone();
        let mut open = true;
        egui::Window::new(tr!("O programie")).open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            ui.image((logo.id(), egui::vec2(490.0, 140.0)));
            ui.add_space(6.0);
            ui.label(tr!("Wersja {}", env!("CARGO_PKG_VERSION")));
            ui.label(RichText::new(tr!("Grafika: {}", self.graphics)).small().weak())
                .on_hover_text(tr!("Gdy okno się nie otwiera, uruchom z opcją --gl (OpenGL)"));
            ui.label(tr!("Ścieżki narzędzia i G-code dla frezarek CNC 3-osiowych (GRBL, FluidNC, LinuxCNC)."));
            ui.add_space(6.0);
            ui.label(format!("Copyright © 2026 {}", COPYRIGHT_HOLDER));
            ui.label(
                RichText::new(
                    tr!("Ten program jest wolnym oprogramowaniem: możesz go rozpowszechniać i/lub modyfikować \
                     na warunkach Powszechnej Licencji Publicznej GNU (GPL) w wersji 3 lub (według \
                     Twojego wyboru) dowolnej późniejszej.\n\
                     Program jest rozpowszechniany BEZ JAKIEJKOLWIEK GWARANCJI. Sprawdzaj G-code \
                     przed uruchomieniem na maszynie."),
                )
                .small(),
            );
            ui.horizontal(|ui| {
                ui.hyperlink_to(tr!("Tekst licencji GPL-3.0"), "https://www.gnu.org/licenses/gpl-3.0.html");
                ui.label(RichText::new(tr!("· biblioteki zewnętrzne: THIRD-PARTY.md")).small().weak());
            });
        });
        if !open {
            self.about_open = false;
        }
    }

    fn gcode_window(&mut self, ctx: &egui::Context) {
        let Some(lines) = &self.gcode_preview else { return };
        let mut open = true;
        let mut export = false;
        egui::Window::new(format!("G-code · {}", self.machine().name))
            .open(&mut open)
            .default_size([520.0, 600.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(tr!("{} linii", lines.len()));
                    if ui.button(tr!("Kopiuj")).clicked() {
                        ui.ctx().copy_text(lines.join("\n"));
                    }
                    if ui.button(tr!("Eksportuj…")).clicked() {
                        export = true;
                    }
                });
                ui.separator();
                let h = ui.text_style_height(&egui::TextStyle::Monospace);
                egui::ScrollArea::both().auto_shrink([false, false]).show_rows(ui, h, lines.len(), |ui, range| {
                    for i in range {
                        let l = &lines[i];
                        let color = if l.starts_with('(') {
                            Color32::from_rgb(120, 160, 120)
                        } else if l.starts_with("G0") {
                            Color32::from_rgb(220, 120, 120)
                        } else if l.starts_with('M') || l.starts_with('T') {
                            Color32::from_rgb(220, 190, 100)
                        } else {
                            Color32::from_gray(210)
                        };
                        ui.label(RichText::new(format!("{:>6}  {l}", i + 1)).monospace().color(color));
                    }
                });
            });
        if !open {
            self.gcode_preview = None;
        }
        if export {
            self.export_gcode();
        }
    }
}

/// Dla programisty: `MILLWISE_SCREENSHOT=plik.ppm` zapisuje zrzut własnego okna
/// (po kilkudziesięciu klatkach) i zamyka program.
fn dev_screenshot(ctx: &egui::Context) {
    let Ok(path) = std::env::var("MILLWISE_SCREENSHOT") else { return };
    // MILLWISE_SCREENSHOT_AT: numer klatki zrzutu (np. później, gdy symulacja musi się przeliczyć)
    let at: u64 = std::env::var("MILLWISE_SCREENSHOT_AT").ok().and_then(|v| v.parse().ok()).unwrap_or(40);
    let n = ctx.cumulative_frame_nr();
    if n <= at + 300 {
        ctx.request_repaint();
    }
    if n == at {
        let c = ctx.clone();
        let cb = egui::ScreenshotCallback::new(move |img| {
            let [w, h] = img.size;
            let mut data = format!("P6\n{} {}\n255\n", w, h).into_bytes();
            for p in &img.pixels {
                data.extend_from_slice(&[p.r(), p.g(), p.b()]);
            }
            if let Err(e) = std::fs::write(&path, data) {
                eprintln!("zrzut ekranu: {e}");
            }
            c.send_viewport_cmd(egui::ViewportCommand::Close);
            c.request_repaint();
        });
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(cb));
    }
}

impl eframe::App for CamApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let first = !crate::FIRST_FRAME.swap(true, std::sync::atomic::Ordering::SeqCst);
        let ctx = ui.ctx().clone();
        // okno zawsze zmaksymalizowane: pod Waylandem (KDE) samo `with_maximized` przy
        // tworzeniu okna bywa pomijane, więc jeszcze raz po pierwszej klatce
        if first && std::env::var_os("MILLWISE_SCREENSHOT").is_none() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
        }
        dev_screenshot(&ctx);
        // upuszczone pliki: dochodzą do projektu jako kolejne elementy
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if !dropped.is_empty() {
            self.add_files(dropped);
        }
        self.shortcuts(&ctx);
        self.ensure_generated();
        if self.doc.computing_3d() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }

        self.control.refresh();
        if self.mode == ViewMode::Control && !self.control.enabled {
            self.mode = ViewMode::Project;
        }
        // zamykanie okna, gdy maszyna pracuje: najpierw pytanie
        if ctx.input(|i| i.viewport().close_requested()) && self.control.job_active() && !self.close_confirmed {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.control.close_ask = true;
        }
        if self.control.close_dialog(&ctx).is_some() {
            self.close_confirmed = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        // zamykanie z niezapisanymi zmianami: najpierw pytanie (po pytaniu o pracującą maszynę)
        if ctx.input(|i| i.viewport().close_requested())
            && (!self.control.job_active() || self.close_confirmed)
            && !self.quit_confirmed
            && self.history.modified(&self.doc)
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.unsaved_ask = Some(AfterSave::Quit);
        }
        self.unsaved_dialog(&ctx);
        self.control.take_attention(&ctx);
        egui::Panel::top("menu").show(ui, |ui| self.menu(ui));
        // pasek pracy maszyny w zakładkach projektu i symulacji
        if self.mode != ViewMode::Control && self.control.show_strip() {
            let m = self.machine();
            let can_next = !self.doc.computing_3d() && self.doc.ops.iter().any(|o| o.enabled);
            let mut act = None;
            egui::Panel::top("job_strip").frame(egui::Frame::NONE).show(ui, |ui| act = self.control.job_strip(ui, &m, can_next));
            match act {
                Some(crate::control::StripAction::Open) => self.mode = ViewMode::Control,
                Some(crate::control::StripAction::SetNext) => {
                    self.ensure_complete();
                    let files = self.doc.gcode(&self.tools, &m);
                    self.control.set_next(self.file_stem(), files);
                }
                None => {}
            }
        }
        // program z projektu potrzebny poza zakładką (zrzuty ekranu)
        if self.mode != ViewMode::Control && self.control.wants_project() && !self.doc.computing_3d() && self.control.project_key() != Some(self.doc.paths_revision) {
            let files = self.doc.gcode(&self.tools, &self.machine());
            self.control.set_project(self.doc.paths_revision, self.file_stem(), files);
        }
        self.control.dev_autorun(&ctx);
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        if self.mode == ViewMode::Model && self.doc.stock.model.is_none() {
            self.mode = ViewMode::Project;
        }
        if self.work_mode == ViewMode::Model && self.doc.stock.model.is_none() {
            self.work_mode = ViewMode::Project;
        }
        if matches!(self.mode, ViewMode::Project | ViewMode::Model) {
            self.work_mode = self.mode;
        }

        if self.mode == ViewMode::Control {
            // program z projektu: G-code liczony od nowa tylko po zmianie ścieżek
            if self.doc.computing_3d() {
                self.control.set_project_busy();
            } else if self.control.project_key() != Some(self.doc.paths_revision) {
                let files = self.doc.gcode(&self.tools, &self.machine());
                self.control.set_project(self.doc.paths_revision, self.file_stem(), files);
            }
            let stock = self.doc.stock_box().map(|b| (b, self.doc.stock.thickness));
            let id = self.machine().id;
            let mut save = false;
            self.control.tool_stickouts = self.tools.tools.iter().map(|t| (t.number, t.stickout)).collect();
            match self.machines.machines.iter_mut().find(|m| m.id == id) {
                Some(m) => save = self.control.ui(ui, m, stock),
                None => {
                    egui::CentralPanel::default().show(ui, |ui| {
                        ui.label(tr!("Najpierw dodaj maszynę (menu Maszyny)."));
                    });
                }
            }
            if save {
                self.save_machines();
            }
            if std::mem::take(&mut self.control.back) {
                self.mode = self.work_mode;
            }
        } else if self.mode == ViewMode::Visual {
            // wizualizacja: tylko podgląd + symulacja (ze wszystkimi ścieżkami 3D)
            self.ensure_complete();
            let machine = self.machine();
            self.sim.sync(&ctx, &self.doc, &self.tools, &machine);
            self.sim.tick(&ctx);
            let machine_label = machine.controller.label().to_string();
            let machining = self.control.enabled;
            let can_machine = self.doc.ops.iter().any(|o| o.enabled);
            let mut gcode_action = None;
            egui::Panel::left("sim").resizable(false).exact_size(320.0).show(ui, |ui| {
                self.sim.panel(ui, |ui| {
                    gcode_action = ui_ops::gcode_buttons(ui, &machine_label, machining, can_machine);
                    ui.separator();
                })
            });
            match gcode_action {
                Some(OpsAction::ExportGcode) => self.export_gcode(),
                Some(OpsAction::Machine) => self.open_machining(),
                Some(OpsAction::PreviewGcode) => {
                    self.ensure_complete();
                    match self.preview_lines() {
                        Ok(l) => self.gcode_preview = Some(l),
                        Err(e) => self.error = Some(e),
                    }
                }
                _ => {}
            }
            let mut close = false;
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let rect = ui.available_rect_before_wrap();
                let display = self.sim.display(&self.doc, &self.tools, self.machines.active());
                close = self.view3d.ui(ui, rect, frame, &self.doc, display.as_ref(), ViewKind::Simulation);
            });
            if close {
                self.mode = self.work_mode;
                self.sim.playing = false;
            }
        } else {
            // zakładka modelu: tylko grupy, których da się tam użyć (domyślnie „3D”)
            if self.mode == ViewMode::Model && !self.toolbar.group.in_3d_view() {
                self.toolbar.group = Group::Model3D;
                self.pick_target = None;
            }
            let mut tb_action = None;
            egui::Panel::left("tb_groups").resizable(false).exact_size(88.0).show(ui, |ui| {
                tb_action = self.toolbar.groups_ui(ui, self.mode == ViewMode::Model);
            });
            egui::Panel::left("tb_subs").resizable(false).exact_size(96.0).show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if let Some(a) = self.toolbar.subs_ui(ui) {
                        tb_action = Some(a);
                    }
                });
            });
            if let Some(a) = tb_action {
                self.handle_toolbar(a, &ctx);
            }

            let machine_label = self.machine().controller.label().to_string();
            // w zakładce modelu nie klika się krzywych
            let picking = self.pick_target.filter(|_| self.toolbar.current().op_template(1.0).is_some() && self.mode != ViewMode::Model);
            let mut action = OpsAction::None;
            let machining = self.control.enabled;
            egui::Panel::left("ops").resizable(true).default_size(330.0).size_range(300.0..=440.0).show(ui, |ui| {
                // treść nie rozpycha panelu: długie wiersze ustawień (np. strategie 3D) się łamią
                ui.set_max_width(ui.available_width().min(440.0));
                action = ui_ops::ops_panel(ui, &mut self.doc, &self.tools, &mut self.ops_ui, picking, &machine_label, machining);
            });
            egui::Panel::right("geometry").resizable(true).default_size(260.0).show(ui, |ui| self.side_panel(ui));
            if self.show_history {
                egui::Panel::bottom("history")
                    .resizable(false)
                    .exact_size(48.0)
                    .frame(egui::Frame::side_top_panel(ui.style()).inner_margin(egui::Margin::symmetric(8, 6)))
                    .show(ui, |ui| self.history_panel(ui));
            }
            match action {
                OpsAction::None => {}
                OpsAction::ExportGcode => self.export_gcode(),
                OpsAction::Machine => self.open_machining(),
                OpsAction::Automation => self.open_automation(),
                OpsAction::Simulate => {
                    self.stop_mode();
                    self.mode = ViewMode::Visual;
                }
                OpsAction::PreviewGcode => {
                    self.ensure_complete();
                    match self.preview_lines() {
                        Ok(l) => self.gcode_preview = Some(l),
                        Err(e) => self.error = Some(e),
                    }
                }
                OpsAction::EditCurves(i) => {
                    // krzywe klika się na rysunku 2D
                    if self.mode == ViewMode::Model {
                        self.mode = ViewMode::Project;
                    }
                    if let Some(op) = self.doc.ops.get(i) {
                        self.toolbar.set(Sub::for_op(&op.kind));
                        self.pick_target = Some(i);
                        self.doc.selected_op = Some(i);
                    }
                }
                OpsAction::StopPicking => self.stop_mode(),
            }
            self.ensure_generated();

            let tool_d: Vec<f64> =
                self.doc.ops.iter().map(|op| self.tools.get(op.tool_id).map_or(0.0, |t| t.diameter)).collect();
            let machine = self.machine();
            // pole robocze: po połączeniu z położenia zera w maszynie, inaczej od zera X0 Y0
            let work_area = match self.control.machine_area(&machine) {
                Some(rect) => Some(crate::view2d::WorkArea { rect, from_machine: true }),
                None => crate::control::travel_from_home(&machine).map(|rect| crate::view2d::WorkArea { rect, from_machine: false }),
            };
            let sub = self.toolbar.current();
            let template = sub.op_template(self.doc.stock.thickness);
            let target = self.pick_target.filter(|&t| t < self.doc.ops.len());
            let target_kind = target.map(|t| self.doc.ops[t].kind.clone());
            let members: Vec<usize> = target.map(|t| self.doc.ops[t].contours.clone()).unwrap_or_default();
            let mut view_rect = egui::Rect::NOTHING;
            let mut events = Vec::new();
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let rect = ui.available_rect_before_wrap();
                view_rect = rect;
                let inter = match (&template, sub) {
                    (Some((kind, _, _)), _) => Interaction::Op {
                        kind: target_kind.as_ref().unwrap_or(kind),
                        members: &members,
                        color: target.map_or(sub.group().color(), op_color),
                    },
                    (None, Sub::Move) => Interaction::Move,
                    (None, Sub::ZeroPick) => Interaction::PickPoint,
                    (None, Sub::Corners) => Interaction::PickContour,
                    (None, Sub::Measure) => Interaction::Measure { a: self.measure.0, b: self.measure.1 },
                    (None, Sub::Text) => Interaction::PlaceText { preview: &self.text_tool.preview },
                    _ => Interaction::Select,
                };
                if self.mode == ViewMode::Model {
                    self.view_model.ui(ui, rect, frame, &self.doc, None, ViewKind::Model);
                    // klik w widok (bez przeciągania): jak klik obok w 2D — zamyka ustawienia operacji
                    if std::mem::take(&mut self.view_model.clicked) {
                        events.push(ViewEvent::Empty);
                    }
                } else {
                    events = self.view2d.ui(
                        ui,
                        rect,
                        &mut self.doc,
                        &tool_d,
                        inter,
                        work_area,
                        frame.wgpu_render_state(),
                    );
                }
            });
            self.handle_view_events(events, &ctx);
            if self.param_edit.is_some() {
                self.param_edit_panel(&ctx, view_rect);
            } else {
                self.tool_options(&ctx, view_rect);
            }
            // kliknięcia w widoku 2D mogły zmienić krzywe operacji
            self.ensure_generated();
        }

        let used: Vec<u32> = self.doc.ops.iter().map(|o| o.tool_id).collect();
        let holder = self.machines.active().and_then(|m| m.holder_size().map(|(d, h)| (m.holder.label(), d, h)));
        if self.tools_window.show(&ctx, &mut self.tools, &used, holder) {
            self.save_tools();
            self.doc.ops_dirty = true;
        }
        let part = self.doc.stock_box().map(|b| (b.size().x, b.size().y));
        if self.machines_window.show(&ctx, &mut self.machines, part) {
            self.save_machines();
            self.doc.ops_dirty = true;
        }
        self.gcode_window(&ctx);
        self.automation_window(&ctx);
        self.about_window(&ctx);
        self.shortcuts_window(&ctx);
        self.settings_window(&ctx);
        if std::mem::take(&mut self.control.open_macros) {
            self.macros_window.open = true;
        }
        let id = self.machine().id;
        if let Some(m) = self.machines.machines.iter_mut().find(|m| m.id == id) {
            if self.macros_window.show(&ctx, m) {
                self.save_machines();
            }
        }

        // zakończona edycja (mysz puszczona, żadne pole nie jest edytowane) = krok historii
        let settled = !ctx.input(|i| i.pointer.any_down()) && !ctx.egui_wants_keyboard_input();
        self.history.track(&mut self.doc, settled);

        for (title, msg, color) in [(tr!("Błąd"), &mut self.error, Color32::LIGHT_RED), (tr!("Informacja"), &mut self.info, Color32::LIGHT_GREEN)] {
            if let Some(text) = msg.clone() {
                egui::Window::new(title)
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_TOP, [0.0, 60.0])
                    .show(&ctx, |ui| {
                        ui.label(RichText::new(text).color(color));
                        if ui.button("OK").clicked() {
                            *msg = None;
                        }
                    });
            }
        }
    }
}

/// Znaczek w prawym górnym rogu ikony kroku historii.
fn draw_badge(painter: &egui::Painter, rect: egui::Rect, badge: crate::history::Badge) {
    use crate::history::Badge;
    let c = egui::pos2(rect.right() - 7.0, rect.top() + 7.0);
    let color = match badge {
        Badge::None => return,
        Badge::Add | Badge::On => Color32::from_rgb(60, 170, 90),
        Badge::Remove => Color32::from_rgb(210, 70, 60),
        Badge::Off => Color32::from_gray(110),
        Badge::Edit => Color32::from_rgb(220, 160, 50),
        Badge::Curves | Badge::Order => Color32::from_rgb(61, 127, 224),
    };
    painter.circle(c, 5.5, color, egui::Stroke::new(1.0, Color32::from_rgb(17, 19, 22)));
    let w = egui::Stroke::new(1.5, Color32::WHITE);
    let d = 2.8;
    match badge {
        Badge::Add => {
            painter.line_segment([c - egui::vec2(d, 0.0), c + egui::vec2(d, 0.0)], w);
            painter.line_segment([c - egui::vec2(0.0, d), c + egui::vec2(0.0, d)], w);
        }
        Badge::Remove => {
            painter.line_segment([c - egui::vec2(d, 0.0), c + egui::vec2(d, 0.0)], w);
        }
        Badge::Off => {
            painter.line_segment([c + egui::vec2(-d * 0.8, d * 0.8), c + egui::vec2(d * 0.8, -d * 0.8)], w);
        }
        Badge::Edit => {
            painter.circle_filled(c, 1.6, Color32::WHITE);
        }
        Badge::Curves => {
            painter.line_segment([c + egui::vec2(-d, d * 0.6), c + egui::vec2(0.0, -d * 0.6)], w);
            painter.line_segment([c + egui::vec2(0.0, -d * 0.6), c + egui::vec2(d, d * 0.6)], w);
        }
        Badge::Order => {
            painter.line_segment([c - egui::vec2(0.0, d), c + egui::vec2(0.0, d)], w);
            painter.line_segment([c - egui::vec2(0.0, d), c + egui::vec2(-1.8, -1.0)], w);
            painter.line_segment([c - egui::vec2(0.0, d), c + egui::vec2(1.8, -1.0)], w);
        }
        Badge::On => {
            painter.line_segment([c + egui::vec2(-d, 0.0), c + egui::vec2(-0.6, d * 0.8)], w);
            painter.line_segment([c + egui::vec2(-0.6, d * 0.8), c + egui::vec2(d, -d * 0.8)], w);
        }
        Badge::None => {}
    }
}

/// Krótki katalog do listy „Ostatnio otwierane”: `~` zamiast katalogu domowego, najwyżej dwa ostatnie człony.
fn short_dir(dir: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    let d = if !home.is_empty() && dir.starts_with(&home) { format!("~{}", &dir[home.len()..]) } else { dir.to_string() };
    let parts: Vec<&str> = d.split('/').filter(|x| !x.is_empty()).collect();
    if parts.len() > 2 { format!("…/{}", parts[parts.len() - 2..].join("/")) } else { d }
}

/// Co zrobić po pytaniu o niezapisane zmiany.
#[derive(Clone, Debug)]
enum AfterSave {
    New,
    /// Otwórz plik (`None` — najpierw okno wyboru pliku).
    Open(Option<PathBuf>),
    Quit,
}
