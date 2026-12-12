//! Ikony przycisków makr: gotowe (rysowane wektorowo) i własne obrazki PNG/SVG
//! skopiowane do katalogu ustawień (`~/.config/millwise/macro-icons/`).
//!
//! W makrze ikona to nazwa gotowej („park”, „zup”…) albo „file:nazwa.png”;
//! pusta albo nieznana = błyskawica.

use crate::icons::{self, Icon};
use crate::storage;
use cam_i18n::tr;
use eframe::egui::{self, Color32, Pos2, Rect, Stroke};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// Gotowe ikony: klucz i nazwa (podpowiedź w oknie makr).
pub fn builtin() -> [(&'static str, &'static str); 15] {
    [
        ("bolt", tr!("Błyskawica (domyślna)")),
        ("park", tr!("Parkowanie")),
        ("zup", tr!("Z do góry")),
        ("home", tr!("Bazowanie")),
        ("xy0", tr!("Do X0 Y0")),
        ("vacuum", tr!("Odkurzacz")),
        ("spindle", tr!("Wrzeciono")),
        ("motor", tr!("Silniki wł./wył.")),
        ("probe", tr!("Sonda")),
        ("light", tr!("Światło")),
        ("coolant", tr!("Chłodziwo")),
        ("tool", tr!("Zmiana narzędzia")),
        ("timer", tr!("Rozgrzewanie / czas")),
        ("gear", tr!("Ustawienia")),
        ("power", tr!("Wł./wył.")),
    ]
}

/// Punkty łuku (środek, promień, kąty w stopniach; 0° = w prawo, 90° = w dół).
fn arc(c: (f32, f32), r: f32, a0: f32, a1: f32) -> Vec<(f32, f32)> {
    let n = (((a1 - a0).abs() / 10.0).ceil() as usize).max(2);
    (0..=n)
        .map(|i| {
            let a = (a0 + (a1 - a0) * i as f32 / n as f32).to_radians();
            (c.0 + r * a.cos(), c.1 + r * a.sin())
        })
        .collect()
}

/// Gotowa ikona w prostokącie (siatka 32 × 32), kreską w kolorze `color`.
pub fn paint_builtin(painter: &egui::Painter, rect: Rect, key: &str, color: Color32) {
    if !builtin().iter().any(|(k, _)| *k == key) || key == "bolt" {
        icons::draw(painter, rect, Icon::Macro);
        return;
    }
    let k = rect.width().min(rect.height()) / 32.0;
    let o = rect.center() - egui::vec2(16.0 * k, 16.0 * k);
    let p = |x: f32, y: f32| Pos2::new(o.x + x * k, o.y + y * k);
    let st = Stroke::new((2.2 * k).max(1.2), color);
    let line = |pts: &[(f32, f32)]| {
        painter.add(egui::Shape::line(pts.iter().map(|&(x, y)| p(x, y)).collect(), st));
    };
    let rrect = |x: f32, y: f32, w: f32, h: f32, r: f32| {
        painter.rect_stroke(Rect::from_min_size(p(x, y), egui::vec2(w * k, h * k)), r * k, st, egui::StrokeKind::Middle);
    };
    let circle = |x: f32, y: f32, r: f32| {
        painter.circle_stroke(p(x, y), r * k, st);
    };
    let dot = |x: f32, y: f32, r: f32| {
        painter.circle_filled(p(x, y), r * k, color);
    };
    match key {
        "park" => {
            rrect(5.0, 4.0, 22.0, 24.0, 4.0);
            let mut pts = vec![(12.0, 23.0), (12.0, 10.0), (18.0, 10.0)];
            pts.extend(arc((18.0, 14.0), 4.0, -90.0, 90.0));
            pts.push((12.0, 18.0));
            line(&pts);
        }
        "zup" => {
            line(&[(6.0, 5.0), (26.0, 5.0)]);
            line(&[(16.0, 27.0), (16.0, 10.0)]);
            line(&[(10.0, 16.0), (16.0, 10.0), (22.0, 16.0)]);
        }
        "home" => {
            line(&[(5.0, 15.0), (16.0, 6.0), (27.0, 15.0)]);
            line(&[(8.0, 13.0), (8.0, 26.0), (24.0, 26.0), (24.0, 13.0)]);
            line(&[(13.0, 26.0), (13.0, 19.0), (19.0, 19.0), (19.0, 26.0)]);
        }
        "xy0" => {
            circle(16.0, 16.0, 9.0);
            line(&[(16.0, 3.0), (16.0, 9.0)]);
            line(&[(16.0, 23.0), (16.0, 29.0)]);
            line(&[(3.0, 16.0), (9.0, 16.0)]);
            line(&[(23.0, 16.0), (29.0, 16.0)]);
            dot(16.0, 16.0, 2.5);
        }
        "vacuum" => {
            let mut pts = vec![(6.0, 25.0), (20.0, 25.0)];
            pts.extend(arc((20.0, 20.0), 5.0, 90.0, 0.0));
            pts.push((25.0, 9.0));
            line(&pts);
            rrect(21.0, 4.0, 8.0, 6.0, 1.5);
            line(&[(4.0, 25.0), (4.0, 28.0), (12.0, 28.0), (12.0, 25.0)]);
            line(&[(10.0, 21.0), (10.0, 19.0), (13.0, 17.0), (13.0, 15.0)]);
        }
        "spindle" => {
            rrect(10.0, 3.0, 12.0, 11.0, 2.0);
            line(&[(13.0, 14.0), (19.0, 14.0), (18.0, 19.0), (14.0, 19.0), (13.0, 14.0)]);
            line(&[(16.0, 19.0), (16.0, 28.0)]);
            line(&[(5.0, 9.0), (8.0, 5.0)]);
            line(&[(27.0, 9.0), (24.0, 5.0)]);
        }
        "motor" => {
            rrect(6.0, 10.0, 20.0, 17.0, 2.0);
            circle(16.0, 18.5, 4.0);
            line(&[(16.0, 10.0), (16.0, 4.0)]);
            for (x, y) in [(9.5, 13.5), (22.5, 13.5), (9.5, 23.5), (22.5, 23.5)] {
                dot(x, y, 1.0);
            }
        }
        "probe" => {
            line(&[(16.0, 3.0), (16.0, 17.0)]);
            line(&[(12.0, 13.0), (16.0, 18.0), (20.0, 13.0)]);
            rrect(6.0, 22.0, 20.0, 5.0, 1.0);
        }
        "light" => {
            // bańka: łuk przez górę od (11,20) do (21,20), środek (16, 13.76), r = 8
            let mut pts = arc((16.0, 13.76), 8.0, 128.7, 411.3);
            pts.extend([(21.0, 23.0), (11.0, 23.0), (11.0, 20.0)]);
            line(&pts);
            line(&[(12.0, 27.0), (20.0, 27.0)]);
        }
        "coolant" => {
            let mut pts = vec![(16.0, 4.0), (8.0, 19.0)];
            pts.extend(arc((16.0, 19.0), 8.0, 180.0, 0.0));
            pts.push((16.0, 4.0));
            line(&pts);
        }
        "tool" => {
            // klucz: trzonek i otwarty łeb
            painter.line_segment([p(8.0, 25.0), p(18.0, 15.0)], Stroke::new((3.2 * k).max(1.6), color));
            // łeb otwarty w prawo w górę (naprzeciw trzonka)
            line(&arc((22.0, 10.0), 6.0, -10.0, 280.0));
        }
        "timer" => {
            circle(16.0, 18.0, 10.0);
            line(&[(16.0, 18.0), (16.0, 12.0)]);
            line(&[(12.0, 4.0), (20.0, 4.0)]);
            line(&[(16.0, 4.0), (16.0, 8.0)]);
        }
        "gear" => {
            circle(16.0, 16.0, 4.0);
            for s in [
                [(16.0, 3.0), (16.0, 7.0)],
                [(16.0, 25.0), (16.0, 29.0)],
                [(3.0, 16.0), (7.0, 16.0)],
                [(25.0, 16.0), (29.0, 16.0)],
                [(7.0, 7.0), (10.0, 10.0)],
                [(22.0, 22.0), (25.0, 25.0)],
                [(7.0, 25.0), (10.0, 22.0)],
                [(22.0, 10.0), (25.0, 7.0)],
            ] {
                line(&s);
            }
        }
        "power" => {
            line(&arc((16.0, 17.0), 10.0, -55.0, 235.0));
            line(&[(16.0, 4.0), (16.0, 15.0)]);
        }
        _ => {}
    }
}

/// Tekstury własnych ikon (nazwa pliku → obrazek; `None` = nie dało się wczytać).
fn textures() -> &'static Mutex<HashMap<String, Option<egui::TextureHandle>>> {
    static T: OnceLock<Mutex<HashMap<String, Option<egui::TextureHandle>>>> = OnceLock::new();
    T.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Obrazek PNG albo SVG jako tekstura (SVG rysowany w 128 × 128).
fn load_image(path: &std::path::Path) -> Option<egui::ColorImage> {
    let data = std::fs::read(path).ok()?;
    let is_svg = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg"));
    if is_svg {
        let tree = resvg::usvg::Tree::from_data(&data, &resvg::usvg::Options::default(), &resvg::usvg::Resolvers::default()).ok()?;
        let size = tree.size();
        let side = 128u32;
        let scale = side as f32 / size.width().max(size.height()).max(1.0);
        let mut pixmap = resvg::tiny_skia::Pixmap::new(side, side)?;
        let dx = (side as f32 - size.width() * scale) / 2.0;
        let dy = (side as f32 - size.height() * scale) / 2.0;
        resvg::render(&tree, resvg::tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, dx, dy), &mut pixmap.as_mut());
        Some(egui::ColorImage::from_rgba_premultiplied([side as usize, side as usize], pixmap.data()))
    } else {
        let img = image::load_from_memory(&data).ok()?.to_rgba8();
        let size = [img.width() as usize, img.height() as usize];
        Some(egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
    }
}

fn texture(ctx: &egui::Context, file: &str) -> Option<egui::TextureHandle> {
    let mut map = textures().lock().ok()?;
    map.entry(file.to_string())
        .or_insert_with(|| {
            let path = storage::macro_icons_dir()?.join(file);
            let img = load_image(&path)?;
            Some(ctx.load_texture(format!("macro-icon-{file}"), img, egui::TextureOptions::LINEAR))
        })
        .clone()
}

/// Ikona makra w prostokącie: własny obrazek albo gotowa ikona (`color` — kreska gotowych).
pub fn paint(ui: &egui::Ui, painter: &egui::Painter, rect: Rect, icon: &str, color: Color32) {
    if let Some(file) = icon.strip_prefix("file:") {
        if let Some(t) = texture(ui.ctx(), file) {
            let s = t.size_vec2();
            let k = (rect.width() / s.x).min(rect.height() / s.y);
            let r = Rect::from_center_size(rect.center(), s * k);
            painter.image(t.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            return;
        }
    }
    paint_builtin(painter, rect, icon, color);
}

/// Kopiuje wybrany obrazek do katalogu ikon; zwraca wartość pola `icon` („file:…”).
pub fn import(src: &std::path::Path) -> Result<String, String> {
    let dir = storage::macro_icons_dir().ok_or_else(|| tr!("brak katalogu ustawień").to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    if load_image(src).is_none() {
        return Err(tr!("To nie jest obrazek PNG ani SVG, który da się odczytać.").into());
    }
    let stem: String = src
        .file_stem()
        .map(|s| s.to_string_lossy().chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect())
        .unwrap_or_else(|| "ikona".into());
    let ext = src.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_else(|| "png".into());
    let mut name = format!("{stem}.{ext}");
    let mut n = 2;
    // ten sam plik wybrany drugi raz — bez kopii; inny o tej samej nazwie — nowa nazwa
    while dir.join(&name).exists() && std::fs::read(dir.join(&name)).ok() != std::fs::read(src).ok() {
        name = format!("{stem}-{n}.{ext}");
        n += 1;
    }
    std::fs::copy(src, dir.join(&name)).map_err(|e| e.to_string())?;
    textures().lock().map_err(|e| e.to_string())?.remove(&name);
    Ok(format!("file:{name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_and_png_icons_load() {
        let dir = std::env::temp_dir().join(format!("millwise-icons-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let svg = dir.join("a.svg");
        std::fs::write(&svg, r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 16"><rect x="1" y="1" width="30" height="14" fill="#fff"/></svg>"##).unwrap();
        let img = load_image(&svg).expect("SVG");
        assert_eq!(img.size, [128, 128]);
        // prostokąt 2:1 wyśrodkowany: góra pusta, środek wypełniony
        assert_eq!(img.pixels[10 * 128 + 64].a(), 0);
        assert!(img.pixels[64 * 128 + 64].a() > 200);
        let png = dir.join("b.png");
        image::RgbaImage::from_pixel(8, 4, image::Rgba([255, 0, 0, 255])).save(&png).unwrap();
        assert_eq!(load_image(&png).expect("PNG").size, [8, 4]);
        let txt = dir.join("c.png");
        std::fs::write(&txt, b"nie obrazek").unwrap();
        assert!(load_image(&txt).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
