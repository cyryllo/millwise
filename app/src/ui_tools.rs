//! Okno biblioteki narzędzi: lista, wizualny wybór rodzaju freza, rysunek z wymiarami,
//! parametry skrawania dla materiałów.

use cam_i18n::tr;
use crate::icons;
use cam_ops::{CutPreset, FluteDir, Tool, ToolKind, ToolLibrary};
use eframe::egui::{self, Color32, Pos2, Rect, RichText, Stroke, StrokeKind};

const ACCENT: Color32 = Color32::from_rgb(61, 127, 224);
const DIM_D: Color32 = Color32::from_rgb(90, 220, 120);
const DIM_L: Color32 = Color32::from_rgb(240, 180, 80);
const DIM_W: Color32 = Color32::from_rgb(110, 190, 255);
const DIM_T: Color32 = Color32::from_rgb(200, 160, 255);

/// Oprawka aktywnej maszyny do rysunku freza: nazwa, średnica i wysokość nakrętki [mm].
pub type HolderView = Option<(&'static str, f64, f64)>;

#[derive(Default)]
pub struct ToolsWindow {
    pub open: bool,
    selected: Option<u32>,
    /// Edytowany zestaw parametrów: None = domyślne, Some(i) = presets[i].
    preset: Option<usize>,
    /// Komunikat po dodaniu zestawu podstawowego.
    note: Option<String>,
}

fn kind_options() -> [ToolKind; 7] {
    [
        ToolKind::FlatEnd,
        ToolKind::BallEnd,
        ToolKind::BullNose { corner_radius: 1.0 },
        ToolKind::VBit { angle: 90.0, tip_diameter: 0.0 },
        ToolKind::Engraver { angle: 30.0, tip_diameter: 0.2 },
        ToolKind::TaperedBall { angle: 20.0, tip_diameter: 0.5 },
        ToolKind::Drill { point_angle: 118.0 },
    ]
}

fn kind_short(k: &ToolKind) -> &'static str {
    match k {
        ToolKind::FlatEnd => tr!("Płaski"),
        ToolKind::BallEnd => tr!("Kulowy"),
        ToolKind::BullNose { .. } => tr!("Z promieniem"),
        ToolKind::VBit { .. } => tr!("V (fazowanie)"),
        ToolKind::Engraver { .. } => tr!("Grawerski"),
        ToolKind::TaperedBall { .. } => tr!("Kulowy stożkowy"),
        ToolKind::Drill { .. } => tr!("Wiertło"),
    }
}

fn same_kind(a: &ToolKind, b: &ToolKind) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
}

impl ToolsWindow {
    /// Otwiera okno z wybranym narzędziem o numerze T (dla programisty / zrzutów ekranu).
    pub fn open_number(&mut self, lib: &ToolLibrary, number: u32) {
        self.open = true;
        self.selected = lib.tools.iter().find(|t| t.number == number).map(|t| t.id);
        self.preset = None;
    }

    /// Zwraca true, jeśli biblioteka została zmieniona.
    pub fn show(&mut self, ctx: &egui::Context, lib: &mut ToolLibrary, used: &[u32], holder: HolderView) -> bool {
        if !self.open {
            return false;
        }
        if self.selected.is_none_or(|id| lib.get(id).is_none()) {
            self.selected = lib.tools.first().map(|t| t.id);
            self.preset = None;
        }
        let mut changed = false;
        let mut open = self.open;
        egui::Window::new(tr!("Biblioteka narzędzi"))
            .open(&mut open)
            .default_size([1120.0, 680.0])
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button(RichText::new(tr!("+ Nowy")).strong()).clicked() {
                        let t = Tool { number: lib.next_number(), name: tr!("Nowy frez").into(), ..Default::default() };
                        self.selected = Some(lib.add(t));
                        self.preset = None;
                        changed = true;
                    }
                    if let Some(id) = self.selected {
                        if ui.button(tr!("Duplikuj")).clicked() {
                            if let Some(t) = lib.get(id).cloned() {
                                let t = Tool { number: lib.next_number(), name: tr!("{} (kopia)", t.name), ..t };
                                self.selected = Some(lib.add(t));
                                changed = true;
                            }
                        }
                        let in_use = used.contains(&id);
                        if ui
                            .add_enabled(!in_use, egui::Button::new(tr!("Usuń")))
                            .on_disabled_hover_text(tr!("Narzędzie jest używane przez operację"))
                            .clicked()
                        {
                            lib.remove(id);
                            self.selected = lib.tools.first().map(|t| t.id);
                            self.preset = None;
                            changed = true;
                        }
                    }
                    if ui
                        .button(tr!("Dodaj zestaw podstawowy"))
                        .on_hover_text(tr!("Frezy płaskie, kulowe, V i wiertła 3 / 4 / 6 mm — tylko te, których brakuje w bibliotece"))
                        .clicked()
                    {
                        let n = lib.add_missing_defaults();
                        self.note = Some(if n == 0 { tr!("Zestaw podstawowy jest już w bibliotece").to_string() } else { tr!("Dodano narzędzi: {}", n) });
                        changed |= n > 0;
                    }
                    if let Some(note) = &self.note {
                        ui.label(RichText::new(note).color(Color32::from_rgb(120, 200, 140)));
                    }
                    if let Some(p) = crate::storage::tools_path() {
                        ui.label(RichText::new(tr!("{} · wspólna dla wszystkich projektów", p.display())).small().weak());
                    }
                });
                ui.separator();

                ui.horizontal_top(|ui| {
                    // --- lista ---
                    ui.vertical(|ui| {
                        ui.set_width(250.0);
                        egui::ScrollArea::vertical().id_salt("tool_list").max_height(ui.available_height()).show(ui, |ui| {
                            // pogrupowane według rodzaju, w grupie od najmniejszej średnicy (jak listy wyboru)
                            let mut group = None;
                            for t in crate::ui_ops::sorted_tools(lib, |_| true) {
                                let g = crate::ui_ops::kind_rank(&t.kind);
                                if group != Some(g) {
                                    ui.add_space(if group.is_some() { 8.0 } else { 2.0 });
                                    ui.label(RichText::new(t.kind.label().to_uppercase()).small().strong().color(Color32::from_gray(160)));
                                    group = Some(g);
                                }
                                if tool_row(ui, t, self.selected == Some(t.id)).clicked() {
                                    self.selected = Some(t.id);
                                    self.preset = None;
                                }
                            }
                        });
                    });
                    ui.separator();
                    let Some(t) = self.selected.and_then(|id| lib.get_mut(id)) else {
                        ui.label(tr!("Wybierz narzędzie z listy."));
                        return;
                    };
                    // --- rodzaj + rysunek ---
                    ui.vertical(|ui| {
                        ui.set_width(370.0);
                        ui.strong(tr!("Rodzaj freza"));
                        egui::Grid::new("kinds").spacing([8.0, 8.0]).show(ui, |ui| {
                            for (n, k) in kind_options().into_iter().enumerate() {
                                let active = same_kind(&k, &t.kind);
                                if kind_button(ui, &k, active).clicked() && !active {
                                    t.kind = k;
                                    changed = true;
                                }
                                if n % 3 == 2 {
                                    ui.end_row();
                                }
                            }
                        });
                        ui.add_space(8.0);
                        big_drawing(ui, t, holder);
                    });
                    ui.separator();
                    // --- parametry ---
                    ui.vertical(|ui| {
                        egui::ScrollArea::vertical().id_salt("tool_params").show(ui, |ui| {
                            changed |= params(ui, t, &mut self.preset);
                        });
                    });
                });
            });
        self.open = open;
        changed
    }
}

fn tool_row(ui: &mut egui::Ui, t: &Tool, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 54.0), egui::Sense::click());
    let bg = if active {
        Color32::from_rgb(31, 51, 80)
    } else if resp.hovered() {
        Color32::from_rgb(40, 44, 50)
    } else {
        Color32::TRANSPARENT
    };
    let p = ui.painter();
    p.rect(rect, 6.0, bg, Stroke::new(1.0, if active { ACCENT } else { Color32::TRANSPARENT }), StrokeKind::Inside);
    let ir = Rect::from_min_size(rect.min + egui::vec2(6.0, 4.0), egui::vec2(22.0, 46.0));
    p.rect_filled(ir, 3.0, Color32::from_rgb(27, 29, 33));
    icons::draw_tool(p, ir.shrink(2.0), &t.kind);
    p.text(
        Pos2::new(ir.right() + 10.0, rect.top() + 9.0),
        egui::Align2::LEFT_TOP,
        format!("T{} · {}", t.number, t.name),
        egui::FontId::proportional(13.0),
        Color32::from_gray(232),
    );
    p.text(
        Pos2::new(ir.right() + 10.0, rect.top() + 29.0),
        egui::Align2::LEFT_TOP,
        format!("Ø {} mm · {}", trim(t.diameter), kind_short(&t.kind)),
        egui::FontId::proportional(12.0),
        Color32::from_gray(155),
    );
    resp
}

fn kind_button(ui: &mut egui::Ui, k: &ToolKind, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(114.0, 124.0), egui::Sense::click());
    let bg = if active {
        Color32::from_rgb(31, 51, 80)
    } else if resp.hovered() {
        Color32::from_rgb(45, 49, 56)
    } else {
        Color32::from_rgb(39, 42, 48)
    };
    let stroke = Stroke::new(if active { 1.5 } else { 1.0 }, if active { ACCENT } else { Color32::from_rgb(52, 57, 64) });
    let p = ui.painter();
    p.rect(rect, 8.0, bg, stroke, StrokeKind::Inside);
    let ir = Rect::from_center_size(Pos2::new(rect.center().x, rect.top() + 50.0), egui::vec2(38.0, 88.0));
    icons::draw_tool(p, ir, k);
    p.text(
        Pos2::new(rect.center().x, rect.bottom() - 8.0),
        egui::Align2::CENTER_BOTTOM,
        kind_short(k),
        egui::FontId::proportional(12.0),
        if active { Color32::WHITE } else { Color32::from_gray(200) },
    );
    resp
}

/// Duży rysunek freza z wymiarami Ø i długości ostrzy.
fn big_drawing(ui: &mut egui::Ui, t: &Tool, holder: HolderView) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 300.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect(rect, 8.0, Color32::from_rgb(27, 29, 33), Stroke::new(1.0, Color32::from_rgb(44, 48, 54)), StrokeKind::Inside);
    // z oprawką: frez trochę niżej i mniejszy, nad nim nakrętka
    let holder = holder.filter(|_| t.stickout > 0.0);
    let draw_rect = match holder {
        Some(_) => Rect::from_center_size(rect.center() + egui::vec2(-10.0, 6.0), egui::vec2(100.0, 226.0)),
        None => Rect::from_center_size(rect.center() - egui::vec2(10.0, 12.0), egui::vec2(100.0, 250.0)),
    };
    let (cut, whole) = icons::draw_tool(p, draw_rect, &t.kind);
    // długość całkowita: od czubka do końca chwytu, po prawej za wymiarem ostrzy
    if t.total_length > 0.0 {
        let x = cut.right() + 62.0;
        let st = Stroke::new(1.2, DIM_T);
        p.line_segment([Pos2::new(x, whole.top()), Pos2::new(x, whole.bottom())], st);
        p.line_segment([Pos2::new(x - 5.0, whole.top()), Pos2::new(x + 5.0, whole.top())], st);
        p.line_segment([Pos2::new(x - 5.0, whole.bottom()), Pos2::new(x + 5.0, whole.bottom())], st);
        p.text(Pos2::new(x + 8.0, whole.center().y + 26.0), egui::Align2::LEFT_CENTER, format!("Lc {}", trim(t.total_length)), egui::FontId::proportional(13.0), DIM_T);
    }
    if let Some((name, d, _)) = holder {
        // nakrętka na chwycie (rysunek poglądowy, nie w skali): szerokość według Ø nakrętki do Ø freza
        let w = (cut.width() * (d / t.diameter.max(0.1)) as f32).clamp(cut.width() + 14.0, 120.0);
        let bottom = whole.top() + whole.height() * 0.22;
        let nut = Rect::from_min_max(Pos2::new(whole.center().x - w * 0.5, bottom - 32.0), Pos2::new(whole.center().x + w * 0.5, bottom));
        let body = Rect::from_min_max(Pos2::new(nut.left() + w * 0.12, rect.top() + 8.0), Pos2::new(nut.right() - w * 0.12, nut.top()));
        p.rect_filled(body, 2.0, Color32::from_rgb(70, 75, 82));
        p.rect(nut, 4.0, Color32::from_rgb(105, 111, 120), Stroke::new(1.0, Color32::from_rgb(150, 156, 165)), StrokeKind::Inside);
        p.text(Pos2::new(nut.left() - 8.0, nut.center().y - 4.0), egui::Align2::RIGHT_CENTER, format!("{name} Ø{}", trim(d)), egui::FontId::proportional(12.0), Color32::from_gray(200));
        // W: od dołu nakrętki do czubka
        let x = nut.left().min(cut.left()) - 16.0;
        let st = Stroke::new(1.2, DIM_W);
        p.line_segment([Pos2::new(x, nut.bottom()), Pos2::new(x, whole.bottom())], st);
        p.line_segment([Pos2::new(x - 5.0, nut.bottom()), Pos2::new(x + 5.0, nut.bottom())], st);
        p.line_segment([Pos2::new(x - 5.0, whole.bottom()), Pos2::new(x + 5.0, whole.bottom())], st);
        p.text(Pos2::new(x - 7.0, (nut.bottom() + whole.bottom()) * 0.5), egui::Align2::RIGHT_CENTER, format!("W {}", trim(t.stickout)), egui::FontId::proportional(13.0), DIM_W);
    }
    // Ø
    let y = whole.bottom() + 10.0;
    let st = Stroke::new(1.2, DIM_D);
    p.line_segment([Pos2::new(cut.left(), y), Pos2::new(cut.right(), y)], st);
    p.line_segment([Pos2::new(cut.left(), y - 5.0), Pos2::new(cut.left(), y + 5.0)], st);
    p.line_segment([Pos2::new(cut.right(), y - 5.0), Pos2::new(cut.right(), y + 5.0)], st);
    p.text(Pos2::new(cut.center().x, y + 7.0), egui::Align2::CENTER_TOP, format!("Ø {}", trim(t.diameter)), egui::FontId::proportional(13.0), DIM_D);
    // L
    let x = cut.right() + 22.0;
    let st = Stroke::new(1.2, DIM_L);
    p.line_segment([Pos2::new(x, cut.top()), Pos2::new(x, cut.bottom())], st);
    p.line_segment([Pos2::new(x - 5.0, cut.top()), Pos2::new(x + 5.0, cut.top())], st);
    p.line_segment([Pos2::new(x - 5.0, cut.bottom()), Pos2::new(x + 5.0, cut.bottom())], st);
    p.text(Pos2::new(x + 8.0, cut.center().y), egui::Align2::LEFT_CENTER, format!("L {}", trim(t.flute_length)), egui::FontId::proportional(13.0), DIM_L);
    // kąt / promień
    let extra = match t.kind {
        ToolKind::VBit { angle, .. } | ToolKind::Engraver { angle, .. } => Some(format!("{}°", trim(angle))),
        ToolKind::TaperedBall { angle, tip_diameter } => Some(format!("{}° · R {}", trim(angle), trim(tip_diameter * 0.5))),
        ToolKind::Drill { point_angle } => Some(format!("{}°", trim(point_angle))),
        ToolKind::BullNose { corner_radius } => Some(format!("R {}", trim(corner_radius))),
        _ => None,
    };
    if let Some(e) = extra {
        p.text(Pos2::new(cut.left() - 12.0, cut.bottom() - 10.0), egui::Align2::RIGHT_CENTER, e, egui::FontId::proportional(13.0), Color32::from_rgb(127, 176, 255));
    }
}

fn row(ui: &mut egui::Ui, label: &str, v: &mut f64, range: std::ops::RangeInclusive<f64>, speed: f64, suffix: &str, color: Option<Color32>) -> bool {
    match color {
        Some(c) => ui.label(RichText::new(label).color(c)),
        None => ui.label(label),
    };
    let c = ui.add(egui::DragValue::new(v).range(range).speed(speed).suffix(suffix).max_decimals(3)).changed();
    ui.end_row();
    c
}

fn params(ui: &mut egui::Ui, t: &mut Tool, preset: &mut Option<usize>) -> bool {
    let mut changed = false;
    egui::Grid::new("tool_general").num_columns(2).spacing([10.0, 5.0]).show(ui, |ui| {
        ui.label(tr!("Numer (T)"));
        let mut n = t.number as f64;
        if ui.add(egui::DragValue::new(&mut n).range(0.0..=999.0).speed(0.1).max_decimals(0)).changed() {
            t.number = n as u32;
            changed = true;
        }
        ui.end_row();
        ui.label(tr!("Nazwa"));
        changed |= ui.add(egui::TextEdit::singleline(&mut t.name).desired_width(240.0)).changed();
        ui.end_row();
    });

    ui.add_space(6.0);
    ui.strong(tr!("Geometria"));
    egui::Grid::new("tool_geom").num_columns(2).spacing([10.0, 5.0]).show(ui, |ui| {
        changed |= row(ui, tr!("Średnica"), &mut t.diameter, 0.01..=200.0, 0.01, " mm", Some(DIM_D));
        changed |= row(ui, tr!("Długość ostrzy"), &mut t.flute_length, 0.1..=300.0, 0.1, " mm", Some(DIM_L));
        changed |= row(ui, tr!("Średnica chwytu"), &mut t.shank_diameter, 0.1..=100.0, 0.01, " mm", None);
        changed |= row(ui, tr!("Długość całkowita"), &mut t.total_length, 0.0..=500.0, 0.5, " mm", Some(DIM_T));
        changed |= row(ui, tr!("Wysięg z oprawki"), &mut t.stickout, 0.0..=300.0, 0.5, " mm", Some(DIM_W));
        ui.label(tr!("Liczba ostrzy"));
        let mut f = t.flutes as f64;
        if ui.add(egui::DragValue::new(&mut f).range(1.0..=12.0).speed(0.05).max_decimals(0)).changed() {
            t.flutes = f as u32;
            changed = true;
        }
        ui.end_row();
        match &mut t.kind {
            ToolKind::BullNose { corner_radius } => {
                changed |= row(ui, tr!("Promień naroża"), corner_radius, 0.0..=50.0, 0.05, " mm", None);
            }
            ToolKind::VBit { angle, tip_diameter } | ToolKind::Engraver { angle, tip_diameter } => {
                changed |= row(ui, tr!("Kąt"), angle, 5.0..=170.0, 0.5, "°", None);
                changed |= row(ui, tr!("Średnica czubka"), tip_diameter, 0.0..=10.0, 0.01, " mm", None);
            }
            ToolKind::TaperedBall { angle, tip_diameter } => {
                changed |= row(ui, tr!("Kąt stożka"), angle, 1.0..=120.0, 0.5, "°", None);
                changed |= row(ui, tr!("Średnica kulki"), tip_diameter, 0.05..=20.0, 0.01, " mm", None);
            }
            ToolKind::Drill { point_angle } => {
                changed |= row(ui, tr!("Kąt wierzchołkowy"), point_angle, 60.0..=180.0, 0.5, "°", None);
            }
            _ => {}
        }
        if matches!(t.kind, ToolKind::FlatEnd | ToolKind::BallEnd | ToolKind::BullNose { .. }) {
            ui.label(tr!("Kierunek spirali"));
            ui.horizontal(|ui| {
                for d in [FluteDir::Upcut, FluteDir::Downcut, FluteDir::Compression] {
                    changed |= ui.selectable_value(&mut t.flute_dir, d, d.label()).changed();
                }
            });
            ui.end_row();
        }
    });
    ui.label(RichText::new(tr!("Długość całkowita: cały frez, od czubka do końca chwytu (0 = nie podano). Wysięg: ile frez wystaje z nakrętki po założeniu — zmierz od dołu nakrętki do czubka; każdy frez ma swój. 0 = nie sprawdzaj, czy nakrętka uderzy w materiał.")).small().weak());
    let warn = |ui: &mut egui::Ui, text: String| {
        ui.label(RichText::new(text).small().color(DIM_L));
    };
    if t.total_length > 0.0 && t.flute_length > t.total_length {
        warn(ui, tr!("Ostrza ({} mm) dłuższe niż cały frez ({} mm).", trim(t.flute_length), trim(t.total_length)));
    }
    if t.stickout > 0.0 && t.stickout < t.flute_length {
        warn(ui, tr!("Wysięg krótszy niż ostrza ({} mm) — frez tnie najwyżej na {} mm.", trim(t.flute_length), trim(t.stickout)));
    }
    if let Some(max) = t.max_stickout() {
        if t.stickout > max + 1e-6 {
            warn(ui, tr!("Przy wysięgu {} mm w tulejce zostaje tylko {} mm chwytu — powinno być co najmniej {} mm (najwyżej ok. {} mm wysięgu).",
                trim(t.stickout), trim((t.total_length - t.stickout).max(0.0)), trim(t.min_grip()), trim(max)));
        } else {
            ui.label(RichText::new(tr!("Ten frez wysuniesz najwyżej na ok. {} mm (w tulejce zostaje {} mm chwytu).", trim(max), trim(t.min_grip()))).small().weak());
        }
    }

    ui.add_space(8.0);
    ui.strong(tr!("Parametry skrawania dla materiału"));
    if preset.is_some_and(|k| k >= t.presets.len()) {
        *preset = None;
    }
    ui.horizontal_wrapped(|ui| {
        if ui.selectable_label(preset.is_none(), tr!("Domyślne")).clicked() {
            *preset = None;
        }
        for (k, p) in t.presets.iter().enumerate() {
            if ui.selectable_label(*preset == Some(k), cam_i18n::tr_dyn(&p.material)).clicked() {
                *preset = Some(k);
            }
        }
        if t.presets.is_empty()
            && ui
                .button(tr!("Typowe materiały"))
                .on_hover_text(tr!("Utwórz zestawy Drewno / MDF / Aluminium / Plexi wyliczone z parametrów domyślnych — sprawdź je przed użyciem"))
                .clicked()
        {
            *t = t.clone().with_material_presets();
            changed = true;
        }
        if ui.button(tr!("+ materiał")).clicked() {
            let mut p = t.base_preset();
            p.material = tr!("Materiał {}", t.presets.len() + 1);
            t.presets.push(p);
            *preset = Some(t.presets.len() - 1);
            changed = true;
        }
    });

    let (d, flutes) = (t.diameter, t.flutes);
    let mut remove = false;
    let p: &mut CutPreset;
    let mut base_tmp;
    let editing_base = preset.is_none();
    if let Some(k) = *preset {
        p = &mut t.presets[k];
        ui.horizontal(|ui| {
            ui.label(tr!("Nazwa materiału"));
            changed |= ui.add(egui::TextEdit::singleline(&mut p.material).desired_width(160.0)).changed();
            if ui.small_button(tr!("Usuń zestaw")).clicked() {
                remove = true;
            }
        });
    } else {
        base_tmp = t.base_preset();
        p = &mut base_tmp;
    }
    let mut edited = false;
    egui::Grid::new("tool_cut").num_columns(2).spacing([10.0, 5.0]).show(ui, |ui| {
        edited |= row(ui, tr!("Obroty"), &mut p.rpm, 0.0..=100000.0, 100.0, tr!(" obr/min"), None);
        edited |= row(ui, tr!("Posuw (XY)"), &mut p.feed, 1.0..=50000.0, 10.0, " mm/min", None);
        edited |= row(ui, tr!("Posuw wgłębny (Z)"), &mut p.plunge_feed, 1.0..=50000.0, 5.0, " mm/min", None);
        edited |= row(ui, tr!("Krok w dół"), &mut p.step_down, 0.01..=100.0, 0.05, " mm", None);
        let mut pct = p.stepover * 100.0;
        ui.label(tr!("Stepover"));
        if ui.add(egui::DragValue::new(&mut pct).range(1.0..=100.0).speed(0.5).suffix(" % Ø")).changed() {
            p.stepover = pct / 100.0;
            edited = true;
        }
        ui.end_row();
    });
    let fz = if flutes > 0 && p.rpm > 0.0 { p.feed / (p.rpm * flutes as f64) } else { 0.0 };
    let vc = std::f64::consts::PI * d * p.rpm / 1000.0;
    ui.horizontal(|ui| {
        stat(ui, tr!("Posuw na ząb (fz)"), format!("{fz:.3} mm"));
        stat(ui, tr!("Prędkość skrawania (Vc)"), format!("{vc:.0} m/min"));
    });
    if editing_base && edited {
        let b = p.clone();
        t.rpm = b.rpm;
        t.feed = b.feed;
        t.plunge_feed = b.plunge_feed;
        t.step_down = b.step_down;
        t.stepover = b.stepover;
    }
    changed |= edited;
    if remove {
        if let Some(k) = preset.take() {
            t.presets.remove(k);
            changed = true;
        }
    }

    ui.add_space(8.0);
    ui.label(tr!("Notatki"));
    changed |= ui.add(egui::TextEdit::multiline(&mut t.notes).desired_rows(3).desired_width(f32::INFINITY)).changed();
    changed
}

fn stat(ui: &mut egui::Ui, label: &str, value: String) {
    egui::Frame::new().fill(Color32::from_rgb(27, 29, 33)).corner_radius(6.0).inner_margin(8.0).show(ui, |ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(label).small().weak());
            ui.label(RichText::new(value).monospace().size(15.0));
        });
    });
}

fn trim(v: f64) -> String {
    let t = format!("{v:.3}");
    t.trim_end_matches('0').trim_end_matches('.').to_string()
}
