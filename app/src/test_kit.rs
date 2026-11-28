//! Zestaw testów na prawdziwej maszynie: projekty, modele STL i G-code dla frezów
//! 3 mm (płaski i kulowy) z biblioteki narzędzi użytkownika, na piance.
//!
//! `MILLWISE_TEST_KIT=katalog cargo test -p millwise make_test_kit -- --ignored --nocapture`

use crate::doc::{ClipItem, Document, FlipAxis, TwoSided};
use crate::model3d::Model3D;
use cam_geom::{Contour, Vec2, Vertex};
use cam_ops::{
    CutParams, DrillParams, EngraveParams, Entry, Finish3DParams, Finish3DStrategy, OpKind, Operation, PocketParams,
    PocketStrategy, ProfileParams, ProfileSide, Rough3DParams, Side, Tool, ToolKind, ToolLibrary,
};
use cam_post::Machine;
use std::fmt::Write as _;

type Tri = [[f32; 3]; 3];

/// Bryła z dwóch map wysokości na siatce `cell`: góra `top`, spód `bot`, tylko komórki
/// `solid` (ich środki); boki pionowe tam, gdzie sąsiad jest pusty.
fn heightfield(
    w: f64,
    h: f64,
    cell: f64,
    solid: &dyn Fn(f64, f64) -> bool,
    top: &dyn Fn(f64, f64) -> f64,
    bot: &dyn Fn(f64, f64) -> f64,
) -> Vec<Tri> {
    let nx = (w / cell).round() as isize;
    let ny = (h / cell).round() as isize;
    let on = |i: isize, j: isize| i >= 0 && j >= 0 && i < nx && j < ny && solid((i as f64 + 0.5) * cell, (j as f64 + 0.5) * cell);
    let p = |i: isize, j: isize, z: &dyn Fn(f64, f64) -> f64| {
        let (x, y) = (i as f64 * cell, j as f64 * cell);
        [x as f32, y as f32, z(x, y) as f32]
    };
    let mut t = Vec::new();
    for j in 0..ny {
        for i in 0..nx {
            if !on(i, j) {
                continue;
            }
            let (a, b, c, d) = (p(i, j, top), p(i + 1, j, top), p(i + 1, j + 1, top), p(i, j + 1, top));
            t.push([a, b, c]);
            t.push([a, c, d]);
            let (a, b, c, d) = (p(i, j, bot), p(i + 1, j, bot), p(i + 1, j + 1, bot), p(i, j + 1, bot));
            t.push([a, c, b]);
            t.push([a, d, c]);
            let edges = [((i, j), (i + 1, j), (0, -1)), ((i + 1, j), (i + 1, j + 1), (1, 0)), ((i + 1, j + 1), (i, j + 1), (0, 1)), ((i, j + 1), (i, j), (-1, 0))];
            for ((i0, j0), (i1, j1), (di, dj)) in edges {
                if on(i + di, j + dj) {
                    continue;
                }
                let (u0, u1, l0, l1) = (p(i0, j0, top), p(i1, j1, top), p(i0, j0, bot), p(i1, j1, bot));
                t.push([l0, l1, u1]);
                t.push([l0, u1, u0]);
            }
        }
    }
    t
}

fn poly(pts: &[(f64, f64)]) -> Contour {
    let mut c = Contour::new(true);
    c.verts = pts.iter().map(|&(x, y)| Vertex::new(x, y, 0.0)).collect();
    c
}

fn open(pts: &[(f64, f64)]) -> Contour {
    let mut c = poly(pts);
    c.closed = false;
    c
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour {
    poly(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
}

struct Kit {
    lib: ToolLibrary,
    machine: Machine,
    flat: Tool,
    ball: Tool,
    flat6: Option<Tool>,
    dir: std::path::PathBuf,
    report: String,
}

impl Kit {
    /// Parametry na piankę (posuw w granicach maszyny).
    fn cut(&self, tool: &Tool, depth: f64, step: f64) -> CutParams {
        let mut c = CutParams { depth, safe_z: self.machine.safe_z, ..Default::default() };
        c.apply_tool(tool, "Drewno");
        c.feed = 1500.0_f64.min(self.machine.max_feed_xy);
        c.plunge_feed = 500.0_f64.min(self.machine.max_feed_z);
        c.rpm = 16000.0_f64.clamp(self.machine.rpm_min, self.machine.rpm_max.max(self.machine.rpm_min));
        c.step_down = step;
        c
    }

    fn op(&self, name: &str, side: Side, kind: OpKind, tool: &Tool, cut: CutParams, contours: Vec<usize>) -> Operation {
        Operation { name: name.into(), side, enabled: true, kind, tool_id: tool.id, cut, contours }
    }

    fn new_doc() -> Document {
        let mut d = Document::default();
        d.finish_load();
        d.background3d = false;
        d
    }

    fn add(d: &mut Document, layer: &str, cs: Vec<Contour>) -> Vec<usize> {
        let first = d.contours.len();
        let items: Vec<ClipItem> = cs.into_iter().map(|contour| ClipItem { contour, layer: layer.into(), source: "Test".into() }).collect();
        let n = items.len();
        d.add_contours(&items, Vec2::ZERO);
        (first..first + n).collect()
    }

    fn model(d: &mut Document, name: &str, tris: Vec<Tri>) {
        d.set_model(Model3D::new(name.into(), cam_io::Mesh { tris }, 1.0));
    }

    /// Przelicza, zapisuje projekt, STL i G-code; dopisuje czasy i ostrzeżenia do raportu.
    fn finish(&mut self, d: &mut Document, stem: &str, gcode: bool) {
        d.regenerate(&self.lib, Some(&self.machine));
        let _ = writeln!(self.report, "\n## {stem}");
        let mut total = 0.0;
        for (op, c) in d.ops.iter().zip(&d.op_cache) {
            let c = c.as_ref().expect("ścieżka");
            total += c.minutes;
            let _ = writeln!(self.report, "- {} [{:?}] T{} — {:.1} min, {} ruchów", op.name, op.side, self.lib.get(op.tool_id).map_or(0, |t| t.number), c.minutes, c.result.toolpath.moves.len());
            let pl = c.result.toolpath.polyline(0.01);
            let feed: Vec<_> = pl.iter().filter(|(_, r)| !r).map(|(p, _)| *p).collect();
            if let (Some(zmin), true) = (feed.iter().map(|p| p.z).reduce(f64::min), std::env::var_os("KIT_DEBUG").is_some()) {
                let (x0, x1) = feed.iter().fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p.x), a.1.max(p.x)));
                let (y0, y1) = feed.iter().fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p.y), a.1.max(p.y)));
                let _ = writeln!(self.report, "  - XY {x0:.1}..{x1:.1} × {y0:.1}..{y1:.1}, Z min {zmin:.2}");
            }
            for w in &c.result.warnings {
                let _ = writeln!(self.report, "  - ostrzeżenie: {w}");
            }
        }
        let _ = writeln!(self.report, "- razem {:.1} min", total);
        let path = self.dir.join(format!("{stem}.millwise"));
        crate::storage::save_project(d, &self.lib, &path).unwrap();
        if let Some(m) = &d.stock.model {
            std::fs::write(self.dir.join(format!("{stem}.stl")), m.mesh.to_binary()).unwrap();
        }
        if gcode {
            let ext = self.machine.extension().to_string();
            for (suffix, text) in d.gcode(&self.lib, &self.machine).unwrap() {
                let name = if suffix.is_empty() { format!("{stem}.{ext}") } else { format!("{stem}_{suffix}.{ext}") };
                let text = text.replacen("Millwise - program", &format!("Millwise - {stem}"), 1);
                std::fs::write(self.dir.join(&name), text).unwrap();
                let _ = writeln!(self.report, "- plik: {name}");
            }
        }
    }
}

/// Model do testów 3D: płyta 49 × 36 (3 mm) z kopułą (do 9 mm) i płaskowyżem (7 mm)
/// przeciętym wąskim rowkiem; między kopułą a płaskowyżem wąska dolina.
fn relief_tile() -> Vec<Tri> {
    let top = |x: f64, y: f64| {
        let mut z: f64 = 3.0;
        let (dx, dy) = (x - 14.0, y - 18.0);
        let r = 12.0;
        let d2 = dx * dx + dy * dy;
        if d2 < r * r {
            z = z.max(3.0 + (r * r - d2).sqrt() - (r - 6.0));
        }
        let plateau = (29.0..=46.0).contains(&x) && (4.0..=32.0).contains(&y) && !(16.0..=20.0).contains(&y);
        if plateau {
            z = z.max(7.0);
        }
        z
    };
    heightfield(49.0, 36.0, 0.5, &|_, _| true, &top, &|_, _| 0.0)
}

#[test]
#[ignore]
fn make_test_kit() {
    let Some(dir) = std::env::var_os("MILLWISE_TEST_KIT").map(std::path::PathBuf::from) else { return };
    std::fs::create_dir_all(&dir).unwrap();
    let (lib, _) = crate::storage::load_tools();
    let (machines, _) = crate::storage::load_machines();
    let machine = machines.active().cloned().unwrap_or_default();
    let find = |kind: fn(&ToolKind) -> bool, dia: f64| lib.tools.iter().find(|t| kind(&t.kind) && (t.diameter - dia).abs() < 1e-6).cloned();
    let flat = find(|k| matches!(k, ToolKind::FlatEnd), 3.0).expect("frez płaski 3 mm");
    let ball = find(|k| matches!(k, ToolKind::BallEnd), 3.0).expect("frez kulowy 3 mm");
    let flat6 = lib.tools.iter().find(|t| matches!(t.kind, ToolKind::FlatEnd) && (t.diameter - 6.0).abs() < 1e-6 && t.name.starts_with("Frez płaski")).cloned().or_else(|| find(|k| matches!(k, ToolKind::FlatEnd), 6.0));
    let mut k = Kit { lib, machine, flat, ball, flat6, dir, report: String::new() };
    let _ = writeln!(k.report, "Maszyna: {} | płaski T{} {} | kulowy T{} {}", k.machine.name, k.flat.number, k.flat.name, k.ball.number, k.ball.name);
    let (flat, ball) = (k.flat.clone(), k.ball.clone());

    // ---------- 01: wymiary 2D ----------
    {
        let mut d = Kit::new_doc();
        let a = Kit::add(&mut d, "KIESZEN", vec![rect(0.0, 0.0, 56.0, 40.0), rect(10.0, 10.0, 46.0, 30.0)]);
        let b = Kit::add(&mut d, "KLOCEK", vec![rect(64.0, 2.0, 100.0, 38.0), rect(72.0, 10.0, 92.0, 30.0)]);
        let c = Kit::add(&mut d, "OTWOR", vec![rect(108.0, 12.0, 132.0, 28.0)]);
        let h = Kit::add(&mut d, "OTWORY", vec![Contour::circle(Vec2::new(140.0, 10.0), 2.0), Contour::circle(Vec2::new(140.0, 28.0), 3.0)]);
        d.stock.thickness = 20.0;
        d.place_at_origin();
        let pocket = |finish: Option<f64>, leave: f64| PocketParams { finish, stock_to_leave: leave, ..Default::default() };
        let o = k.op("Kieszeń z wyspą 56x40 / 36x20", Side::A, OpKind::Pocket(pocket(Some(0.2), 0.0)), &flat, k.cut(&flat, 4.0, 4.0), a.clone());
        d.add_op(o);
        let o = k.op("Wybranie wokół klocka", Side::A, OpKind::Pocket(pocket(None, 0.5)), &flat, k.cut(&flat, 6.0, 3.0), b.clone());
        d.add_op(o);
        let prof = |side, corners| ProfileParams { side, finish: Some(0.2), corners, ..Default::default() };
        let o = k.op("Klocek 20x20 (profil zewn.)", Side::A, OpKind::Profile(prof(ProfileSide::Outside, false)), &flat, k.cut(&flat, 6.0, 3.0), vec![b[1]]);
        d.add_op(o);
        let o = k.op("Otwór 24x16 z uszkami (profil wewn.)", Side::A, OpKind::Profile(prof(ProfileSide::Inside, true)), &flat, k.cut(&flat, 6.0, 3.0), c);
        d.add_op(o);
        let o = k.op("Otwory Ø4 i Ø6 (helisa)", Side::A, OpKind::Drill(DrillParams { peck: None, helix: true }), &flat, k.cut(&flat, 6.0, 1.5), h);
        d.add_op(o);
        k.finish(&mut d, "01-2D-wymiary", true);
    }

    // ---------- 02: kieszeń HSM i dla porównania offsetowa ----------
    {
        let shape = |dx: f64| {
            let p = [(0.0, 0.0), (26.0, 0.0), (26.0, 16.0), (34.0, 16.0), (34.0, 0.0), (60.0, 0.0), (60.0, 40.0), (34.0, 40.0), (34.0, 23.0), (26.0, 23.0), (26.0, 40.0), (0.0, 40.0)];
            let p: Vec<(f64, f64)> = p.iter().map(|&(x, y)| (x + dx, y)).collect();
            vec![poly(&p), Contour::circle(Vec2::new(13.0 + dx, 20.0), 6.0)]
        };
        let mut d = Kit::new_doc();
        let a = Kit::add(&mut d, "HSM", shape(0.0));
        let b = Kit::add(&mut d, "OFFSET", shape(70.0));
        d.stock.thickness = 20.0;
        d.place_at_origin();
        let hsm = PocketParams { strategy: PocketStrategy::Adaptive, stepover: 0.12, ..Default::default() };
        let o = k.op("Kieszeń HSM (głęb. 6 jednym poziomem)", Side::A, OpKind::Pocket(hsm), &flat, k.cut(&flat, 6.0, 6.0), a);
        d.add_op(o);
        let off = PocketParams { stepover: 0.45, ..Default::default() };
        let o = k.op("Kieszeń offsetowa (porównanie)", Side::A, OpKind::Pocket(off), &flat, k.cut(&flat, 6.0, 3.0), b);
        d.add_op(o);
        k.finish(&mut d, "02-kieszen-HSM", true);
    }

    // ---------- 03–06: model 3D ----------
    let tile = |strategy_rough: PocketStrategy, k: &Kit| {
        let mut d = Kit::new_doc();
        Kit::model(&mut d, "plytka-3d.stl", relief_tile());
        d.stock.thickness = 20.0;
        d.place_at_origin();
        let r = Rough3DParams { strategy: strategy_rough, stepover: if strategy_rough == PocketStrategy::Adaptive { 0.25 } else { 0.45 }, allowance: 0.3, ..Default::default() };
        let name = if strategy_rough == PocketStrategy::Adaptive { "Zgrubna 3D HSM" } else { "Zgrubna 3D" };
        // HSM: mały krok w bok, za to głębiej (pełna długość ostrzy pracuje)
        let step = if strategy_rough == PocketStrategy::Adaptive { 4.5 } else { 3.0 };
        let o = k.op(name, Side::A, OpKind::Rough3D(r), &k.flat, k.cut(&k.flat, 9.0, step), vec![]);
        d.add_op(o);
        d
    };
    let fin = |s: Finish3DStrategy, stepover: f64| Finish3DParams { strategy: s, stepover, ..Default::default() };
    {
        let mut d = tile(PocketStrategy::Offset, &k);
        let o = k.op("Wykańczająca równoległa", Side::A, OpKind::Finish3D(fin(Finish3DStrategy::Raster, 0.15)), &ball, k.cut(&ball, 9.0, 9.0), vec![]);
        d.add_op(o);
        k.finish(&mut d, "03-3D-zgrubna-rownolegla", true);
    }
    {
        let mut d = tile(PocketStrategy::Adaptive, &k);
        let o = k.op("Wykańczająca łączona", Side::A, OpKind::Finish3D(fin(Finish3DStrategy::Combined, 0.15)), &ball, k.cut(&ball, 9.0, 9.0), vec![]);
        d.add_op(o);
        k.finish(&mut d, "04-3D-HSM-laczona", true);
    }
    {
        let mut d = tile(PocketStrategy::Offset, &k);
        let o = k.op("Stały grzbiet", Side::A, OpKind::Finish3D(fin(Finish3DStrategy::Scallop, 0.15)), &ball, k.cut(&ball, 9.0, 9.0), vec![]);
        d.add_op(o);
        let o = k.op("Ołówkowa", Side::A, OpKind::Finish3D(fin(Finish3DStrategy::Pencil, 0.15)), &ball, k.cut(&ball, 9.0, 9.0), vec![]);
        d.add_op(o);
        k.finish(&mut d, "05-3D-staly-grzbiet-olowkowa", true);
    }
    if let Some(f6) = k.flat6.clone() {
        let mut d = Kit::new_doc();
        Kit::model(&mut d, "plytka-3d.stl", relief_tile());
        d.stock.thickness = 20.0;
        d.place_at_origin();
        let r = Rough3DParams { stepover: 0.45, allowance: 0.3, ..Default::default() };
        let o = k.op("Zgrubna 3D frezem 6 mm", Side::A, OpKind::Rough3D(r), &f6, k.cut(&f6, 9.0, 3.0), vec![]);
        d.add_op(o);
        let r = Rough3DParams { stepover: 0.45, allowance: 0.3, rest_tool: Some(f6.id), ..Default::default() };
        let o = k.op("Resztki frezem 3 mm", Side::A, OpKind::Rough3D(r), &flat, k.cut(&flat, 9.0, 3.0), vec![]);
        d.add_op(o);
        k.finish(&mut d, "06-3D-resztki-6mm-i-3mm", true);
    }

    // ---------- 07: grawer po powierzchni łukowatej deski ----------
    {
        let mut d = Kit::new_doc();
        let arch = |x: f64, _y: f64| 2.0 + 5.0 * (1.0 - ((x - 35.0) / 35.0).powi(2));
        Kit::model(&mut d, "deska-luk.stl", heightfield(70.0, 36.0, 0.5, &|_, _| true, &arch, &|_, _| 0.0));
        let line = open(&[(4.0, 7.0), (66.0, 7.0)]);
        let zig: Vec<(f64, f64)> = (0..=12).map(|i| (5.0 + i as f64 * 5.0, if i % 2 == 0 { 13.0 } else { 20.0 })).collect();
        // krzywe w układzie modelu (model leży w zerze rysunku, zanim przesunie się półfabrykat)
        let fp = d.stock.model.as_ref().unwrap().footprint();
        let mut cs = vec![line, open(&zig), Contour::circle(Vec2::new(35.0, 28.0), 5.0)];
        for c in &mut cs {
            c.translate(fp.min - Vec2::ZERO);
        }
        let g = Kit::add(&mut d, "GRAWER", cs);
        d.stock.thickness = 20.0;
        d.place_at_origin();
        let r = Rough3DParams { stepover: 0.45, allowance: 0.3, ..Default::default() };
        let o = k.op("Zgrubna 3D", Side::A, OpKind::Rough3D(r), &flat, k.cut(&flat, 7.0, 3.5), vec![]);
        d.add_op(o);
        let o = k.op("Wykańczająca równoległa", Side::A, OpKind::Finish3D(fin(Finish3DStrategy::Raster, 0.2)), &ball, k.cut(&ball, 7.0, 7.0), vec![]);
        d.add_op(o);
        let e = EngraveParams { on_model: true, entry: Entry::Plunge, ..Default::default() };
        let o = k.op("Grawer po powierzchni (0,6 mm)", Side::A, OpKind::Engrave(e), &ball, k.cut(&ball, 0.6, 0.6), g);
        d.add_op(o);
        k.finish(&mut d, "07-grawer-po-powierzchni", true);
    }

    // ---------- 08: ostrzeżenie o ocieraniu chwytu (tylko w programie) ----------
    {
        let mut d = Kit::new_doc();
        let post = |x: f64, y: f64| if (10.0..=20.0).contains(&x) && (10.0..=20.0).contains(&y) { 20.0 } else { 2.0 };
        Kit::model(&mut d, "slupek.stl", heightfield(30.0, 30.0, 0.5, &|_, _| true, &post, &|_, _| 0.0));
        d.place_at_origin();
        // frez grawerski: chwyt (Ø3,175) szerszy niż stożek na końcu ostrzy (5 mm)
        let eng = k.lib.tools.iter().find(|t| matches!(t.kind, ToolKind::Engraver { .. })).cloned().expect("frez grawerski");
        let o = k.op("Wykańczająca łączona do 18 mm", Side::A, OpKind::Finish3D(fin(Finish3DStrategy::Combined, 0.05)), &eng, k.cut(&eng, 18.0, 18.0), vec![]);
        d.add_op(o);
        k.finish(&mut d, "08-ostrzezenie-chwyt", false);
    }

    // ---------- 09: obróbka dwustronna ----------
    {
        // płytka 60 × 40 × 16: z góry miseczka, od spodu rowek pod nią, na wylot okno 12 × 12;
        // obróbka w granicy płytki — płytka zostaje w piance dookoła (wyciąć potem nożem)
        let solid = |x: f64, y: f64| !((40.0..52.0).contains(&x) && (14.0..26.0).contains(&y));
        let top = |x: f64, y: f64| {
            let (dx, dy) = (x - 18.0, y - 20.0);
            let (rs, depth) = (20.0, 4.0);
            let d2 = dx * dx + dy * dy;
            let dish = if d2 < rs * rs { (rs * rs - d2).sqrt() - (rs - depth) } else { 0.0 };
            16.0 - dish.max(0.0)
        };
        let bot = |x: f64, _y: f64| {
            let dx = x - 18.0;
            if dx.abs() < 4.0 { (16.0 - dx * dx).sqrt() * 0.75 } else { 0.0 }
        };
        let mut d = Kit::new_doc();
        Kit::model(&mut d, "plytka-dwustronna.stl", heightfield(60.0, 40.0, 0.5, &solid, &top, &bot));
        let fp = d.stock.model.as_ref().unwrap().footprint();
        let edge = Kit::add(&mut d, "GRANICA", vec![rect(fp.min.x, fp.min.y, fp.max.x, fp.max.y)]);
        d.stock.margin = 0.0;
        d.place_at_origin();
        let sb = d.stock_box().unwrap();
        d.stock.two_sided = Some(TwoSided { axis: FlipAxis::Y, pos: sb.center().x, pin_diameter: 4.0, pin_extra: 2.0, pin_gap: 8.0 });
        let [p0, p1] = d.pin_centers().unwrap();
        let pins = Kit::add(&mut d, "KOŁKI", vec![Contour::circle(p0, 2.0), Contour::circle(p1, 2.0)]);
        let t = d.stock.thickness;
        let o = k.op("Kołki ustalające Ø4", Side::A, OpKind::Drill(DrillParams { peck: None, helix: true }), &flat, k.cut(&flat, t + 2.0, 1.5), pins);
        d.add_op(o);
        for side in [Side::A, Side::B] {
            let s = if side == Side::A { "A" } else { "B" };
            let r = Rough3DParams { stepover: 0.45, allowance: 0.3, ..Default::default() };
            let o = k.op(&format!("Zgrubna 3D - strona {s}"), side, OpKind::Rough3D(r), &flat, k.cut(&flat, 10.0, 2.5), edge.clone());
            d.add_op(o);
            let o = k.op(&format!("Wykańczająca - strona {s}"), side, OpKind::Finish3D(fin(Finish3DStrategy::Raster, 0.15)), &ball, k.cut(&ball, 10.0, 10.0), edge.clone());
            d.add_op(o);
        }
        k.finish(&mut d, "09-dwustronna", true);
        let _ = writeln!(k.report, "- grubość płyty {t} mm, kołki ({:.1}, {:.1}) i ({:.1}, {:.1})", p0.x, p0.y, p1.x, p1.y);
    }

    println!("{}", k.report);
    std::fs::write(k.dir.join("raport.txt"), &k.report).unwrap();
}
