//! Kieszeń HSM ze stałym opasaniem freza (adaptacyjna, trochoidalna).
//!
//! Kieszeń jest rasteryzowana; dokładna transformata odległości daje obszar, w
//! którym może stać środek freza, i materiał, który w ogóle da się zebrać. Frez
//! idzie małymi krokami: w każdym kroku spośród kierunków od „w stronę pustego” do
//! „w materiał” wybierany jest pierwszy, w którym zbierany materiał osiąga zadane
//! opasanie (przy frezowaniu współbieżnym materiał po prawej). Na otwartej
//! przestrzeni wychodzi z tego spirala, w wąskich miejscach — łuki trochoidalne.
//! Gdy wokół nie ma materiału, frez przechodzi na najbliższą granicę wybranego
//! obszaru (po pustym albo nad materiałem). Pierwsze wejście — helisą.

use crate::operation::{CutParams, Direction, Entry, PocketParams};
use crate::toolpath::{Toolpath, P3};
use crate::tool::Tool;
use cam_geom::Vec2;

/// Jeden ciąg ruchów na warstwie.
#[derive(Debug, Clone)]
pub(crate) struct Chain {
    /// Wejście helisą (środek, promień); None — wejście w już wybrany obszar.
    pub helix: Option<(Vec2, f64)>,
    pub pts: Vec<Vec2>,
}

/// Plan wybierania kieszeni w płaszczyźnie (ten sam na każdej głębokości).
pub(crate) struct Plan {
    pub chains: Vec<Chain>,
    /// Czy przejście z końca ciągu k−1 na początek ciągu k jest po wybranym (bez podnoszenia).
    pub linked: Vec<bool>,
}

struct Grid {
    min: Vec2,
    c: f64,
    nx: usize,
    ny: usize,
}

impl Grid {
    fn cell(&self, p: Vec2) -> Option<(usize, usize)> {
        let i = ((p.x - self.min.x) / self.c).round();
        let j = ((p.y - self.min.y) / self.c).round();
        (i >= 0.0 && j >= 0.0 && (i as usize) < self.nx && (j as usize) < self.ny).then_some((i as usize, j as usize))
    }
    fn pos(&self, i: usize, j: usize) -> Vec2 {
        self.min + Vec2::new(i as f64 * self.c, j as f64 * self.c)
    }
}

/// Obszar kieszeni: łamane (parzysto-nieparzyście — wyspy to otwory).
pub(crate) fn plan(polys: &[Vec<Vec2>], p: &PocketParams, tool: &Tool, stock: f64) -> Option<Plan> {
    let r = tool.radius();
    let d = tool.diameter;
    let mut lo = Vec2::new(f64::MAX, f64::MAX);
    let mut hi = Vec2::new(f64::MIN, f64::MIN);
    for q in polys.iter().flatten() {
        lo = Vec2::new(lo.x.min(q.x), lo.y.min(q.y));
        hi = Vec2::new(hi.x.max(q.x), hi.y.max(q.y));
    }
    if lo.x > hi.x {
        return None;
    }
    // oczko: ok. 1/32 średnicy, najwyżej 2000 na boku
    let size = (hi.x - lo.x).max(hi.y - lo.y);
    let c = (d / 32.0).max(size / 2000.0).clamp(0.02, 0.5);
    let g = Grid { min: lo - Vec2::new(2.0 * c, 2.0 * c), c, nx: ((hi.x - lo.x) / c).ceil() as usize + 5, ny: ((hi.y - lo.y) / c).ceil() as usize + 5 };
    let n = g.nx * g.ny;
    let inside = inside_mask(polys, &g);
    // odległość od ściany [mm]
    let outside: Vec<bool> = inside.iter().map(|i| !i).collect();
    let wall = edt(&outside, g.nx, g.ny);
    let dist = |k: usize| wall[k].sqrt() * c;
    // margines półtora oczka: zaokrąglenie do siatki i upraszczanie ścieżki nie zbliżą
    // freza do ściany (dokładnie ścianę obrabia przejście po obrysie na końcu warstwy)
    let d0 = r + stock + 1.5 * c;
    let allowed: Vec<bool> = (0..n).map(|k| inside[k] && dist(k) >= d0).collect();
    if !allowed.iter().any(|a| *a) {
        return None;
    }
    // materiał osiągalny: w obszarze do wybrania i w zasięgu freza z dozwolonego środka
    let from_center = edt(&allowed, g.nx, g.ny);
    let mut mat: Vec<bool> = (0..n).map(|k| inside[k] && dist(k) >= stock && from_center[k].sqrt() * c <= r).collect();
    let disk: Vec<(isize, isize)> = {
        let k = (r / c).floor() as isize;
        let mut v = Vec::new();
        for dj in -k..=k {
            for di in -k..=k {
                if ((di * di + dj * dj) as f64) * c * c <= r * r {
                    v.push((di, dj));
                }
            }
        }
        v
    };
    let count = |mat: &[bool], i: usize, j: usize| -> usize {
        let mut s = 0;
        for &(di, dj) in &disk {
            let (a, b) = (i as isize + di, j as isize + dj);
            if a >= 0 && b >= 0 && (a as usize) < g.nx && (b as usize) < g.ny && mat[b as usize * g.nx + a as usize] {
                s += 1;
            }
        }
        s
    };
    let clear = |mat: &mut Vec<bool>, i: usize, j: usize, rad: f64| {
        let k = (rad / c).ceil() as isize;
        for dj in -k..=k {
            for di in -k..=k {
                if ((di * di + dj * dj) as f64) * c * c > rad * rad {
                    continue;
                }
                let (a, b) = (i as isize + di, j as isize + dj);
                if a >= 0 && b >= 0 && (a as usize) < g.nx && (b as usize) < g.ny {
                    mat[b as usize * g.nx + a as usize] = false;
                }
            }
        }
    };
    // krok i zadane opasanie: pole zbierane na krok = krok × szerokość opasania
    let step = (d / 10.0).max(2.0 * c);
    let width = (p.stepover.clamp(0.03, 0.9) * d).max(c);
    let target = ((step * width) / (c * c)).max(1.0);
    let min_cut = (target * 0.05).max(1.0) as usize;
    // współbieżnie (M3): materiał po prawej — kierunki od lewej (puste) do prawej (materiał)
    let climb = p.direction == Direction::Climb;
    let turn = |th: f64| if climb { th } else { -th };
    let mut chains: Vec<Chain> = Vec::new();
    let mut linked: Vec<bool> = Vec::new();
    let mut pos: Option<Vec2> = None;
    let mut guard = 0;
    while mat.iter().any(|m| *m) && guard < 10_000 {
        guard += 1;
        // --- początek ciągu: granica wybranego obszaru (środek freza w pustym) albo helisa ---
        let lattice = ((r / c) / 3.0).floor().max(1.0) as usize;
        let mut best: Option<(f64, usize, usize, usize)> = None;
        if let Some(cur) = pos {
            let mut cands: Vec<(f64, usize, usize, usize)> = Vec::new();
            for j in (0..g.ny).step_by(lattice) {
                for i in (0..g.nx).step_by(lattice) {
                    let k = j * g.nx + i;
                    if !allowed[k] || mat[k] {
                        continue;
                    }
                    let cnt = count(&mat, i, j);
                    if cnt < min_cut || cnt > disk.len() / 2 {
                        continue;
                    }
                    cands.push((g.pos(i, j).distance(cur), i, j, cnt));
                }
            }
            cands.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            // najbliższy, do którego da się dojechać po wybranym (bez podnoszenia); inaczej najbliższy
            best = cands
                .iter()
                .take(40)
                .find(|c| segment_clear(&g, &allowed, &mat, &disk, cur, g.pos(c.1, c.2), d * 4.0, target as usize))
                .or(cands.first())
                .copied();
        }
        let (start, helix) = match best {
            Some((_, i, j, _)) => (g.pos(i, j), None),
            None => {
                // helisa: najdalej od ścian, w nietkniętym materiale
                let k = (0..n).filter(|&k| allowed[k] && mat[k]).max_by(|&a, &b| wall[a].partial_cmp(&wall[b]).unwrap());
                let Some(k) = k else { break };
                let (i, j) = (k % g.nx, k / g.nx);
                let ctr = g.pos(i, j);
                let rh = (r * 0.5).min(dist(k) - d0 - c).max(0.0);
                clear(&mut mat, i, j, r + rh);
                (ctr + Vec2::new(rh, 0.0), Some((ctr, rh)))
            }
        };
        // przejście z poprzedniego ciągu: po wybranym, jeśli odcinek nie zahacza o materiał
        let link = match (pos, helix) {
            (Some(a), None) => segment_clear(&g, &allowed, &mat, &disk, a, start, d * 4.0, target as usize),
            _ => false,
        };
        // --- prowadzenie ze stałym opasaniem ---
        let mut pts = vec![start];
        let mut p_cur = start;
        let mut dir = match helix {
            Some(_) => {
                if climb {
                    Vec2::new(0.0, 1.0)
                } else {
                    Vec2::new(0.0, -1.0)
                }
            }
            None => {
                // w stronę materiału: kierunek z największym zbieraniem
                let mut bd = Vec2::new(1.0, 0.0);
                let mut bc = 0;
                for k in 0..16 {
                    let a = std::f64::consts::TAU * k as f64 / 16.0;
                    let v = Vec2::new(a.cos(), a.sin());
                    if let Some((i, j)) = g.cell(p_cur + v * step) {
                        if allowed[j * g.nx + i] {
                            let cnt = count(&mat, i, j);
                            if cnt > bc {
                                bc = cnt;
                                bd = v;
                            }
                        }
                    }
                }
                // obrót o 90° w lewo (współbieżnie: materiał po prawej)
                let side = Vec2::new(-bd.y, bd.x);
                if climb { side } else { Vec2::new(-side.x, -side.y) }
            }
        };
        if let Some((i, j)) = g.cell(start) {
            clear(&mut mat, i, j, r);
        }
        for _ in 0..200_000 {
            // ciągła zmiana kierunku: skręt najwyżej o 25° na krok (nawrót przy ścianie to
            // łuk — pętla trochoidalna, nie ząb); w tym zakresie zbieranie najbliższe zadanemu.
            // Ostrzej tylko, gdy w zakresie wszystko zablokowane albo nie ma tam materiału.
            let eval = |th: f64| -> Option<(Vec2, usize)> {
                let v = rotate(dir, turn(th));
                let (i, j) = g.cell(p_cur + v * step)?;
                allowed[j * g.nx + i].then(|| (v, count(&mat, i, j)))
            };
            const DA: f64 = 5.0 * std::f64::consts::PI / 180.0;
            const SOFT: isize = 5;
            const K: isize = 34;
            let mut near: Option<(Vec2, usize, f64, isize)> = None;
            for k in -SOFT..=SOFT {
                let Some((v, cnt)) = eval(k as f64 * DA) else { continue };
                let miss = (cnt as f64 - target).abs();
                // przy remisie — mniejszy skręt
                if near.is_none_or(|n| miss < n.2 - 1e-9 || ((miss - n.2).abs() < 1e-9 && k.abs() < n.3.abs())) {
                    near = Some((v, cnt, miss, k));
                }
            }
            // przeciążenie (czołowo w pełny materiał) — też ostrzej, w kierunek najbliższy celowi
            if near.is_some_and(|n| n.1 as f64 > 2.0 * target) {
                for k in (-K..=K).filter(|k| k.abs() > SOFT) {
                    let Some((v, cnt)) = eval(k as f64 * DA) else { continue };
                    let miss = (cnt as f64 - target).abs();
                    if near.is_none_or(|n| miss < n.2 - 1e-9 || ((miss - n.2).abs() < 1e-9 && k.abs() < n.3.abs())) {
                        near = Some((v, cnt, miss, k));
                    }
                }
            }
            let pick = match near {
                Some((v, cnt, _, _)) if cnt >= min_cut => Some((v, cnt)),
                _ => {
                    // ostry skręt: najpierw w prawo, w materiał; gdy tam nic — w lewo (od ściany)
                    let right = (SOFT + 1..=K).filter_map(|k| eval(-(k as f64) * DA)).find(|c| c.1 >= min_cut);
                    right.or_else(|| (SOFT + 1..=K).filter_map(|k| eval(k as f64 * DA)).find(|c| c.1 >= min_cut))
                }
            };
            let v = match pick {
                Some((v, _)) => v,
                None => break,
            };
            p_cur = p_cur + v * step;
            dir = v;
            if let Some((i, j)) = g.cell(p_cur) {
                clear(&mut mat, i, j, r);
            }
            pts.push(p_cur);
        }
        if pts.len() >= 2 || helix.is_some() {
            chains.push(Chain { helix, pts: simplify(&pts, c * 0.5) });
            linked.push(link);
            // tylko po wykonanym ciągu: przejście do następnego liczy się od jego końca
            pos = Some(p_cur);
        } else if let Some((i, j)) = g.cell(start) {
            // nic się nie dało zebrać z tego miejsca — nie wracać tu (frez tu nie dojechał)
            clear(&mut mat, i, j, r + c);
        }
    }
    (!chains.is_empty()).then_some(Plan { chains, linked })
}

/// Ścieżka na jednej warstwie: helisy z `z_top` do `z`, ciągi, przejścia.
pub(crate) fn emit(tp: &mut Toolpath, plan: &Plan, cut: &CutParams, p: &PocketParams, z_top: f64, z: f64) {
    let ang = match p.entry {
        Entry::Ramp { angle } => angle.clamp(0.5, 30.0),
        Entry::Plunge => 3.0,
    }
    .to_radians();
    let ccw = p.direction == Direction::Climb;
    for (k, ch) in plan.chains.iter().enumerate() {
        let first = ch.pts[0];
        match ch.helix {
            Some((ctr, rh)) if rh > 1e-3 => {
                let start = ctr + Vec2::new(rh, 0.0);
                tp.travel_to(P3::from_xy(start, z_top + cut.retract_clearance), cut.safe_z);
                tp.feed(P3::from_xy(start, z_top), cut.plunge_feed);
                // pół-okręgi w dół aż do z, potem pełny okrąg na dnie
                let per_half = std::f64::consts::PI * rh * ang.tan();
                let mut zc = z_top;
                let mut at = start;
                let mut guard = 0;
                while zc > z + 1e-9 && guard < 10_000 {
                    guard += 1;
                    zc = (zc - per_half).max(z);
                    let other = ctr + (ctr - at);
                    tp.arc(P3::from_xy(other, zc), ctr, ccw, cut.feed);
                    at = other;
                }
                let other = ctr + (ctr - at);
                tp.arc(P3::from_xy(other, z), ctr, ccw, cut.feed);
                tp.arc(P3::from_xy(at, z), ctr, ccw, cut.feed);
                if at.distance(first) > 1e-9 {
                    tp.feed(P3::from_xy(first, z), cut.feed);
                }
            }
            Some((ctr, _)) => {
                // za mało miejsca na helisę — zejście pionowe
                tp.travel_to(P3::from_xy(ctr, z_top + cut.retract_clearance), cut.safe_z);
                tp.feed(P3::from_xy(ctr, z), cut.plunge_feed);
                tp.feed(P3::from_xy(first, z), cut.feed);
            }
            None => {
                let on_level = tp.pos().is_some_and(|c| (c.z - z).abs() < 1e-9);
                if plan.linked[k] && on_level {
                    tp.feed(P3::from_xy(first, z), cut.feed);
                } else {
                    // start nad wybranym miejscem: zejście w puste
                    tp.travel_to(P3::from_xy(first, z_top + cut.retract_clearance), cut.safe_z);
                    tp.feed(P3::from_xy(first, z), cut.plunge_feed);
                }
            }
        }
        for &q in &ch.pts[1..] {
            tp.feed(P3::from_xy(q, z), cut.feed);
        }
    }
}

fn rotate(v: Vec2, a: f64) -> Vec2 {
    let (s, c) = a.sin_cos();
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}

/// Czy frez może przejechać z `a` do `b` w dozwolonym obszarze, zbierając po drodze
/// nie więcej niż `limit` oczek materiału (tyle, ile i tak zbierze w punkcie startu).
#[allow(clippy::too_many_arguments)]
fn segment_clear(g: &Grid, allowed: &[bool], mat: &[bool], disk: &[(isize, isize)], a: Vec2, b: Vec2, max: f64, limit: usize) -> bool {
    let len = a.distance(b);
    if len > max {
        return false;
    }
    let n = (len / g.c).ceil().max(1.0) as usize;
    for s in 0..=n {
        let q = a.lerp(b, s as f64 / n as f64);
        let Some((i, j)) = g.cell(q) else { return false };
        if !allowed[j * g.nx + i] {
            return false;
        }
        let mut cnt = 0;
        for &(di, dj) in disk {
            let (x, y) = (i as isize + di, j as isize + dj);
            if x >= 0 && y >= 0 && (x as usize) < g.nx && (y as usize) < g.ny && mat[y as usize * g.nx + x as usize] {
                cnt += 1;
            }
        }
        if cnt > limit.max(1) * 2 {
            return false;
        }
    }
    true
}

fn inside_mask(polys: &[Vec<Vec2>], g: &Grid) -> Vec<bool> {
    let mut mask = vec![false; g.nx * g.ny];
    let mut xs: Vec<f64> = Vec::new();
    for j in 0..g.ny {
        let y = g.min.y + j as f64 * g.c;
        xs.clear();
        for poly in polys {
            let n = poly.len();
            for k in 0..n {
                let (a, b) = (poly[k], poly[(k + 1) % n]);
                if (a.y > y) != (b.y > y) {
                    xs.push(a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x));
                }
            }
        }
        xs.sort_by(|a, b| a.total_cmp(b));
        for pair in xs.chunks_exact(2) {
            let i0 = ((pair[0] - g.min.x) / g.c).ceil().max(0.0) as usize;
            let i1 = ((pair[1] - g.min.x) / g.c).floor();
            if i1 < 0.0 {
                continue;
            }
            for i in i0..=(i1 as usize).min(g.nx - 1) {
                mask[j * g.nx + i] = true;
            }
        }
    }
    mask
}

/// Kwadrat odległości (w oczkach) do najbliższego oczka z `seed`.
fn edt(seed: &[bool], nx: usize, ny: usize) -> Vec<f64> {
    const INF: f64 = 1e20;
    let mut g: Vec<f64> = seed.iter().map(|&s| if s { 0.0 } else { INF }).collect();
    let mut f = Vec::new();
    let mut out = Vec::new();
    for i in 0..nx {
        f.clear();
        f.extend((0..ny).map(|j| g[j * nx + i]));
        dt1(&f, &mut out);
        for j in 0..ny {
            g[j * nx + i] = out[j];
        }
    }
    for j in 0..ny {
        f.clear();
        f.extend_from_slice(&g[j * nx..(j + 1) * nx]);
        dt1(&f, &mut out);
        g[j * nx..(j + 1) * nx].copy_from_slice(&out);
    }
    g
}

fn dt1(f: &[f64], d: &mut Vec<f64>) {
    let n = f.len();
    d.clear();
    d.resize(n, 0.0);
    if n == 0 {
        return;
    }
    let mut v = vec![0usize; n];
    let mut z = vec![0f64; n + 1];
    let mut k = 0usize;
    z[0] = f64::NEG_INFINITY;
    z[1] = f64::INFINITY;
    for q in 1..n {
        let mut s;
        loop {
            let p = v[k];
            s = ((f[q] + (q * q) as f64) - (f[p] + (p * p) as f64)) / (2.0 * q as f64 - 2.0 * p as f64);
            if s <= z[k] {
                k -= 1;
            } else {
                break;
            }
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = f64::INFINITY;
    }
    k = 0;
    for (q, out) in d.iter_mut().enumerate() {
        while z[k + 1] < q as f64 {
            k += 1;
        }
        let p = v[k];
        *out = (q as f64 - p as f64).powi(2) + f[p];
    }
}

/// Upraszczanie łamanej 2D (Douglas–Peucker).
fn simplify(pts: &[Vec2], tol: f64) -> Vec<Vec2> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0, pts.len() - 1)];
    while let Some((i, j)) = stack.pop() {
        let (a, b) = (pts[i], pts[j]);
        let ab = b - a;
        let l2 = ab.dot(ab);
        let mut worst = (0.0, i);
        for (k, &q) in pts.iter().enumerate().take(j).skip(i + 1) {
            let t = if l2 > 0.0 { ((q - a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
            let dd = (a + ab * t).distance(q);
            if dd > worst.0 {
                worst = (dd, k);
            }
        }
        if worst.0 > tol {
            keep[worst.1] = true;
            stack.push((i, worst.1));
            stack.push((worst.1, j));
        }
    }
    pts.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}
