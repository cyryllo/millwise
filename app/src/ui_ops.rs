//! Panel operacji: frez dla nowych operacji, lista operacji, edytor parametrów, eksport G-code.

use cam_i18n::tr;
use crate::doc::Document;
use crate::icons;
use crate::toolbar::Sub;
use crate::ui_kit::{self, big_num, num};
use crate::view2d::op_color;
use cam_ops::{Direction, EngraveSide, Entry, OpKind, PocketStrategy, ProfileSide, Tabs, ToolKind, ToolLibrary};
use eframe::egui::{self, Color32, RichText};

#[derive(Default, PartialEq)]
pub enum OpsAction {
    #[default]
    None,
    PreviewGcode,
    ExportGcode,
    /// Przejście do symulacji obróbki.
    Simulate,
    /// Obróbka na maszynie: zakładka Sterowanie z programem z projektu.
    Machine,
    /// Okno automatyzacji.
    Automation,
    /// Włącz dodawanie/usuwanie krzywych do operacji `i`.
    EditCurves(usize),
    /// Operacja usunięta / zmieniona kolejność — zakończ tryb dodawania.
    StopPicking,
}

/// Stan panelu operacji.
#[derive(Default)]
pub struct OpsUi {
    /// Frez wybrany dla nowych operacji.
    pub palette_tool: Option<u32>,
}

/// Kolejność grup frezów na listach: płaskie, kulowe, kulowe stożkowe, z promieniem, V, grawerskie, wiertła.
pub(crate) fn kind_rank(k: &cam_ops::ToolKind) -> u8 {
    use cam_ops::ToolKind::*;
    match k {
        FlatEnd => 0,
        BallEnd => 1,
        TaperedBall { .. } => 2,
        BullNose { .. } => 3,
        VBit { .. } => 4,
        Engraver { .. } => 5,
        Drill { .. } => 6,
    }
}

/// Frezy w kolejności list: według rodzaju, w rodzaju od najmniejszej średnicy, potem numer.
pub(crate) fn sorted_tools(lib: &ToolLibrary, show: impl Fn(&cam_ops::Tool) -> bool) -> Vec<&cam_ops::Tool> {
    let mut tools: Vec<&cam_ops::Tool> = lib.tools.iter().filter(|t| show(t)).collect();
    tools.sort_by(|a, b| {
        kind_rank(&a.kind)
            .cmp(&kind_rank(&b.kind))
            .then(a.diameter.partial_cmp(&b.diameter).unwrap_or(std::cmp::Ordering::Equal))
            .then(a.number.cmp(&b.number))
    });
    tools
}

/// Lista frezów do rozwijanego wyboru: pogrupowana według rodzaju (z nagłówkiem grupy),
/// w grupie od najmniejszej średnicy. Zwraca kliknięte narzędzie.
pub fn tool_menu(ui: &mut egui::Ui, lib: &ToolLibrary, selected: Option<u32>, show: impl Fn(&cam_ops::Tool) -> bool) -> Option<u32> {
    let tools = sorted_tools(lib, show);
    let mut clicked = None;
    let mut group = None;
    for t in tools {
        let g = kind_rank(&t.kind);
        if group != Some(g) {
            if group.is_some() {
                ui.separator();
            }
            ui.label(RichText::new(t.kind.label().to_uppercase()).small().strong().color(ui_kit::LABEL));
            group = Some(g);
        }
        if ui.selectable_label(selected == Some(t.id), t.display_name()).clicked() {
            clicked = Some(t.id);
        }
    }
    clicked
}

pub fn fmt_time(minutes: f64) -> String {
    let s = (minutes * 60.0).round() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// `picking` — indeks operacji w trybie dodawania krzywych.
pub fn ops_panel(
    ui: &mut egui::Ui,
    doc: &mut Document,
    lib: &ToolLibrary,
    state: &mut OpsUi,
    picking: Option<usize>,
    machine_label: &str,
    machining: bool,
) -> OpsAction {
    let mut action = OpsAction::None;
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.heading(tr!("Operacje"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if !doc.ops.is_empty() {
                ui.label(RichText::new(tr!("czas ≈ {}", fmt_time(doc.total_minutes()))).weak());
            }
        });
    });

    // --- frez dla nowych operacji ---
    if state.palette_tool.is_none_or(|id| lib.get(id).is_none()) {
        state.palette_tool = lib.tools.iter().find(|t| t.kind == ToolKind::FlatEnd).or(lib.tools.first()).map(|t| t.id);
    }
    egui::Frame::new()
        .fill(Color32::from_rgb(39, 42, 48))
        .stroke(egui::Stroke::new(1.0, Color32::from_rgb(52, 57, 64)))
        .corner_radius(8.0)
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(28.0, 68.0), egui::Sense::hover());
                ui.painter().rect_filled(r, 4.0, Color32::from_rgb(29, 32, 36));
                if let Some(t) = state.palette_tool.and_then(|id| lib.get(id)) {
                    icons::draw_tool(ui.painter(), r.shrink(3.0), &t.kind);
                }
                ui.vertical(|ui| {
                    ui.label(RichText::new(tr!("Frez dla nowych operacji")).small().weak());
                    let current = state
                        .palette_tool
                        .and_then(|id| lib.get(id))
                        .map(|t| t.display_name())
                        .unwrap_or_else(|| tr!("— brak —").into());
                    egui::ComboBox::from_id_salt("palette_tool")
                        .width(ui.available_width() - 4.0)
                        .selected_text(current)
                        .show_ui(ui, |ui| {
                            if let Some(id) = tool_menu(ui, lib, state.palette_tool, |_| true) {
                                state.palette_tool = Some(id);
                            }
                        });
                    if let Some(t) = state.palette_tool.and_then(|id| lib.get(id)) {
                        let c = t.cutting_for(&doc.stock.material);
                        ui.label(
                            RichText::new(tr!("{} · {} ostrza · {} obr/min · {} mm/min",
                                t.kind.label(),
                                t.flutes,
                                c.rpm,
                                c.feed
                            ))
                            .small()
                            .weak(),
                        );
                    }
                });
            });
        });
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr!("Wybierz operację po lewej i klikaj krzywe.")).small().weak());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .small_button(tr!("Automatyzacja…"))
                .on_hover_text(tr!("Operacje dla krzywych bez operacji (według warstw), uszka, mostki, kolejność"))
                .clicked()
            {
                action = OpsAction::Automation;
            }
        });
    });

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui_kit::title(ui, tr!("Kolejność obróbki"));
        if doc.ops.len() > 1 {
            ui.add(egui::Label::new(RichText::new(tr!("przeciągnij, aby zmienić")).small().color(ui_kit::LABEL)).wrap());
        }
    });
    if doc.ops.is_empty() {
        ui.label(RichText::new(tr!("Brak operacji.")).weak());
    }

    // --- lista: nazwa operacji na górze, krótko narzędzie i głębokość pod spodem ---
    let mut select: Option<usize> = None;
    let mut changed = false;
    let mut reorder: Option<(usize, usize)> = None;
    // wysokość listy: cała, jeśli jest miejsce; przewijanie dopiero, gdy się nie mieści
    // (z zaznaczoną operacją zostaje miejsce na jej ustawienia)
    let bottom_reserve = if machining { 162.0 } else { 118.0 };
    let below_list = bottom_reserve + 64.0;
    let editor_min = if doc.selected_op.is_some() { 320.0 } else { 0.0 };
    let list_max = (ui.available_height() - below_list - editor_min).max(190.0);
    egui::ScrollArea::vertical().id_salt("ops_list").max_height(list_max).auto_shrink([false, true]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        for i in 0..doc.ops.len() {
            ui.horizontal(|ui| {
                changed |= ui.checkbox(&mut doc.ops[i].enabled, "").on_hover_text(tr!("Włącz / wyłącz operację")).changed();
                if let Some(r) = op_row(ui, doc, lib, i) {
                    if r.clicked() {
                        select = Some(i);
                    }
                    // przeciąganie: zmiana kolejności obróbki
                    if r.drag_started() {
                        r.dnd_set_drag_payload(i);
                    }
                    if r.dragged() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                    }
                    let above = ui.ctx().pointer_interact_pos().is_some_and(|p| p.y < r.rect.center().y);
                    if let Some(src) = r.dnd_hover_payload::<usize>() {
                        if *src != i {
                            let y = if above { r.rect.top() - 2.0 } else { r.rect.bottom() + 2.0 };
                            ui.painter().hline(r.rect.x_range(), y, egui::Stroke::new(3.0, Color32::from_rgb(61, 127, 224)));
                        }
                    }
                    if let Some(src) = r.dnd_release_payload::<usize>() {
                        let src = *src;
                        let mut to = if above { i } else { i + 1 };
                        if src < to {
                            to -= 1;
                        }
                        reorder = Some((src, to));
                    }
                }
            });
        }
    });
    if let Some((from, to)) = reorder.filter(|(a, b)| a != b) {
        doc.move_op_to(from, to);
        action = OpsAction::StopPicking;
        select = None;
    }
    if let Some(i) = select {
        doc.selected_op = if doc.selected_op == Some(i) { None } else { Some(i) };
        if picking.is_some() {
            action = OpsAction::StopPicking;
        }
        doc.revision += 1;
    }
    if changed {
        doc.revision += 1;
    }

    if let Some(i) = doc.selected_op {
        ui.horizontal(|ui| {
            if ui.small_button(tr!("W górę")).clicked() {
                doc.move_op(i, true);
                action = OpsAction::StopPicking;
            }
            if ui.small_button(tr!("W dół")).clicked() {
                doc.move_op(i, false);
                action = OpsAction::StopPicking;
            }
            if ui.small_button(tr!("Duplikuj")).clicked() {
                let mut op = doc.ops[i].clone();
                op.name.push_str(tr!(" (kopia)"));
                doc.add_op(op);
            }
            if ui.small_button(tr!("Usuń")).clicked() {
                doc.remove_op(i);
                action = OpsAction::StopPicking;
            }
        });
    }

    // --- zmiany narzędzia: licznik i ustawienie operacji tym samym frezem po sobie ---
    let changes = doc.tool_changes();
    if changes > 0 {
        let grouped = doc.tool_changes_if_grouped();
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(RichText::new(tr!("Zmian narzędzia: {}", changes)).small().color(ui_kit::LABEL)).wrap());
            if grouped < changes
                && ui
                    .small_button(tr!("Ułóż według narzędzi (będzie {})", grouped))
                    .on_hover_text(
                        tr!("Operacje tym samym frezem po sobie, w kolejności pierwszego użycia narzędzia. \
                         Profile zewnętrzne (wycinanie detalu) zostają na końcu."),
                    )
                    .clicked()
            {
                doc.group_by_tool();
                action = OpsAction::StopPicking;
            }
        });
    }

    // --- ustawienia zaznaczonej operacji: osobna ramka ---
    if let Some(i) = doc.selected_op.filter(|&i| i < doc.ops.len()) {
        ui.add_space(6.0);
        let active = picking == Some(i);
        egui::Frame::new()
            .fill(ui_kit::CARD_FILL)
            .stroke(egui::Stroke::new(1.5, op_color(i).gamma_multiply(0.8)))
            .corner_radius(8.0)
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical()
                    .id_salt("op_editor")
                    .max_height((ui.available_height() - bottom_reserve).max(120.0))
                    .show(ui, |ui| {
                        if op_editor(ui, doc, i, lib, active, &mut action) {
                            doc.ops_dirty = true;
                        }
                    });
            });
    }

    // --- G-code ---
    ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
        let can_machine = doc.ops.iter().any(|o| o.enabled);
        if let Some(a) = gcode_buttons(ui, machine_label, machining, can_machine) {
            action = a;
        }
        // kolejny krok po operacjach: symulacja, potem eksport
        ui.add_space(2.0);
        if icons::wide_view_button(ui, icons::Icon::Preview3D, tr!("Symulacja obróbki  (Tab)"), Color32::from_rgb(70, 190, 110))
            .on_hover_text(tr!("Sprawdź ścieżki na symulacji 3D przed eksportem G-code"))
            .clicked()
        {
            action = OpsAction::Simulate;
        }
        ui.separator();
    });
    action
}

/// Przyciski G-code (podgląd i eksport, po pół szerokości) z nazwą postprocesora pod nimi;
/// z modułem sterowania (`machining`) nad nimi szeroki „Obrabiaj”.
/// Do wywołania w układzie od dołu (`bottom_up`); w panelu operacji i w symulacji.
/// `can_machine`: są włączone operacje (inaczej „Obrabiaj” nieaktywny).
pub fn gcode_buttons(ui: &mut egui::Ui, machine_label: &str, machining: bool, can_machine: bool) -> Option<OpsAction> {
    let mut action = None;
    ui.add_space(4.0);
    ui.label(RichText::new(tr!("Postprocesor z maszyny: {}", machine_label)).small().weak());
    let row = egui::vec2(ui.available_width(), 32.0);
    let gap = ui.spacing().item_spacing.x;
    let half = egui::vec2((row.x - gap) / 2.0, 32.0);
    let amber = Color32::from_rgb(230, 170, 70);
    let preview = || {
        egui::Button::new(RichText::new(tr!("Podgląd G-code")).color(Color32::WHITE))
            .fill(amber.gamma_multiply(0.2))
            .stroke(egui::Stroke::new(1.0, amber))
    };
    let export = egui::Button::new(RichText::new(tr!("Eksportuj G-code…")).color(Color32::WHITE))
        .fill(Color32::from_rgb(31, 51, 80))
        .stroke(egui::Stroke::new(1.0, Color32::from_rgb(61, 127, 224)));
    // układ od dołu: najpierw dolny rząd — podgląd i eksport obok siebie,
    // nad nimi (z modułem sterowania) szeroki, nieco wyższy „Obrabiaj”
    ui.allocate_ui_with_layout(row, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        if ui.add_sized(half, preview()).clicked() {
            action = Some(OpsAction::PreviewGcode);
        }
        if ui.add_sized(half, export).clicked() {
            action = Some(OpsAction::ExportGcode);
        }
    });
    if machining {
        let green = Color32::from_rgb(70, 190, 110);
        let icon = egui::Atom::paint(egui::vec2(26.0, 26.0), move |ui: &egui::Ui, args: egui::AtomPaintArgs| {
            let mut painter = ui.painter().clone();
            if !can_machine {
                painter.multiply_opacity(0.35);
            }
            icons::draw(&painter, args.rect, icons::Icon::Machining);
        });
        let label = RichText::new(tr!("Obrabiaj")).size(15.0).strong();
        let machine = if can_machine {
            egui::Button::new((icon, label.color(Color32::WHITE))).fill(green.gamma_multiply(0.3)).stroke(egui::Stroke::new(1.0, green))
        } else {
            egui::Button::new((icon, label))
        };
        if ui
            .add_enabled_ui(can_machine, |ui| ui.add_sized(egui::vec2(row.x, 40.0), machine))
            .inner
            .on_hover_text(tr!("Zakładka Sterowanie z programem z tego projektu"))
            .on_disabled_hover_text(tr!("Brak włączonych operacji — nie ma czego obrabiać"))
            .clicked()
        {
            action = Some(OpsAction::Machine);
        }
    }
    action
}

/// Przejście wykańczające: włącznik i naddatek zostawiany przez obróbkę zgrubną.
fn finish_ui(ui: &mut egui::Ui, finish: &mut Option<f64>, feed_pct: &mut f64, feed: f64) -> bool {
    let mut changed = false;
    ui_kit::label(ui, tr!("Przejście wykańczające"));
    let mut on = finish.is_some();
    if ui
        .checkbox(&mut on, "")
        .on_hover_text(tr!("Zgrubnie zostaje mały naddatek, a na końcu jedno przejście na pełnej głębokości zbiera go do wymiaru — gładsza ścianka"))
        .changed()
    {
        *finish = on.then_some(0.3);
        changed = true;
    }
    ui.end_row();
    if let Some(a) = finish {
        changed |= num(ui, tr!("   zostaw do wykończenia"), a, 0.05..=5.0, 0.01, " mm");
        ui_kit::label(ui, tr!("   posuw wykańczania"));
        ui.horizontal(|ui| {
            changed |= ui
                .add(egui::DragValue::new(feed_pct).range(5.0..=200.0).speed(1.0).suffix(" %"))
                .on_hover_text(tr!("Procent posuwu zgrubnego; wolniej = gładsza ścianka"))
                .changed();
            ui.add(egui::Label::new(RichText::new(format!("= {:.0} mm/min", feed * *feed_pct / 100.0)).small().color(ui_kit::LABEL)).wrap());
        });
        ui.end_row();
    }
    changed
}

fn entry_ui(ui: &mut egui::Ui, entry: &mut Entry) -> bool {
    let mut changed = false;
    ui_kit::label(ui, tr!("Wejście"));
    ui.horizontal(|ui| {
        let is_ramp = matches!(entry, Entry::Ramp { .. });
        if ui.selectable_label(!is_ramp, tr!("Pionowe")).clicked() && is_ramp {
            *entry = Entry::Plunge;
            changed = true;
        }
        if ui.selectable_label(is_ramp, tr!("Rampa")).clicked() && !is_ramp {
            *entry = Entry::Ramp { angle: 3.0 };
            changed = true;
        }
        if let Entry::Ramp { angle } = entry {
            changed |= ui.add(egui::DragValue::new(angle).range(0.5..=45.0).speed(0.1).suffix("°")).changed();
        }
    });
    ui.end_row();
    changed
}

fn direction_ui(ui: &mut egui::Ui, d: &mut Direction) -> bool {
    let mut changed = false;
    ui_kit::label(ui, tr!("Kierunek"));
    ui.horizontal(|ui| {
        changed |= ui.radio_value(d, Direction::Climb, tr!("Współbieżny")).changed();
        changed |= ui.radio_value(d, Direction::Conventional, tr!("Przeciwbieżny")).changed();
    });
    ui.end_row();
    changed
}

/// Wiersz listy operacji: pasek w kolorze operacji, ikona, nazwa, a pod nią narzędzie i głębokość.
fn op_row(ui: &mut egui::Ui, doc: &Document, lib: &ToolLibrary, i: usize) -> Option<egui::Response> {
    let op = doc.ops.get(i)?;
    let sel = doc.selected_op == Some(i);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), egui::Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    let color = op_color(i);
    let (bg, stroke) = if sel {
        (Color32::from_rgb(31, 51, 80), egui::Stroke::new(1.5, color))
    } else if resp.hovered() {
        (Color32::from_rgb(45, 49, 56), egui::Stroke::new(1.0, Color32::from_gray(110)))
    } else {
        (ui_kit::CARD_FILL, egui::Stroke::new(1.0, ui_kit::CARD_STROKE))
    };
    painter.rect(rect, 6.0, bg, stroke, egui::StrokeKind::Inside);
    painter.rect_filled(
        egui::Rect::from_min_size(rect.min + egui::vec2(3.0, 5.0), egui::vec2(4.0, rect.height() - 10.0)),
        2.0,
        color,
    );
    let mut ip = painter.clone();
    if !op.enabled {
        ip.set_opacity(0.4);
    }
    icons::draw(&ip, egui::Rect::from_min_size(rect.min + egui::vec2(11.0, 7.0), egui::vec2(26.0, 26.0)), Sub::for_op(&op.kind).icon());

    let cache = doc.op_cache.get(i).and_then(|c| c.as_ref());
    let warnings: Vec<String> = cache.map(|c| c.result.warnings.clone()).unwrap_or_default();
    let x = rect.left() + 44.0;
    let name_color = if op.enabled { Color32::WHITE } else { Color32::from_gray(120) };
    painter.text(
        egui::pos2(x, rect.top() + 12.0),
        egui::Align2::LEFT_CENTER,
        format!("{}. {}", i + 1, op.name),
        egui::FontId::proportional(14.0),
        name_color,
    );
    let tool = lib.get(op.tool_id).map(|t| format!("T{} Ø{}", t.number, t.diameter)).unwrap_or_else(|| "T?".into());
    let side = if doc.stock.two_sided.is_some() && op.side == cam_ops::Side::B { tr!("strona B  ·  ") } else { "" };
    let detail = tr!("{}{}  ·  gł. {} mm  ·  {} krz.", side, tool, fmt_mm(op.cut.depth), op.contours.len());
    painter.text(egui::pos2(x, rect.top() + 29.0), egui::Align2::LEFT_CENTER, detail, egui::FontId::proportional(11.0), Color32::from_gray(150));
    if let Some(c) = cache {
        painter.text(
            egui::pos2(rect.right() - 8.0, rect.top() + 12.0),
            egui::Align2::RIGHT_CENTER,
            if c.computing { tr!("liczy się…").to_string() } else { fmt_time(c.minutes) },
            egui::FontId::proportional(11.0),
            Color32::from_gray(150),
        );
    }
    let resp = if !warnings.is_empty() || cache.is_none() {
        painter.text(
            egui::pos2(rect.right() - 8.0, rect.top() + 29.0),
            egui::Align2::RIGHT_CENTER,
            tr!("uwaga"),
            egui::FontId::proportional(11.0),
            Color32::from_rgb(230, 180, 80),
        );
        let text = if warnings.is_empty() { tr!("Brak ścieżki").to_string() } else { warnings.join("\n") };
        resp.on_hover_text(text)
    } else {
        resp
    };
    Some(resp)
}

/// Liczba bez zbędnych zer po przecinku.
fn fmt_mm(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Ustawienia operacji `i`. Zwraca true, jeśli zmieniono parametry wpływające na ścieżkę.
fn op_editor(ui: &mut egui::Ui, doc: &mut Document, i: usize, lib: &ToolLibrary, picking: bool, action: &mut OpsAction) -> bool {
    let mut changed = false;
    let n_contours = doc.ops[i].contours.len();
    let sel = doc.selected_indices();
    let material = doc.stock.material.clone();
    let doc_has_model = doc.stock.model.is_some();
    let color = op_color(i);

    // --- nagłówek: rodzaj i nazwa ---
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::hover());
        icons::draw(ui.painter(), r, Sub::for_op(&doc.ops[i].kind).icon());
        ui.vertical(|ui| {
            ui.label(RichText::new(doc.ops[i].kind.label().to_uppercase()).small().strong().color(color));
            ui.add(
                egui::TextEdit::singleline(&mut doc.ops[i].name)
                    .font(egui::FontId::proportional(16.0))
                    .desired_width(f32::INFINITY),
            );
        });
    });

    // --- krzywe ---
    ui.add_space(4.0);
    let (text, fill) = if picking {
        (tr!("Dodawanie krzywych: WŁ.  —  Enter kończy"), color.gamma_multiply(0.35))
    } else {
        (tr!("Dodaj / usuń krzywe kliknięciem"), ui.visuals().widgets.inactive.weak_bg_fill)
    };
    if ui.add(egui::Button::new(text).fill(fill).min_size(egui::vec2(ui.available_width(), 26.0))).clicked() {
        *action = if picking { OpsAction::StopPicking } else { OpsAction::EditCurves(i) };
    }
    ui.horizontal(|ui| {
        ui_kit::label(ui, &tr!("Krzywe: {}", n_contours));
        if ui.small_button(tr!("Pokaż")).on_hover_text(tr!("Zaznacz krzywe tej operacji")).clicked() {
            doc.clear_selection();
            for k in doc.ops[i].contours.clone() {
                if k < doc.contours.len() {
                    doc.set_selected(k, true);
                }
            }
        }
        if ui
            .add_enabled(!sel.is_empty(), egui::Button::new(tr!("Ustaw z zaznaczenia")).small())
            .on_hover_text(tr!("Zastąp krzywe operacji aktualnie zaznaczonymi"))
            .clicked()
        {
            let kind = doc.ops[i].kind.clone();
            doc.ops[i].contours = sel.iter().copied().filter(|&k| doc.contour_fits(&kind, k)).collect();
            changed = true;
        }
    });

    // --- obróbka dwustronna: strona operacji ---
    if doc.stock.two_sided.is_some() {
        let op = &mut doc.ops[i];
        ui.horizontal(|ui| {
            ui_kit::label(ui, tr!("Strona płyty"));
            changed |= ui.radio_value(&mut op.side, cam_ops::Side::A, "A").changed();
            changed |= ui
                .radio_value(&mut op.side, cam_ops::Side::B, tr!("B — po odwróceniu"))
                .on_hover_text(tr!("Geometria odbita względem osi odwracania; osobny plik G-code"))
                .changed();
        });
    }
    let op = &mut doc.ops[i];
    // --- narzędzie: najpierw, nad głębokością — od niego zależy reszta ---
    ui.add_space(6.0);
    ui_kit::subtitle(ui, tr!("Narzędzie"));
    let current = lib.get(op.tool_id).map(|t| t.display_name()).unwrap_or_else(|| tr!("— brak —").into());
    egui::ComboBox::from_id_salt("op_tool").width(ui.available_width() - 8.0).selected_text(current).show_ui(ui, |ui| {
        if let Some(id) = tool_menu(ui, lib, Some(op.tool_id), |_| true) {
            if id != op.tool_id {
                if let Some(t) = lib.get(id) {
                    op.tool_id = id;
                    op.cut.apply_tool(t, &material);
                    changed = true;
                }
            }
        }
    });
    if let Some(t) = lib.get(op.tool_id) {
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::Label::new(RichText::new(tr!("{} · Ø{} · ostrza {} mm · korekcja r = {} mm", t.kind.label(), t.diameter, t.flute_length, t.radius())).small().color(ui_kit::LABEL)).wrap());
            if ui
                .small_button(tr!("Parametry: {}", cam_i18n::tr_dyn(&material)))
                .on_hover_text(tr!("Wczytaj obroty i posuwy z narzędzia dla materiału półfabrykatu"))
                .clicked()
            {
                op.cut.apply_tool(t, &material);
                changed = true;
            }
        });
    }

    // --- najważniejsze: głębokość, krok w dół / wycofanie ---
    ui.add_space(6.0);
    ui_kit::accent_card(ui, color, |ui| {
        egui::Grid::new("op_key").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            let c = &mut op.cut;
            changed |= big_num(ui, tr!("Głębokość"), &mut c.depth, 0.01..=500.0, 0.05, " mm");
            match &mut op.kind {
                OpKind::Drill(d) if !d.helix => {
                    ui.add(egui::Label::new(RichText::new(tr!("Wycofanie")).size(15.0).strong().color(Color32::WHITE)).extend());
                    ui.horizontal(|ui| {
                        let mut on = d.peck.is_some();
                        if ui.checkbox(&mut on, "").on_hover_text(tr!("Wiercenie z wycofaniem co zadaną głębokość")).changed() {
                            d.peck = if on { Some(3.0) } else { None };
                            changed = true;
                        }
                        if let Some(q) = &mut d.peck {
                            ui.label(RichText::new("co").color(ui_kit::LABEL));
                            ui.scope(|ui| {
                                ui.style_mut().override_font_id = Some(egui::FontId::proportional(16.0));
                                ui.style_mut().visuals.override_text_color = Some(Color32::WHITE);
                                changed |= ui.add(egui::DragValue::new(q).range(0.1..=100.0).speed(0.05).suffix(" mm")).changed();
                            });
                        }
                    });
                    ui.end_row();
                }
                // wykańczanie 3D: jedno przejście po powierzchni, bez kroku w dół
                OpKind::Finish3D(_) => {}
                _ => {
                    changed |= big_num(ui, tr!("Krok w dół"), &mut c.step_down, 0.01..=100.0, 0.05, " mm");
                }
            }
        });
        if matches!(op.kind, OpKind::Finish3D(_)) {
            ui.add(egui::Label::new(RichText::new(tr!("Głębokość = najniżej, gdzie zjedzie frez (poza modelem)")).small().color(ui_kit::LABEL)).wrap());
        }
        let passes = match &op.kind {
            OpKind::Drill(d) if !d.helix => d.peck.map(|q| (op.cut.depth / q.max(0.01)).ceil() as u32),
            OpKind::Finish3D(_) => None,
            _ => Some((op.cut.depth / op.cut.step_down.max(0.01)).ceil() as u32),
        };
        if let Some(n) = passes.filter(|&n| n > 0) {
            let word = match n {
                1 => tr!("przejście"),
                n if (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100)) => tr!("przejścia"),
                _ => tr!("przejść"),
            };
            ui.add(egui::Label::new(RichText::new(tr!("{} {} w Z", n, word)).small().color(ui_kit::LABEL)).wrap());
        }
    });

    // --- ustawienia rodzaju operacji ---
    let tool_r = lib.get(op.tool_id).map_or(3.0, |t| t.radius());
    let feed = op.cut.feed;
    ui_kit::subtitle(ui, op.kind.label());
    egui::Grid::new("op_kind").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| match &mut op.kind {
        OpKind::Profile(p) => {
            ui_kit::label(ui, tr!("Strona"));
            ui.horizontal(|ui| {
                changed |= ui.radio_value(&mut p.side, ProfileSide::Outside, tr!("Zewn.")).changed();
                changed |= ui.radio_value(&mut p.side, ProfileSide::Inside, tr!("Wewn.")).changed();
                changed |= ui.radio_value(&mut p.side, ProfileSide::On, tr!("Po linii")).changed();
            });
            ui.end_row();
            changed |= direction_ui(ui, &mut p.direction);
            changed |= entry_ui(ui, &mut p.entry);
            changed |= num(ui, tr!("Naddatek"), &mut p.stock_to_leave, -10.0..=50.0, 0.01, " mm");
            changed |= finish_ui(ui, &mut p.finish, &mut p.finish_feed_pct, feed);
            ui_kit::label(ui, tr!("Wejście po łuku"));
            let mut on = p.lead.is_some();
            if ui
                .checkbox(&mut on, "")
                .on_hover_text(tr!("Zejście w odpadzie, obok ścianki; narzędzie dochodzi i odchodzi łukiem stycznym — bez śladu w miejscu wejścia"))
                .changed()
            {
                p.lead = on.then_some(tool_r);
                changed = true;
            }
            ui.end_row();
            if let Some(l) = &mut p.lead {
                changed |= num(ui, tr!("   promień łuku"), l, 0.2..=100.0, 0.05, " mm");
                if matches!(p.entry, Entry::Ramp { .. }) {
                    ui.label("");
                    ui.add(egui::Label::new(RichText::new(tr!("z łukiem zejście jest pionowe, w odpadzie")).small().color(ui_kit::LABEL)).wrap());
                    ui.end_row();
                }
            }
            if p.side == ProfileSide::Inside {
                ui_kit::label(ui, tr!("Uszka w narożnikach"));
                changed |= ui
                    .checkbox(&mut p.corners, "")
                    .on_hover_text(tr!("Frez dojeżdża do samego rogu (dog-bone), żeby wszedł tam kwadratowy element"))
                    .changed();
                ui.end_row();
            }
            ui_kit::label(ui, tr!("Mostki"));
            let mut on = p.tabs.is_some();
            if ui.checkbox(&mut on, "").changed() {
                p.tabs = if on { Some(Tabs { count: 4, width: 6.0, height: 2.0 }) } else { None };
                changed = true;
            }
            ui.end_row();
            if let Some(t) = &mut p.tabs {
                ui_kit::label(ui, tr!("   liczba"));
                let mut cnt = t.count as f64;
                if ui.add(egui::DragValue::new(&mut cnt).range(1.0..=50.0).speed(0.1)).changed() {
                    t.count = cnt as u32;
                    changed = true;
                }
                ui.end_row();
                changed |= num(ui, tr!("   szerokość"), &mut t.width, 0.5..=100.0, 0.1, " mm");
                changed |= num(ui, tr!("   wysokość"), &mut t.height, 0.1..=100.0, 0.05, " mm");
            }
        }
        OpKind::Pocket(p) => {
            ui_kit::label(ui, tr!("Strategia"));
            ui.horizontal(|ui| {
                changed |= ui.radio_value(&mut p.strategy, PocketStrategy::Offset, tr!("Offsetowa")).changed();
                changed |= ui.radio_value(&mut p.strategy, PocketStrategy::Zigzag, tr!("Zygzak")).changed();
                changed |= ui
                    .radio_value(&mut p.strategy, PocketStrategy::Adaptive, "HSM")
                    .on_hover_text(tr!("Stałe opasanie freza: frez zbiera zawsze tyle samo materiału — spirala na otwartym, pętle trochoidalne w wąskich miejscach, bez wcinania się pełną szerokością; ściany i narożniki na każdej głębokości"))
                    .changed();
            });
            ui.end_row();
            if p.strategy == PocketStrategy::Zigzag {
                changed |= num(ui, tr!("Kąt przejść"), &mut p.zigzag_angle, -180.0..=180.0, 1.0, "°");
            }
            let mut pct = p.stepover * 100.0;
            ui_kit::label(ui, tr!("Stepover"));
            if ui.add(egui::DragValue::new(&mut pct).range(5.0..=100.0).speed(0.5).suffix(" % Ø")).changed() {
                p.stepover = pct / 100.0;
                changed = true;
            }
            ui.end_row();
            changed |= direction_ui(ui, &mut p.direction);
            changed |= entry_ui(ui, &mut p.entry);
            changed |= num(ui, tr!("Naddatek ścian"), &mut p.stock_to_leave, 0.0..=50.0, 0.01, " mm");
            changed |= finish_ui(ui, &mut p.finish, &mut p.finish_feed_pct, feed);
            ui_kit::label(ui, tr!("Uszka w narożnikach"));
            changed |= ui
                .checkbox(&mut p.corners, "")
                .on_hover_text(tr!("Frez dojeżdża do samego rogu ścian (dog-bone), żeby wszedł tam kwadratowy element"))
                .changed();
            ui.end_row();
        }
        OpKind::Rough3D(p) => {
            ui_kit::label(ui, tr!("Strategia"));
            ui.horizontal(|ui| {
                changed |= ui.radio_value(&mut p.strategy, PocketStrategy::Offset, tr!("Offsetowa")).changed();
                changed |= ui.radio_value(&mut p.strategy, PocketStrategy::Zigzag, tr!("Zygzak")).changed();
                changed |= ui
                    .radio_value(&mut p.strategy, PocketStrategy::Adaptive, "HSM")
                    .on_hover_text(tr!("Stałe opasanie freza: frez zbiera zawsze tyle samo materiału — spirala na otwartym, pętle trochoidalne w wąskich miejscach, bez wcinania się pełną szerokością; ściany i narożniki na każdej głębokości"))
                    .changed();
            });
            ui.end_row();
            let mut pct = p.stepover * 100.0;
            ui_kit::label(ui, tr!("Stepover"));
            if ui.add(egui::DragValue::new(&mut pct).range(5.0..=100.0).speed(0.5).suffix(" % Ø")).changed() {
                p.stepover = pct / 100.0;
                changed = true;
            }
            ui.end_row();
            changed |= direction_ui(ui, &mut p.direction);
            changed |= entry_ui(ui, &mut p.entry);
            changed |= num(ui, tr!("Naddatek na modelu"), &mut p.allowance, 0.0..=20.0, 0.05, " mm");
            // ponowna zgrubna mniejszym frezem: tylko tam, gdzie większy się nie zmieścił
            let d = lib.get(op.tool_id).map_or(6.0, |t| t.diameter);
            ui_kit::label(ui, tr!("Tylko resztki"));
            ui.horizontal(|ui| {
                let mut on = p.rest_tool.is_some();
                if ui
                    .checkbox(&mut on, "")
                    .on_hover_text(tr!("Ponowna zgrubna mniejszym frezem — tylko tam, gdzie większy się nie zmieścił (wąskie miejsca między elementami)"))
                    .changed()
                {
                    p.rest_tool = on
                        .then(|| {
                            lib.tools
                                .iter()
                                .filter(|t| t.id != op.tool_id && t.diameter > d)
                                .min_by(|a, b| a.diameter.partial_cmp(&b.diameter).unwrap())
                                .or_else(|| lib.tools.iter().find(|t| t.id != op.tool_id))
                                .map(|t| t.id)
                        })
                        .flatten();
                    changed = true;
                }
                if let Some(id) = p.rest_tool {
                    let name = lib.get(id).map_or_else(|| tr!("— brak —").to_string(), |t| format!("T{} Ø{}", t.number, t.diameter));
                    let own = op.tool_id;
                    egui::ComboBox::from_id_salt("rough_rest_tool").selected_text(tr!("po {}", name)).show_ui(ui, |ui| {
                        if let Some(t) = tool_menu(ui, lib, Some(id), |t| t.id != own) {
                            p.rest_tool = Some(t);
                            changed = true;
                        }
                    });
                }
            });
            ui.end_row();
            ui.label("");
            ui.add(egui::Label::new(RichText::new(tr!("Warstwy co krok w Z i tuż nad płaskimi miejscami modelu. Bez krzywych: cały półfabrykat; z krzywymi: tylko wewnątrz nich.")).small().color(ui_kit::LABEL)).wrap());
            ui.end_row();
        }
        OpKind::Finish3D(p) => {
            let tool = lib.get(op.tool_id);
            let d = tool.map_or(6.0, |t| t.diameter);
            ui_kit::label(ui, tr!("Strategia"));
            // w siatce: zawijany rząd w pionowym pojemniku o stałej szerokości, żeby
            // wysokość wiersza była znana (inaczej następny wiersz na niego nachodzi)
            ui.vertical(|ui| {
            ui.set_max_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                changed |= ui
                    .radio_value(&mut p.strategy, cam_ops::Finish3DStrategy::Raster, tr!("Równoległa"))
                    .on_hover_text(tr!("Przejścia równoległe po powierzchni — łagodne zbocza i płaskie miejsca"))
                    .changed();
                changed |= ui
                    .radio_value(&mut p.strategy, cam_ops::Finish3DStrategy::Waterline, tr!("Warstwicowa"))
                    .on_hover_text(tr!("Wokół modelu na stałych wysokościach — strome ściany; płaskie miejsca zostają dla równoległej"))
                    .changed();
                changed |= ui
                    .radio_value(&mut p.strategy, cam_ops::Finish3DStrategy::Combined, tr!("Łączona"))
                    .on_hover_text(tr!("Warstwice na stromych miejscach, przejścia równoległe na łagodnych — jedna równa powierzchnia w jednej operacji"))
                    .changed();
                changed |= ui
                    .radio_value(&mut p.strategy, cam_ops::Finish3DStrategy::Spiral, tr!("Spiralna"))
                    .on_hover_text(tr!("Jedna ciągła spirala od środka na zewnątrz, bez zawracania — kopuły, misy, rozety"))
                    .changed();
                changed |= ui
                    .radio_value(&mut p.strategy, cam_ops::Finish3DStrategy::Radial, tr!("Promieniowa"))
                    .on_hover_text(tr!("Przejścia od środka jak szprychy — rozety, promieniste wzory"))
                    .changed();
                changed |= ui
                    .radio_value(&mut p.strategy, cam_ops::Finish3DStrategy::Scallop, tr!("Stały grzbiet"))
                    .on_hover_text(tr!("Przejścia od brzegu do środka w stałej odległości liczonej po powierzchni — jednakowe grzbiety na stromym i na płaskim"))
                    .changed();
                changed |= ui
                    .radio_value(&mut p.strategy, cam_ops::Finish3DStrategy::Pencil, tr!("Ołówkowa"))
                    .on_hover_text(tr!("Jedno przejście wzdłuż wklęsłych narożników i dolin — po wykańczaniu większym frezem, małym frezem kulowym"))
                    .changed();
            });
            });
            ui.end_row();
            let pencil = p.strategy == cam_ops::Finish3DStrategy::Pencil;
            let on_surface = p.strategy == cam_ops::Finish3DStrategy::Scallop;
            let round = matches!(p.strategy, cam_ops::Finish3DStrategy::Spiral | cam_ops::Finish3DStrategy::Radial);
            if round {
                ui.label("");
                ui.add(egui::Label::new(RichText::new(tr!("Środek: bez krzywych — środek modelu; z zaznaczonymi krzywymi (np. okręgiem wokół kopuły) — środek ich obrysu")).small().color(ui_kit::LABEL)).wrap());
                ui.end_row();
            }
            let waterline = p.strategy == cam_ops::Finish3DStrategy::Waterline;
            let combined = p.strategy == cam_ops::Finish3DStrategy::Combined;
            if combined {
                changed |= num(ui, tr!("Kąt graniczny"), &mut p.split_angle, 5.0..=85.0, 0.5, "°");
                ui.label("");
                ui.add(egui::Label::new(RichText::new(tr!("Bardziej strome niż ten kąt — warstwice; łagodniejsze — przejścia równoległe")).small().color(ui_kit::LABEL)).wrap());
                ui.end_row();
            }
            // w mm — przy frezach z cienką końcówką (V, grawerski) % średnicy nic nie mówi
            let mut mm = p.stepover * d;
            if !pencil {
            ui_kit::label(
                ui,
                if waterline {
                    tr!("Odstęp warstw")
                } else if combined {
                    tr!("Odstęp przejść i warstw")
                } else if on_surface {
                    tr!("Odstęp po powierzchni")
                } else {
                    tr!("Odstęp przejść")
                },
            );
            ui.horizontal(|ui| {
                if ui.add(egui::DragValue::new(&mut mm).range(0.01..=d.max(0.01)).speed(0.005).max_decimals(3).suffix(" mm")).changed() {
                    p.stepover = mm / d.max(1e-6);
                    changed = true;
                }
                ui.add(egui::Label::new(RichText::new(format!("= {:.1} % Ø", p.stepover * 100.0)).small().color(ui_kit::LABEL)).wrap());
            });
            ui.end_row();
            // wysokość grzbietów między przejściami (frez kulowy, płaska powierzchnia)
            // frez kulowy albo stożkowy kulowy: grzbiet na płaskim = wysokość profilu w połowie odstępu
            let half = tool.map_or(0.0, |t| p.stepover * t.diameter * 0.5);
            let scallop = tool.and_then(|t| match t.kind {
                cam_ops::ToolKind::BallEnd => {
                    let r = t.radius();
                    Some(r - (r * r - half.min(r).powi(2)).max(0.0).sqrt())
                }
                cam_ops::ToolKind::TaperedBall { angle, tip_diameter } => {
                    Some(cam_ops::tapered_ball_height(half, tip_diameter * 0.5, (angle.clamp(1.0, 179.0) * 0.5).to_radians()))
                }
                _ => None,
            });
            if let (Some(scallop), false) = (scallop, waterline) {
                ui.label("");
                ui.add(egui::Label::new(RichText::new(tr!("grzbiety ok. {:.3} mm", scallop)).small().color(ui_kit::LABEL)).wrap());
                ui.end_row();
            }
            }
            if !waterline && !round && !pencil && !on_surface {
                changed |= num(ui, tr!("Kierunek przejść"), &mut p.angle, -180.0..=180.0, 1.0, "°");
                ui_kit::label(ui, tr!("Drugi raz w poprzek"));
                changed |= ui.checkbox(&mut p.cross, "").on_hover_text(tr!("Drugie przejście pod kątem 90° — gładziej na zboczach równoległych do pierwszego")).changed();
                ui.end_row();
            }
            // tylko część powierzchni według nachylenia
            ui_kit::label(ui, tr!("Nachylenie"));
            ui.horizontal(|ui| {
                let hint = tr!("Obróbka tylko tam, gdzie powierzchnia jest nachylona w tym zakresie (0–90° = wszędzie)");
                changed |= ui.add(egui::DragValue::new(&mut p.slope_min).range(0.0..=90.0).speed(0.5).prefix(tr!("od ")).suffix("°")).on_hover_text(hint).changed();
                changed |= ui.add(egui::DragValue::new(&mut p.slope_max).range(0.0..=90.0).speed(0.5).prefix(tr!("do ")).suffix("°")).on_hover_text(hint).changed();
                if (p.slope_min > 0.0 || p.slope_max < 90.0) && ui.small_button(tr!("Wszędzie")).clicked() {
                    (p.slope_min, p.slope_max) = (0.0, 90.0);
                    changed = true;
                }
                if p.slope_max > 2.0
                    && ui
                        .small_button(tr!("Tylko płaskie"))
                        .on_hover_text(tr!("Tylko poziome powierzchnie (0–2°) — np. frezem płaskim po dnie wokół płaskorzeźby"))
                        .clicked()
                {
                    (p.slope_min, p.slope_max) = (0.0, 2.0);
                    changed = true;
                }
            });
            ui.end_row();
            changed |= num(ui, tr!("Naddatek na modelu"), &mut p.allowance, -5.0..=20.0, 0.01, " mm");
            // resztki po większym narzędziu
            ui_kit::label(ui, tr!("Tylko resztki"));
            ui.horizontal(|ui| {
                let mut on = p.rest_tool.is_some();
                if ui
                    .checkbox(&mut on, "")
                    .on_hover_text(tr!("Tylko tam, gdzie większe narzędzie nie sięgnęło (wąskie doliny, narożniki)"))
                    .changed()
                {
                    // domyślnie: najmniejsze narzędzie większe od tego
                    p.rest_tool = on
                        .then(|| {
                            lib.tools
                                .iter()
                                .filter(|t| t.id != op.tool_id && t.diameter > d)
                                .min_by(|a, b| a.diameter.partial_cmp(&b.diameter).unwrap())
                                .or_else(|| lib.tools.iter().find(|t| t.id != op.tool_id))
                                .map(|t| t.id)
                        })
                        .flatten();
                    changed = true;
                }
                if let Some(id) = p.rest_tool {
                    let name = lib.get(id).map_or_else(|| tr!("— brak —").to_string(), |t| format!("T{} Ø{}", t.number, t.diameter));
                    let own = op.tool_id;
                    egui::ComboBox::from_id_salt("rest_tool").selected_text(tr!("po {}", name)).show_ui(ui, |ui| {
                        if let Some(t) = tool_menu(ui, lib, Some(id), |t| t.id != own) {
                            p.rest_tool = Some(t);
                            changed = true;
                        }
                    });
                }
            });
            ui.end_row();
            if p.rest_tool.is_some() {
                changed |= num(ui, tr!("Resztki grubsze niż"), &mut p.rest_min, 0.01..=10.0, 0.01, " mm");
            }
            ui.label("");
            ui.add(egui::Label::new(RichText::new(tr!("Frez opuszczany na model w gęstych punktach — dotyka powierzchni, nie wcinając się. Najlepiej frez kulowy, po obróbce zgrubnej.")).small().color(ui_kit::LABEL)).wrap());
            ui.end_row();
        }
        OpKind::Drill(p) => {
            ui_kit::label(ui, tr!("Frezowanie po helisie"));
            changed |= ui.checkbox(&mut p.helix, "").on_hover_text(tr!("Dla otworów większych niż narzędzie")).changed();
            ui.end_row();
        }
        OpKind::VCarve(p) => {
            ui_kit::label(ui, tr!("Dokładność"));
            changed |= ui
                .add(egui::DragValue::new(&mut p.step).range(0.02..=2.0).speed(0.01).suffix(" mm"))
                .on_hover_text(tr!("Odstęp punktów na brzegu: mniejszy = dokładniej, ale dłużej liczy"))
                .changed();
            ui.end_row();
            ui.label("");
            ui.add(egui::Label::new(RichText::new(tr!("Głębokość wynika z szerokości kształtu; „Głębokość” wyżej to limit. Potrzebny frez V albo grawerski.")).small().color(ui_kit::LABEL)).wrap());
            ui.end_row();
        }
        OpKind::Engrave(p) => {
            ui_kit::label(ui, tr!("Strona"));
            ui.horizontal(|ui| {
                changed |= ui.radio_value(&mut p.side, EngraveSide::Center, tr!("Po ścieżce")).changed();
                changed |= ui.radio_value(&mut p.side, EngraveSide::Left, tr!("Z lewej")).changed();
                changed |= ui.radio_value(&mut p.side, EngraveSide::Right, tr!("Z prawej")).changed();
            });
            ui.end_row();
            changed |= entry_ui(ui, &mut p.entry);
            // po powierzchni modelu 3D (tylko gdy projekt ma model)
            if doc_has_model || p.on_model {
                ui_kit::label(ui, tr!("Po powierzchni modelu"));
                changed |= ui
                    .checkbox(&mut p.on_model, "")
                    .on_hover_text(tr!("Głębokość liczona od powierzchni modelu 3D pod narzędziem — napis na łukowatej desce, wzór na kopule"))
                    .changed();
                ui.end_row();
            }
        }
    });

    // --- skrawanie (narzędzie wybierane wyżej, nad głębokością) ---
    ui_kit::subtitle(ui, tr!("Skrawanie"));
    let is_drill = matches!(op.kind, OpKind::Drill(ref d) if !d.helix);
    egui::Grid::new("op_cut").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
        let c = &mut op.cut;
        if !is_drill {
            changed |= num(ui, tr!("Posuw"), &mut c.feed, 1.0..=50000.0, 10.0, " mm/min");
        }
        let plunge_label = if is_drill { tr!("Posuw wiercenia") } else { tr!("Posuw wgłębny") };
        changed |= num(ui, plunge_label, &mut c.plunge_feed, 1.0..=50000.0, 5.0, " mm/min");
        changed |= num(ui, tr!("Obroty"), &mut c.rpm, 0.0..=100000.0, 100.0, tr!(" obr/min"));
    });

    // --- wysokości: rzadko zmieniane, zwinięte ---
    ui.add_space(4.0);
    let c = &mut op.cut;
    let header = tr!("Wysokości  (bezpieczna {} mm, góra {} mm)", fmt_mm(c.safe_z), fmt_mm(c.top_z));
    egui::CollapsingHeader::new(RichText::new(header).color(ui_kit::LABEL)).id_salt("op_heights").show(ui, |ui| {
        egui::Grid::new("op_heights_grid").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
            changed |= num(ui, tr!("Wys. bezpieczna"), &mut c.safe_z, 0.5..=200.0, 0.1, " mm");
            changed |= num(ui, tr!("Góra (Z)"), &mut c.top_z, -500.0..=500.0, 0.05, " mm");
        });
    });

    if let Some(Some(cache)) = doc.op_cache.get(i) {
        for w in &cache.result.warnings {
            ui.label(RichText::new(tr!("Uwaga: {}", w)).color(Color32::from_rgb(230, 180, 80)));
        }
        if cache.computing {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(tr!("Ścieżka 3D liczy się w tle…")).color(ui_kit::LABEL));
            });
        } else if cache.result.toolpath.moves.is_empty() {
            ui.label(RichText::new(tr!("Brak ścieżki — dodaj krzywe")).color(Color32::LIGHT_RED));
        } else {
            ui.add(egui::Label::new(RichText::new(tr!("Ruchów: {} · czas ≈ {}", cache.result.toolpath.moves.len(), fmt_time(cache.minutes))).small().color(ui_kit::LABEL)).wrap());
        }
    } else if lib.get(doc.ops[i].tool_id).is_none() {
        ui.label(RichText::new(tr!("Uwaga: narzędzie nie istnieje w bibliotece")).color(Color32::LIGHT_RED));
    }
    changed
}

#[cfg(test)]
mod tool_list_tests {
    use super::*;

    #[test]
    fn tools_are_grouped_by_kind_and_sorted_by_diameter() {
        let lib = ToolLibrary::with_defaults();
        let list = sorted_tools(&lib, |_| true);
        assert_eq!(list.len(), lib.tools.len());
        for w in list.windows(2) {
            let (a, b) = (w[0], w[1]);
            let (ra, rb) = (kind_rank(&a.kind), kind_rank(&b.kind));
            assert!(ra < rb || (ra == rb && a.diameter <= b.diameter), "{} przed {}", a.display_name(), b.display_name());
        }
        // płaskie na początku, od 3 mm; wiertła na końcu
        assert!(matches!(list[0].kind, cam_ops::ToolKind::FlatEnd) && list[0].diameter == 3.0);
        assert!(matches!(list.last().unwrap().kind, cam_ops::ToolKind::Drill { .. }));
        // filtr (np. bez narzędzia operacji)
        let first = list[0].id;
        assert!(sorted_tools(&lib, |t| t.id != first).iter().all(|t| t.id != first));
    }
}
