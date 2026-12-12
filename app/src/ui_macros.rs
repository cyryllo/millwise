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

impl MacrosWindow {
    /// Zwraca true, gdy makra się zmieniły (zapisać maszyny).
    pub fn show(&mut self, ctx: &egui::Context, m: &mut Machine) -> bool {
        if !self.open {
            return false;
        }
        let mut changed = false;
        let mut open = true;
        egui::Window::new(tr!("Makra — {}", m.name))
            .id(egui::Id::unique("macros_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(760.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(760.0);
                ui.label(
                    RichText::new(tr!(
                        "Aktywne makra są przyciskami w zakładce Sterowanie (karta „Makra”). Każda linia G-code idzie do sterownika tak jak z konsoli."
                    ))
                    .color(ui_kit::LABEL),
                );
                ui.add_space(6.0);
                self.selected = self.selected.min(m.macros.len().saturating_sub(1));
                ui.horizontal_top(|ui| {
                    // --- lista ---
                    ui.vertical(|ui| {
                        ui.set_width(260.0);
                        egui::Frame::new().fill(ui_kit::CARD_FILL).corner_radius(6.0).inner_margin(6.0).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.set_min_height(300.0);
                            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                                for i in 0..m.macros.len() {
                                    ui.horizontal(|ui| {
                                        changed |= ui.checkbox(&mut m.macros[i].enabled, "").on_hover_text(tr!("Aktywne — przycisk w zakładce Sterowanie")).changed();
                                        let name = if m.macros[i].name.trim().is_empty() { tr!("(bez nazwy)").to_string() } else { m.macros[i].name.clone() };
                                        let text = if m.macros[i].enabled { RichText::new(name) } else { RichText::new(name).color(ui_kit::LABEL) };
                                        if ui.add(egui::Button::selectable(self.selected == i, text).min_size(egui::vec2(ui.available_width(), 30.0))).clicked() {
                                            self.selected = i;
                                        }
                                    });
                                }
                                if m.macros.is_empty() {
                                    ui.label(RichText::new(tr!("Brak makr.")).color(ui_kit::LABEL));
                                }
                            });
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if ui.button(tr!("Nowe makro")).clicked() {
                                m.macros.push(Macro { name: tr!("Nowe makro").into(), gcode: String::new(), enabled: true });
                                self.selected = m.macros.len() - 1;
                                changed = true;
                            }
                            let i = self.selected;
                            let has = i < m.macros.len();
                            if ui.add_enabled(has && i > 0, egui::Button::new(tr!("W górę"))).clicked() {
                                m.macros.swap(i, i - 1);
                                self.selected = i - 1;
                                changed = true;
                            }
                            if ui.add_enabled(has && i + 1 < m.macros.len(), egui::Button::new(tr!("W dół"))).clicked() {
                                m.macros.swap(i, i + 1);
                                self.selected = i + 1;
                                changed = true;
                            }
                            if ui.add_enabled(has, egui::Button::new(RichText::new(tr!("Usuń")).color(Color32::from_rgb(235, 110, 100)))).clicked() {
                                m.macros.remove(i);
                                self.selected = i.saturating_sub(1);
                                changed = true;
                            }
                        });
                    });
                    ui.add_space(10.0);
                    // --- edycja zaznaczonego ---
                    ui.vertical(|ui| {
                        let i = self.selected;
                        if i >= m.macros.len() {
                            ui.label(RichText::new(tr!("Dodaj makro przyciskiem „Nowe makro”.")).color(ui_kit::LABEL));
                            return;
                        }
                        let mc = &mut m.macros[i];
                        ui_kit::label(ui, tr!("Nazwa (napis na przycisku)"));
                        changed |= ui.add(egui::TextEdit::singleline(&mut mc.name).desired_width(f32::INFINITY).font(egui::FontId::proportional(16.0))).changed();
                        ui.add_space(4.0);
                        changed |= ui.checkbox(&mut mc.enabled, tr!("Aktywne — przycisk w zakładce Sterowanie")).changed();
                        ui.add_space(4.0);
                        ui_kit::label(ui, tr!("G-code"));
                        changed |= ui
                            .add(egui::TextEdit::multiline(&mut mc.gcode).code_editor().desired_rows(12).desired_width(f32::INFINITY))
                            .changed();
                        ui.label(
                            RichText::new(tr!("Np. G53 G0 Z0 (Z na samą górę we współrzędnych maszyny), M8 / M9, $H. Makro rusza od razu po kliknięciu — sprawdź je najpierw ostrożnie."))
                                .small()
                                .color(ui_kit::LABEL),
                        );
                    });
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .button(tr!("Dodaj przykładowe makra"))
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
                });
            });
        if !open {
            self.open = false;
        }
        changed
    }
}
