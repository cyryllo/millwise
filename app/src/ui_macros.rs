//! Okno „Maszyny › Makra…”: makra aktywnej maszyny — lista, nazwa, G-code,
//! włącznik (aktywne = przycisk w zakładce Sterowanie), kolejność, nowe, usuń.

use crate::ui_kit;
use cam_i18n::tr;
use cam_post::{Machine, Macro};
use eframe::egui::{self, Color32, RichText};

#[derive(Default)]
pub struct MacrosWindow {
    pub open: bool,
    selected: usize,
}

const GREEN: Color32 = Color32::from_rgb(70, 190, 110);
const BLUE: Color32 = Color32::from_rgb(61, 127, 224);

impl MacrosWindow {
    /// Zwraca true, gdy makra się zmieniły (zapisać maszyny).
    pub fn show(&mut self, ctx: &egui::Context, m: &mut Machine) -> bool {
        if !self.open {
            return false;
        }
        let mut changed = false;
        let mut open = true;
        let mut close = false;
        egui::Window::new(tr!("Makra — {}", m.name))
            .id(egui::Id::unique("macros_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(880.0);
                ui.label(
                    RichText::new(tr!(
                        "Aktywne makra są przyciskami w zakładce Sterowanie (karta „Makra”). Każda linia G-code idzie do sterownika tak jak z konsoli."
                    ))
                    .color(ui_kit::LABEL),
                );
                ui.add_space(8.0);
                self.selected = self.selected.min(m.macros.len().saturating_sub(1));
                let list_w = 320.0;
                ui.horizontal_top(|ui| {
                    // --- lista: nazwa po lewej, stan po prawej, zaznaczone w ramce ---
                    ui.vertical(|ui| {
                        ui.set_width(list_w);
                        ui_kit::card(ui, |ui| {
                            ui_kit::title(ui, tr!("Makra maszyny"));
                            ui.add_space(4.0);
                            egui::ScrollArea::vertical().max_height(330.0).min_scrolled_height(330.0).auto_shrink([false, false]).show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 4.0;
                                for i in 0..m.macros.len() {
                                    let mc = &m.macros[i];
                                    let sel = self.selected == i;
                                    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), egui::Sense::click());
                                    let fill = if sel { BLUE.gamma_multiply(0.3) } else if resp.hovered() { Color32::from_rgb(48, 52, 59) } else { Color32::from_rgb(40, 43, 49) };
                                    let stroke = if sel { egui::Stroke::new(1.5, BLUE) } else { egui::Stroke::new(1.0, Color32::from_rgb(56, 61, 69)) };
                                    let p = ui.painter();
                                    p.rect(r, 6.0, fill, stroke, egui::StrokeKind::Inside);
                                    // stan: zielona kropka „aktywne” albo szara „wyłączone”
                                    let (dot, state) = if mc.enabled { (GREEN, tr!("aktywne")) } else { (Color32::from_gray(90), tr!("wyłączone")) };
                                    let st = p.text(egui::pos2(r.right() - 10.0, r.center().y), egui::Align2::RIGHT_CENTER, state, egui::FontId::proportional(12.0), dot);
                                    p.circle_filled(egui::pos2(st.left() - 8.0, r.center().y), 4.0, dot);
                                    let name = if mc.name.trim().is_empty() { tr!("(bez nazwy)").to_string() } else { mc.name.clone() };
                                    let color = if mc.enabled { Color32::from_gray(235) } else { Color32::from_gray(150) };
                                    let galley = p.layout_no_wrap(name, egui::FontId::proportional(15.0), color);
                                    let clip = egui::Rect::from_min_max(r.min, egui::pos2(st.left() - 18.0, r.max.y));
                                    p.with_clip_rect(clip).galley(egui::pos2(r.left() + 12.0, r.center().y - galley.size().y / 2.0), galley, color);
                                    if resp.clicked() {
                                        self.selected = i;
                                    }
                                }
                                if m.macros.is_empty() {
                                    ui.label(RichText::new(tr!("Brak makr.")).color(ui_kit::LABEL));
                                }
                            });
                            ui.add_space(6.0);
                            if ui
                                .add_sized([ui.available_width(), 34.0], egui::Button::new(RichText::new(tr!("Nowe makro")).strong()).fill(BLUE.gamma_multiply(0.35)).stroke(egui::Stroke::new(1.0, BLUE)))
                                .clicked()
                            {
                                m.macros.push(Macro { name: tr!("Nowe makro").into(), gcode: String::new(), enabled: true });
                                self.selected = m.macros.len() - 1;
                                changed = true;
                            }
                            ui.horizontal(|ui| {
                                let i = self.selected;
                                let has = i < m.macros.len();
                                let w = (ui.available_width() - 2.0 * ui.spacing().item_spacing.x) / 3.0;
                                if ui.add_enabled(has && i > 0, egui::Button::new(tr!("W górę")).min_size(egui::vec2(w, 30.0))).clicked() {
                                    m.macros.swap(i, i - 1);
                                    self.selected = i - 1;
                                    changed = true;
                                }
                                if ui.add_enabled(has && i + 1 < m.macros.len(), egui::Button::new(tr!("W dół")).min_size(egui::vec2(w, 30.0))).clicked() {
                                    m.macros.swap(i, i + 1);
                                    self.selected = i + 1;
                                    changed = true;
                                }
                                if ui
                                    .add_enabled(has, egui::Button::new(RichText::new(tr!("Usuń")).color(Color32::from_rgb(235, 110, 100))).min_size(egui::vec2(w, 30.0)))
                                    .clicked()
                                {
                                    m.macros.remove(i);
                                    self.selected = i.saturating_sub(1);
                                    changed = true;
                                }
                            });
                        });
                    });
                    ui.add_space(8.0);
                    // --- edycja zaznaczonego ---
                    ui.vertical(|ui| {
                        ui_kit::card(ui, |ui| {
                            let i = self.selected;
                            if i >= m.macros.len() {
                                ui.label(RichText::new(tr!("Dodaj makro przyciskiem „Nowe makro”.")).color(ui_kit::LABEL));
                                return;
                            }
                            let mc = &mut m.macros[i];
                            ui_kit::title(ui, tr!("Nazwa (napis na przycisku)"));
                            changed |= ui
                                .add(egui::TextEdit::singleline(&mut mc.name).desired_width(f32::INFINITY).font(egui::FontId::proportional(17.0)).margin(egui::vec2(8.0, 6.0)))
                                .changed();
                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                ui_kit::title(ui, tr!("Przycisk w zakładce Sterowanie"));
                                ui.add_space(8.0);
                                for (on, text) in [(true, tr!("aktywne")), (false, tr!("wyłączone"))] {
                                    let b = egui::Button::selectable(mc.enabled == on, RichText::new(text).size(14.0)).min_size(egui::vec2(100.0, 30.0));
                                    if ui.add(b).clicked() && mc.enabled != on {
                                        mc.enabled = on;
                                        changed = true;
                                    }
                                }
                            });
                            ui.add_space(10.0);
                            ui_kit::title(ui, tr!("G-code"));
                            changed |= ui
                                .add(
                                    egui::TextEdit::multiline(&mut mc.gcode)
                                        .code_editor()
                                        .font(egui::FontId::monospace(15.0))
                                        .desired_rows(10)
                                        .desired_width(f32::INFINITY)
                                        .margin(egui::vec2(8.0, 6.0)),
                                )
                                .changed();
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(tr!("Np. G53 G0 Z0 (Z na samą górę we współrzędnych maszyny), M8 / M9, $H. Makro rusza od razu po kliknięciu — sprawdź je najpierw ostrożnie."))
                                    .small()
                                    .color(ui_kit::LABEL),
                            );
                        });
                    });
                });
                ui.add_space(8.0);
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::Button::new(RichText::new(tr!("Dodaj przykładowe makra")).size(15.0)).min_size(egui::vec2(0.0, 32.0)))
                        .on_hover_text(tr!("Dopisuje nieaktywne przykłady, których nazw jeszcze nie ma na liście"))
                        .clicked()
                    {
                        for d in cam_post::default_macros() {
                            if !m.macros.iter().any(|x| x.name == d.name) {
                                m.macros.push(d);
                                changed = true;
                            }
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(RichText::new(tr!("Zamknij")).size(15.0)).min_size(egui::vec2(110.0, 32.0))).clicked() {
                            close = true;
                        }
                    });
                });
            });
        if !open || close {
            self.open = false;
        }
        changed
    }
}
