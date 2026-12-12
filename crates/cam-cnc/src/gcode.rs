//! Odczyt programu G-code do podglądu i do wznawiania: ścieżka (odcinki, łuki
//! rozbite na odcinki), wymiary, szacowany czas, operacje z komentarzy oraz
//! stan maszyny przed wybraną linią („Zacznij od…”).

use crate::grbl;

/// Odcinek ruchu w układzie przedmiotu [mm].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seg {
    pub a: [f64; 3],
    pub b: [f64; 3],
    pub rapid: bool,
    /// Linia programu (od 0).
    pub line: usize,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Parsed {
    pub segs: Vec<Seg>,
    /// Wymiary ruchów roboczych (bez szybkich) [mm]: min, max.
    pub cut_bounds: Option<([f64; 3], [f64; 3])>,
    /// Wymiary wszystkich ruchów [mm].
    pub bounds: Option<([f64; 3], [f64; 3])>,
    /// Szacowany czas [s] (bez przyspieszeń).
    pub est_s: f64,
    /// Operacje: linia komentarza i nazwa.
    pub ops: Vec<(usize, String)>,
}

impl Parsed {
    /// Operacja, w której leży linia: indeks w `ops`.
    pub fn op_at(&self, line: usize) -> Option<usize> {
        self.ops.iter().rposition(|(l, _)| *l <= line)
    }
}

/// Stan trybów G-code w trakcie programu.
#[derive(Debug, Clone)]
struct Modal {
    motion: u8,
    absolute: bool,
    inch: bool,
    plane: u8,
    wcs: String,
    feed: f64,
    rpm: f64,
    spindle: Option<u8>,
    mist: bool,
    flood: bool,
    /// Pozycja w jednostkach programu (NaN = nieznana).
    pos: [f64; 3],
}

impl Default for Modal {
    fn default() -> Self {
        Modal {
            motion: 0,
            absolute: true,
            inch: false,
            plane: 17,
            wcs: String::new(),
            feed: 0.0,
            rpm: 0.0,
            spindle: None,
            mist: false,
            flood: false,
            pos: [f64::NAN; 3],
        }
    }
}

fn words(clean: &str) -> Vec<(char, f64)> {
    let b: Vec<char> = clean.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let mut j = i + 1;
        while j < b.len() && (b[j].is_ascii_digit() || b[j] == '.' || b[j] == '-' || b[j] == '+') {
            j += 1;
        }
        if c.is_ascii_alphabetic() {
            if let Ok(v) = b[i + 1..j].iter().collect::<String>().parse::<f64>() {
                out.push((c, v));
            }
        }
        i = j.max(i + 1);
    }
    out
}

/// Ruch z jednej linii po zastosowaniu trybów: (cel, tryb ruchu, I, J, R).
struct Move {
    target: [f64; 3],
    motion: u8,
    ij: [f64; 2],
    r: Option<f64>,
}

/// Aktualizuje tryby linią; zwraca ruch, jeśli linia go zawiera.
fn step(m: &mut Modal, clean: &str) -> Option<Move> {
    if clean.starts_with('$') {
        return None;
    }
    let w = words(clean);
    let mut machine = false;
    let mut axes = [None; 3];
    let mut ij = [0.0; 2];
    let mut r = None;
    let mut g10 = false;
    let mut probe = false;
    for &(c, v) in &w {
        match c {
            'G' => match v {
                v if v == 0.0 || v == 1.0 || v == 2.0 || v == 3.0 => m.motion = v as u8,
                v if v == 17.0 || v == 18.0 || v == 19.0 => m.plane = v as u8,
                v if v == 20.0 => m.inch = true,
                v if v == 21.0 => m.inch = false,
                v if v == 90.0 => m.absolute = true,
                v if v == 91.0 => m.absolute = false,
                v if v == 53.0 => machine = true,
                v if v == 10.0 => g10 = true,
                v if (38.0..39.0).contains(&v) => probe = true,
                v if (54.0..=59.0).contains(&v) => m.wcs = format!("G{}", v as u32),
                _ => {}
            },
            'M' => match v as u32 {
                3 => m.spindle = Some(3),
                4 => m.spindle = Some(4),
                5 | 2 | 30 => {
                    m.spindle = None;
                    if v as u32 != 5 {
                        m.mist = false;
                        m.flood = false;
                    }
                }
                7 => m.mist = true,
                8 => m.flood = true,
                9 => {
                    m.mist = false;
                    m.flood = false;
                }
                _ => {}
            },
            'F' => m.feed = v,
            'S' => m.rpm = v,
            'X' => axes[0] = Some(v),
            'Y' => axes[1] = Some(v),
            'Z' => axes[2] = Some(v),
            'I' => ij[0] = v,
            'J' => ij[1] = v,
            'R' => r = Some(v),
            _ => {}
        }
    }
    if axes.iter().all(Option::is_none) || g10 || probe {
        return None;
    }
    if machine {
        // ruch w układzie maszyny (np. do zmiany narzędzia): miejsca w układzie
        // przedmiotu nie znamy — następny ruch ustali je od nowa
        for (i, a) in axes.iter().enumerate() {
            if a.is_some() {
                m.pos[i] = f64::NAN;
            }
        }
        return None;
    }
    let mut target = m.pos;
    for i in 0..3 {
        if let Some(v) = axes[i] {
            target[i] = if m.absolute || target[i].is_nan() { v } else { target[i] + v };
        }
    }
    Some(Move { target, motion: m.motion, ij, r })
}

/// Łuk w płaszczyźnie XY rozbity na odcinki (co najwyżej 5° na odcinek).
fn arc_points(a: [f64; 3], b: [f64; 3], mv: &Move) -> Vec<[f64; 3]> {
    let cw = mv.motion == 2;
    let center = match mv.r {
        Some(r) => {
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let d = (dx * dx + dy * dy).sqrt();
            if d < 1e-9 || r.abs() < d / 2.0 - 1e-6 {
                return vec![b];
            }
            let h = (r * r - d * d / 4.0).max(0.0).sqrt();
            let (mx, my) = ((a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0);
            // po której stronie cięciwy: zależy od kierunku i znaku R
            let s = if cw == (r > 0.0) { -1.0 } else { 1.0 };
            [mx - s * h * dy / d, my + s * h * dx / d]
        }
        None => [a[0] + mv.ij[0], a[1] + mv.ij[1]],
    };
    let ra = (a[1] - center[1]).atan2(a[0] - center[0]);
    let rb = (b[1] - center[1]).atan2(b[0] - center[0]);
    let mut sweep = rb - ra;
    if cw {
        if sweep >= -1e-9 {
            sweep -= std::f64::consts::TAU;
        }
    } else if sweep <= 1e-9 {
        sweep += std::f64::consts::TAU;
    }
    let radius = ((a[0] - center[0]).powi(2) + (a[1] - center[1]).powi(2)).sqrt();
    let n = ((sweep.abs() / 5f64.to_radians()).ceil() as usize).clamp(1, 720);
    (1..=n)
        .map(|k| {
            let t = k as f64 / n as f64;
            if k == n {
                return b;
            }
            let ang = ra + sweep * t;
            [center[0] + radius * ang.cos(), center[1] + radius * ang.sin(), a[2] + (b[2] - a[2]) * t]
        })
        .collect()
}

fn grow(b: &mut Option<([f64; 3], [f64; 3])>, p: [f64; 3]) {
    match b {
        Some((lo, hi)) => {
            for i in 0..3 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
        }
        None => *b = Some((p, p)),
    }
}

/// Odczytuje program. `rapid` — posuw ruchów szybkich do szacowania czasu [mm/min].
pub fn parse(lines: &[String], rapid: f64) -> Parsed {
    let mut m = Modal::default();
    let mut out = Parsed::default();
    for (n, raw) in lines.iter().enumerate() {
        if let Some(c) = grbl::comment_text(raw) {
            for p in ["Operacja:", "Operation:"] {
                if let Some(name) = c.strip_prefix(p) {
                    out.ops.push((n, name.trim().to_string()));
                }
            }
        }
        let Some(clean) = grbl::clean_line(raw) else { continue };
        let words_now = words(&clean);
        if let Some(&(_, p)) = words_now.iter().find(|&&(c, _)| c == 'P').filter(|_| words_now.iter().any(|&(c, v)| c == 'G' && v == 4.0)) {
            out.est_s += p;
        }
        let from = m.pos;
        let Some(mv) = step(&mut m, &clean) else { continue };
        let k2 = if m.inch { 25.4 } else { 1.0 };
        let to = mv.target;
        m.pos = to;
        if from.iter().any(|v| v.is_nan()) || to.iter().any(|v| v.is_nan()) {
            continue;
        }
        let a = from.map(|v| v * k2);
        let b = to.map(|v| v * k2);
        let rapid_move = mv.motion == 0;
        let pts = if (mv.motion == 2 || mv.motion == 3) && m.plane == 17 { arc_points(a, b, &mv) } else { vec![b] };
        let mut prev = a;
        let mut len = 0.0;
        for p in pts {
            len += ((p[0] - prev[0]).powi(2) + (p[1] - prev[1]).powi(2) + (p[2] - prev[2]).powi(2)).sqrt();
            out.segs.push(Seg { a: prev, b: p, rapid: rapid_move, line: n });
            grow(&mut out.bounds, prev);
            grow(&mut out.bounds, p);
            if !rapid_move {
                grow(&mut out.cut_bounds, prev);
                grow(&mut out.cut_bounds, p);
            }
            prev = p;
        }
        let feed = if rapid_move { rapid } else { m.feed * k2 };
        if feed > 0.0 {
            out.est_s += len / feed * 60.0;
        }
    }
    out
}

/// Numer narzędzia i opis z ostatniego komentarza z narzędziem przed linią `from`.
pub fn tool_before(lines: &[String], from: usize) -> Option<(u32, String)> {
    tool_line_before(lines, from).map(|(_, t, c)| (t, c))
}

/// Jak `tool_before`, z numerem linii, w której jest narzędzie.
pub fn tool_line_before(lines: &[String], from: usize) -> Option<(usize, u32, String)> {
    for (i, raw) in lines[..from.min(lines.len())].iter().enumerate().rev() {
        if let Some(clean) = grbl::clean_line(raw) {
            if let Some(t) = grbl::tool_number(&clean) {
                return Some((i, t, grbl::comment_text(raw).unwrap_or_default()));
            }
        }
        if let Some(c) = grbl::comment_text(raw) {
            // „Zaloz narzedzie T1: …”, „Zmien narzedzie na T2: …” (komentarze nagłówka z D= pomijamy)
            if !c.contains("D=") {
                if let Some(t) = grbl::tool_number(&c) {
                    return Some((i, t, c));
                }
            }
        }
    }
    None
}

fn fmt(v: f64) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_string() }
}

/// Polecenia, które odtwarzają stan maszyny sprzed linii `from` (start w środku
/// programu): tryby, układ, wrzeciono z odczekaniem, chłodzenie, bezpieczny
/// dojazd w XY i zjazd posuwem `z_feed`. `safe_z` [mm] w układzie przedmiotu.
pub fn resume_preamble(lines: &[String], from: usize, safe_z: f64, spindle_delay: f64, z_feed: f64) -> Vec<String> {
    let mut m = Modal::default();
    for raw in &lines[..from.min(lines.len())] {
        if let Some(clean) = grbl::clean_line(raw) {
            if let Some(mv) = step(&mut m, &clean) {
                m.pos = mv.target;
            }
        }
    }
    let k = if m.inch { 1.0 / 25.4 } else { 1.0 };
    let mut out = vec![
        if m.inch { "G20".into() } else { "G21".to_string() },
        format!("G{}", m.plane),
        "G90".into(),
        "G94".into(),
    ];
    if !m.wcs.is_empty() {
        out.push(m.wcs.clone());
    }
    let safe = safe_z * k;
    let z = m.pos[2];
    let up = if z.is_nan() { safe } else { z.max(safe) };
    out.push(format!("G0Z{}", fmt(up)));
    if !m.pos[0].is_nan() && !m.pos[1].is_nan() {
        out.push(format!("G0X{}Y{}", fmt(m.pos[0]), fmt(m.pos[1])));
    }
    if let Some(s) = m.spindle {
        out.push(format!("M{s}S{}", fmt(m.rpm)));
        if spindle_delay > 0.0 {
            out.push(format!("G4P{}", fmt(spindle_delay)));
        }
    }
    if m.mist {
        out.push("M7".into());
    }
    if m.flood {
        out.push("M8".into());
    }
    if !z.is_nan() && z < up {
        out.push(format!("G1Z{}F{}", fmt(z), fmt(z_feed * k)));
    }
    if m.feed > 0.0 {
        let motion = if m.motion == 0 { 0 } else { 1 };
        out.push(format!("G{motion}F{}", fmt(m.feed)));
    } else if m.motion == 0 {
        out.push("G0".into());
    }
    if !m.absolute {
        out.push("G91".into());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(s: &str) -> Vec<String> {
        s.lines().map(String::from).collect()
    }

    #[test]
    fn lines_arcs_bounds_and_time() {
        let p = parse(&l("G21 G90\n(Operacja: Profil)\nG0 X0 Y0 Z5\nG1 Z-1 F600\nG1 X10 F1200\nG2 X20 Y0 I5 J0\nG0 Z5"), 6000.0);
        assert_eq!(p.ops, vec![(1, "Profil".into())]);
        let (lo, hi) = p.cut_bounds.unwrap();
        assert!((lo[0] - 0.0).abs() < 1e-9 && (hi[0] - 20.0).abs() < 1e-9);
        // półokrąg zgodnie z ruchem wskazówek zegara: przez Y = +5
        assert!((hi[1] - 5.0).abs() < 1e-6, "{hi:?}");
        assert!((lo[2] + 1.0).abs() < 1e-9);
        // czas: 6 mm @600 + 10 mm @1200 + π·5 mm @1200 + szybkie
        let expected = 6.0 / 600.0 * 60.0 + 10.0 / 1200.0 * 60.0 + std::f64::consts::PI * 5.0 / 1200.0 * 60.0 + 6.0 / 6000.0 * 60.0;
        assert!((p.est_s - expected).abs() < 0.05, "{} vs {expected}", p.est_s);
        assert_eq!(p.op_at(5), Some(0));
    }

    #[test]
    fn incremental_and_inches() {
        let p = parse(&l("G20 G91\nG0 X0 Y0 Z0\nG1 X1 F10\nG1 X1"), 6000.0);
        let last = p.segs.last().unwrap();
        // pierwszy ruch G91 od nieznanego miejsca ustala pozycję (0,0,0)
        assert!((last.b[0] - 50.8).abs() < 1e-9, "{last:?}");
    }

    #[test]
    fn machine_coordinates_make_the_position_unknown() {
        let p = parse(&l("G90\nG0 X10 Y10 Z5\nG53 G0 Z-5\nG53 G0 X-300 Y-10\nG0 X20 Y20\nG0 Z5\nG1 Z0 F100"), 6000.0);
        // ruchy G53 nie są rysowane; po nich odcinki zaczynają się, gdy znowu znamy X, Y i Z
        assert!(p.segs.iter().all(|s| s.a[0] >= 10.0 - 1e-9));
    }

    #[test]
    fn preamble_restores_state_before_a_line() {
        let prog = l("G17 G21 G90 G94\nG54\n(Operacja: Kieszen)\nM3 S18000\nG0 X10 Y20 Z5\nG1 Z-2 F300\nG1 X30 F1200\nG1 Y40\n");
        let pre = resume_preamble(&prog, 7, 5.0, 2.0, 300.0);
        assert_eq!(
            pre,
            vec!["G21", "G17", "G90", "G94", "G54", "G0Z5", "G0X30Y20", "M3S18000", "G4P2", "G1Z-2F300", "G1F1200"]
        );
    }

    #[test]
    fn tool_comment_before_a_line() {
        let prog = l("(T1 Frez D=6 Płaski)\n(Zaloz narzedzie T1: Frez 6)\nG0 X0\n(Zmien narzedzie na T2: Frez 3)\nM0\nG1 X1 F100");
        assert_eq!(tool_before(&prog, 3).unwrap().0, 1);
        assert_eq!(tool_before(&prog, 5).unwrap().0, 2);
    }
}
