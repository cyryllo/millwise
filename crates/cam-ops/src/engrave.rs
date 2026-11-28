//! Grawer / prowadzenie po linii: środek narzędzia na linii albo narzędzie
//! z lewej / prawej strony linii (offset o promień).

use cam_i18n::tr;
use crate::operation::{order_inside_first, start_near, CutParams, EngraveParams, EngraveSide, OpResult};
use crate::path::z_levels;
use crate::profile::{cut_closed, cut_open};
use crate::tool::Tool;
use crate::toolpath::P3;
use cam_geom::{Contour, Vec2};
use cavalier_contours::polyline::PlineSource;

/// Linie narzędzia dla krzywej: na niej albo obok (z lewej / prawej o promień).
fn tool_paths(c: &Contour, i: usize, p: &EngraveParams, tool: &Tool, res: &mut OpResult) -> Vec<Contour> {
    match p.side {
        EngraveSide::Center => vec![c.clone()],
        side => {
            // cavalier: dodatni offset = w lewo od kierunku krzywej
            let r = tool.radius();
            let d = if side == EngraveSide::Left { r } else { -r };
            let out: Vec<Contour> = c.to_cavc().parallel_offset(d).iter().map(Contour::from_cavc).collect();
            if out.is_empty() {
                res.warnings.push(tr!("Krzywa #{}: brak miejsca na narzędzie po tej stronie", i + 1));
            }
            out
        }
    }
}

/// Grawer po powierzchni modelu 3D: w każdym punkcie linii narzędzie schodzi
/// na zadaną głębokość pod powierzchnię modelu (tam, gdzie modelu nie ma — pod
/// górę półfabrykatu). Krok w dół jak zwykle, liczony od powierzchni.
pub(crate) fn on_surface(cut: &CutParams, p: &EngraveParams, tool: &Tool, contours: &[Contour], m: &crate::rough3d::ModelInput, res: &mut OpResult) {
    let h = m.heights;
    let ds = (h.cell * 2.0).clamp(0.05, 0.25);
    let tol = (h.cell * 0.25).max(0.005);
    // głębokości pod powierzchnią: krok w dół aż do pełnej głębokości
    let depths: Vec<f64> = z_levels(0.0, -cut.depth, cut.step_down).into_iter().map(|z| -z).collect();
    let surface = |q: Vec2| h.height_at(q).unwrap_or(cut.top_z);
    let mut over_top = false;
    for i in order_inside_first(contours) {
        for mut path in tool_paths(&contours[i], i, p, tool, res) {
            let pos = res.toolpath.pos().map_or(Vec2::ZERO, |q| q.xy());
            start_near(&mut path, pos, false);
            // gęste punkty linii (zamknięta — z powrotem do początku)
            let flat = path.flatten(0.01);
            let mut pts: Vec<Vec2> = Vec::new();
            let n = flat.len();
            let segs = if path.closed { n } else { n.saturating_sub(1) };
            for k in 0..segs {
                let (a, b) = (flat[k], flat[(k + 1) % n]);
                let steps = (a.distance(b) / ds).ceil().max(1.0) as usize;
                for s in 0..steps {
                    pts.push(a.lerp(b, s as f64 / steps as f64));
                }
            }
            if let Some(&last) = if path.closed { flat.first() } else { flat.last() } {
                pts.push(last);
            }
            if pts.len() < 2 {
                continue;
            }
            for &d in &depths {
                let line: Vec<P3> = pts.iter().map(|&q| P3::from_xy(q, surface(q) - d)).collect();
                over_top |= line.iter().any(|q| q.z > cut.top_z + 1e-6);
                let line = crate::finish3d::simplify3(&line, tol);
                let tp = &mut res.toolpath;
                tp.travel_to(P3::from_xy(line[0].xy(), line[0].z + d + cut.retract_clearance), cut.safe_z);
                tp.feed(line[0], cut.plunge_feed);
                for &q in &line[1..] {
                    tp.feed(q, cut.feed);
                }
            }
        }
    }
    if over_top {
        res.warnings.push(tr!("Model wystaje ponad górę półfabrykatu — narzędzie pojedzie nad Z0").into());
    }
}

pub(crate) fn generate(cut: &CutParams, p: &EngraveParams, tool: &Tool, contours: &[Contour], res: &mut OpResult) {
    let levels = z_levels(cut.top_z, cut.bottom_z(), cut.step_down);
    for i in order_inside_first(contours) {
        for mut path in tool_paths(&contours[i], i, p, tool, res) {
            let pos = res.toolpath.pos().map_or(cam_geom::Vec2::ZERO, |q| q.xy());
            start_near(&mut path, pos, false);
            if path.closed {
                cut_closed(&mut res.toolpath, &path, &levels, cut, p.entry, None, &mut res.warnings);
            } else {
                cut_open(&mut res.toolpath, &path, &levels, cut, p.entry);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::operation::*;
    use crate::tool::Tool;
    use cam_geom::{Contour, Vertex};

    fn line_op(side: EngraveSide) -> Operation {
        Operation {
            side: Side::A,
            name: "g".into(),
            enabled: true,
            kind: OpKind::Engrave(EngraveParams { side, ..Default::default() }),
            tool_id: 1,
            cut: CutParams { depth: 1.0, step_down: 1.0, ..Default::default() },
            contours: vec![0],
        }
    }

    #[test]
    fn engraving_follows_the_model_surface() {
        // pochyła powierzchnia: Z = −5 + 0,1·x na 40 × 20 mm
        let mut t = Vec::new();
        let z = |x: f32| -5.0 + 0.1 * x;
        t.push([[0.0, 0.0, z(0.0)], [40.0, 0.0, z(40.0)], [40.0, 20.0, z(40.0)]]);
        t.push([[0.0, 0.0, z(0.0)], [40.0, 20.0, z(40.0)], [0.0, 20.0, z(0.0)]]);
        let h = crate::model::ModelHeights::from_triangles(&t, 0.1).unwrap();
        let m = crate::ModelInput { heights: &h, stock: cam_geom::Aabb2 { min: cam_geom::Vec2::new(0.0, 0.0), max: cam_geom::Vec2::new(40.0, 20.0) }, ref_tool: None };
        let tool = Tool { diameter: 3.0, ..Default::default() };
        let line = Contour { verts: vec![Vertex::new(5.0, 10.0, 0.0), Vertex::new(35.0, 10.0, 0.0)], closed: false };
        let mut op = line_op(EngraveSide::Center);
        op.kind = OpKind::Engrave(EngraveParams { on_model: true, ..Default::default() });
        op.cut = CutParams { depth: 0.6, step_down: 0.3, ..Default::default() };
        assert!(needs_model(&op.kind));
        let res = generate_with_model(&op, &tool, std::slice::from_ref(&line), Some(&m));
        assert!(res.warnings.is_empty(), "{:?}", res.warnings);
        // punkty co 0,5 mm wzdłuż ruchów roboczych na linii (na pochyłej płaszczyźnie przejście
        // jest jednym prostym odcinkiem)
        let pl = res.toolpath.polyline(0.01);
        let mut pts = Vec::new();
        for w in pl.windows(2) {
            let ((a, _), (b, rapid)) = (w[0], w[1]);
            if rapid || (a.x - b.x).abs() < 1e-9 {
                continue; // dojazdy i zejścia w pionie
            }
            for k in 0..=20 {
                let t = k as f64 / 20.0;
                pts.push(crate::P3::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t, a.z + (b.z - a.z) * t));
            }
        }
        assert!(pts.len() > 10);
        // dwa przejścia (0,3 i 0,6 mm pod powierzchnią), każde równoległe do powierzchni
        let below: Vec<f64> = pts.iter().map(|p| (-5.0 + 0.1 * p.x) - p.z).collect();
        for d in &below {
            assert!((d - 0.3).abs() < 0.02 || (d - 0.6).abs() < 0.02, "głębokość pod powierzchnią {d}");
        }
        assert!(below.iter().any(|d| (d - 0.6).abs() < 0.02));
        // bez modelu: ostrzeżenie, bez ścieżki
        let none = generate_with_model(&op, &tool, std::slice::from_ref(&line), None);
        assert!(!none.warnings.is_empty());
    }

    #[test]
    fn left_and_right_offset_open_line() {
        let tool = Tool { diameter: 4.0, ..Default::default() };
        let line = Contour { verts: vec![Vertex::new(0.0, 0.0, 0.0), Vertex::new(50.0, 0.0, 0.0)], closed: false };
        for (side, y) in [(EngraveSide::Left, 2.0), (EngraveSide::Right, -2.0), (EngraveSide::Center, 0.0)] {
            let res = generate(&line_op(side), &tool, std::slice::from_ref(&line));
            let cutting: Vec<_> = res.toolpath.polyline(0.01).into_iter().filter(|(p, r)| !r && p.z < -0.5).collect();
            assert!(!cutting.is_empty());
            assert!(cutting.iter().all(|(p, _)| (p.y - y).abs() < 1e-6), "{side:?}: {:?}", cutting[0]);
        }
    }
}
