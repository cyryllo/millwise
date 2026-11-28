//! Model 3D (STL) w półfabrykacie: siatka z pliku i jej ustawienie —
//! jednostki, skala, obrót o wielokrotności 90°, położenie, naddatek nad modelem.
//! Płaskorzeźba ze zdjęcia to taki sam model, którego siatka powstaje z obrazu.

use cam_io::{GrayImage, Mesh, ReliefParams, ShapeParams, ShapeProfile};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use cam_ops::model::ModelHeights;
use std::sync::{Arc, OnceLock};

/// Macierz obrotu o wielokrotności 90° (wiersze).
pub type Rot = [[i8; 3]; 3];
pub const IDENTITY: Rot = [[1, 0, 0], [0, 1, 0], [0, 0, 1]];

/// Źródło płaskorzeźby: obraz w skali szarości i ustawienia, z których powstaje siatka.
#[derive(Clone, Debug)]
pub struct Relief {
    pub image: Arc<GrayImage>,
    pub params: ReliefParams,
}

/// Źródło kształtu z krzywych: zarysy (w układzie rysunku, przesuwane razem z
/// modelem) i ustawienia, z których powstaje siatka.
#[derive(Clone, Debug)]
pub struct ShapeSource {
    pub polys: Arc<Vec<Vec<[f64; 2]>>>,
    pub params: ShapeParams,
}

#[derive(Clone, Debug)]
pub struct Model3D {
    pub name: String,
    /// Wypukły kształt z krzywych 2D (siatka liczona z zarysów); None — inne źródło.
    pub shape: Option<ShapeSource>,
    /// Płaskorzeźba ze zdjęcia (siatka liczona z obrazu); None — model z pliku STL.
    pub relief: Option<Relief>,
    /// Siatka jak w pliku (współdzielona — kopie w historii jej nie kopiują).
    pub mesh: Arc<Mesh>,
    /// Mnożnik jednostek pliku na milimetry (1 = mm, 25,4 = cale).
    pub units: f64,
    /// Skala (1 = 100 %).
    pub scale: f64,
    pub rot: Rot,
    /// Materiał zostawiony nad modelem [mm] (góra modelu na Z = −naddatek).
    pub top_allowance: f64,
    /// Lewy dolny róg modelu (z góry) w układzie rysunku [mm].
    pub pos: [f64; 2],
    /// Trójkąty po ustawieniu (liczone w `refresh`).
    placed: Arc<Vec<[[f32; 3]; 3]>>,
    /// Rozmiar po ustawieniu [mm]: X, Y, Z.
    size: [f64; 3],
    /// Pole podcięć widzianych z dołu [mm²] (powierzchnie skierowane w dół ponad spodem modelu).
    undercut: f64,
    /// Mapa wysokości ustawionego modelu (liczona przy pierwszym użyciu).
    heights: Arc<OnceLock<Option<Arc<ModelHeights>>>>,
    /// Strona B: mapa wysokości modelu po odwróceniu płyty (klucz położenia osi i grubości).
    heights_b: Arc<std::sync::Mutex<Option<(u64, Option<Arc<ModelHeights>>)>>>,
}

impl PartialEq for Model3D {
    fn eq(&self, o: &Self) -> bool {
        self.name == o.name
            && Arc::ptr_eq(&self.mesh, &o.mesh)
            && self.units == o.units
            && self.scale == o.scale
            && self.rot == o.rot
            && self.top_allowance == o.top_allowance
            && self.pos == o.pos
            && self.relief.as_ref().map(|r| (Arc::as_ptr(&r.image), r.params))
                == o.relief.as_ref().map(|r| (Arc::as_ptr(&r.image), r.params))
            && self.shape.as_ref().map(|r| (Arc::as_ptr(&r.polys), r.params))
                == o.shape.as_ref().map(|r| (Arc::as_ptr(&r.polys), r.params))
    }
}

fn mul(a: &Rot, b: &Rot) -> Rot {
    let mut r = [[0i8; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            r[i][j] = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    r
}

/// Obrót o 90° wokół osi `axis` (0 = X, 1 = Y, 2 = Z).
pub fn quarter(axis: usize) -> Rot {
    match axis {
        0 => [[1, 0, 0], [0, 0, -1], [0, 1, 0]],
        1 => [[0, 0, 1], [0, 1, 0], [-1, 0, 0]],
        _ => [[0, -1, 0], [1, 0, 0], [0, 0, 1]],
    }
}

impl Model3D {
    pub fn new(name: String, mesh: Mesh, units: f64) -> Self {
        let mut m = Model3D {
            name,
            relief: None,
            shape: None,
            mesh: Arc::new(mesh),
            units,
            scale: 1.0,
            rot: IDENTITY,
            top_allowance: 0.0,
            pos: [0.0, 0.0],
            placed: Arc::new(Vec::new()),
            size: [0.0; 3],
            undercut: 0.0,
            heights: Arc::default(),
            heights_b: Arc::default(),
        };
        m.refresh();
        m
    }

    /// Płaskorzeźba z obrazu (wymiary w mm z ustawień).
    pub fn from_relief(name: String, image: GrayImage, params: ReliefParams) -> Self {
        let mesh = cam_io::relief_mesh(&image, &params);
        let mut m = Model3D::new(name, mesh, 1.0);
        m.relief = Some(Relief { image: Arc::new(image), params });
        m
    }

    /// Wypukły kształt z zamkniętych krzywych (zarysy w układzie rysunku) — stoi
    /// dokładnie na krzywych. None, gdy nie ma z czego go zrobić.
    pub fn from_shape(name: String, polys: Vec<Vec<[f64; 2]>>, params: ShapeParams) -> Option<Self> {
        let (mesh, origin) = cam_io::shape_mesh(&polys, &params)?;
        let mut m = Model3D::new(name, mesh, 1.0);
        m.shape = Some(ShapeSource { polys: Arc::new(polys), params });
        m.pos = origin;
        m.refresh();
        Some(m)
    }

    /// Nowe ustawienia kształtu: siatka liczona od nowa (położenie z zarysów).
    pub fn set_shape_params(&mut self, params: ShapeParams) {
        let Some(sh) = &mut self.shape else { return };
        if sh.params == params {
            return;
        }
        let Some((mesh, origin)) = cam_io::shape_mesh(&sh.polys, &params) else { return };
        sh.params = params;
        self.mesh = Arc::new(mesh);
        self.pos = origin;
        self.refresh();
    }

    /// Nowe ustawienia płaskorzeźby: siatka liczona od nowa.
    pub fn set_relief_params(&mut self, params: ReliefParams) {
        let Some(r) = &mut self.relief else { return };
        if r.params == params {
            return;
        }
        r.params = params;
        self.mesh = Arc::new(cam_io::relief_mesh(&r.image, &params));
        self.refresh();
    }

    /// Obraca o 90° wokół osi świata.
    pub fn rotate(&mut self, axis: usize) {
        self.rot = mul(&quarter(axis), &self.rot);
        self.refresh();
    }

    /// Przelicza ustawione trójkąty po zmianie jednostek, skali, obrotu, położenia.
    pub fn refresh(&mut self) {
        let k = (self.units * self.scale) as f32;
        let r = self.rot.map(|row| row.map(|v| v as f32));
        let tf = |p: &[f32; 3]| -> [f32; 3] {
            let s = [p[0] * k, p[1] * k, p[2] * k];
            [
                r[0][0] * s[0] + r[0][1] * s[1] + r[0][2] * s[2],
                r[1][0] * s[0] + r[1][1] * s[1] + r[1][2] * s[2],
                r[2][0] * s[0] + r[2][1] * s[1] + r[2][2] * s[2],
            ]
        };
        let tris: Vec<[[f32; 3]; 3]> = self.mesh.tris.iter().map(|t| [tf(&t[0]), tf(&t[1]), tf(&t[2])]).collect();
        let b = Mesh { tris };
        let (lo, hi) = b.bounds().unwrap_or(([0.0; 3], [0.0; 3]));
        let h = hi[2] - lo[2];
        // lewy dolny róg w `pos`, góra na Z = −naddatek
        let d = [self.pos[0] as f32 - lo[0], self.pos[1] as f32 - lo[1], -(self.top_allowance as f32) - h - lo[2]];
        let mut tris: Vec<[[f32; 3]; 3]> =
            b.tris.into_iter().map(|t| t.map(|p| [p[0] + d[0], p[1] + d[1], p[2] + d[2]])).collect();
        // od najniższych: widok z góry rysuje wyższe na wierzchu
        tris.sort_by(|a, b| {
            let za = a[0][2] + a[1][2] + a[2][2];
            let zb = b[0][2] + b[1][2] + b[2][2];
            za.partial_cmp(&zb).unwrap_or(std::cmp::Ordering::Equal)
        });
        self.size = [(hi[0] - lo[0]) as f64, (hi[1] - lo[1]) as f64, h as f64];
        self.undercut = undercut_area(&tris);
        self.placed = Arc::new(tris);
        self.heights = Arc::default();
        self.heights_b = Arc::default();
    }

    /// Mapa wysokości z góry (oczko zależne od rozmiaru: 0,05–0,5 mm).
    pub fn heights(&self) -> Option<Arc<ModelHeights>> {
        self.heights
            .get_or_init(|| {
                let cell = (self.size[0].max(self.size[1]) / 2000.0).clamp(0.05, 0.5);
                ModelHeights::from_triangles(&self.placed, cell).map(Arc::new)
            })
            .clone()
    }

    pub fn placed(&self) -> &[[[f32; 3]; 3]] {
        &self.placed
    }

    /// Strona B: trójkąty po odwróceniu płyty — odbicie w XY względem osi odwracania
    /// (`mirror`) i Z → −grubość − z. Dwa odbicia to obrót: orientacja trójkątów zostaje.
    pub fn flipped(&self, mirror: &dyn Fn(f32, f32) -> (f32, f32), thickness: f64) -> Vec<[[f32; 3]; 3]> {
        let t = thickness as f32;
        self.placed
            .iter()
            .map(|tri| {
                tri.map(|p| {
                    let (x, y) = mirror(p[0], p[1]);
                    [x, y, -t - p[2]]
                })
            })
            .collect()
    }

    /// Strona B: mapa wysokości modelu widzianego z góry po odwróceniu płyty (spód
    /// modelu do góry); `key` — położenie osi i grubość (przeliczenie po zmianie).
    pub fn heights_flipped(&self, key: u64, mirror: &dyn Fn(f32, f32) -> (f32, f32), thickness: f64) -> Option<Arc<ModelHeights>> {
        let mut slot = self.heights_b.lock().unwrap();
        if let Some((k, h)) = slot.as_ref() {
            if *k == key {
                return h.clone();
            }
        }
        let cell = (self.size[0].max(self.size[1]) / 2000.0).clamp(0.05, 0.5);
        let h = ModelHeights::from_triangles(&self.flipped(mirror, thickness), cell).map(Arc::new);
        *slot = Some((key, h.clone()));
        h
    }

    /// Wymiary po ustawieniu [mm].
    pub fn size(&self) -> [f64; 3] {
        self.size
    }

    /// Zarys z góry (prostokąt) w układzie rysunku.
    pub fn footprint(&self) -> cam_geom::Aabb2 {
        cam_geom::Aabb2 {
            min: cam_geom::Vec2::new(self.pos[0], self.pos[1]),
            max: cam_geom::Vec2::new(self.pos[0] + self.size[0], self.pos[1] + self.size[1]),
        }
    }

    /// Przesuwa model (np. przy ustawianiu zera programu).
    pub fn translate(&mut self, d: cam_geom::Vec2) {
        self.pos = [self.pos[0] + d.x, self.pos[1] + d.y];
        // zarysy kształtu idą razem z modelem (przeliczenie ustawia go z nich)
        if let Some(sh) = &mut self.shape {
            sh.polys = Arc::new(sh.polys.iter().map(|p| p.iter().map(|q| [q[0] + d.x, q[1] + d.y]).collect()).collect());
        }
        self.refresh();
    }

    /// Pole podcięć [mm²]: miejsca, pod którymi jest powietrze, a nad nimi model —
    /// frez od góry ich nie obrobi.
    pub fn undercut_area(&self) -> f64 {
        self.undercut
    }

    /// Grubość półfabrykatu, w której mieści się model z naddatkiem.
    pub fn stock_thickness(&self) -> f64 {
        self.size[2] + self.top_allowance
    }
}

/// Pole rzutu z góry trójkątów skierowanych w dół (nie prawie pionowych), leżących
/// wyżej niż spód modelu. W bryle zamkniętej pod takim trójkątem jest powietrze,
/// a nad nim materiał — to podcięcie.
fn undercut_area(tris: &[[[f32; 3]; 3]]) -> f64 {
    let z_min = tris.iter().flatten().map(|p| p[2]).fold(f32::MAX, f32::min);
    let mut area = 0.0;
    for t in tris {
        let (a, b, c) = (t[0], t[1], t[2]);
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len <= 0.0 {
            continue;
        }
        let low = a[2].min(b[2]).min(c[2]);
        if n[2] / len < -0.05 && low > z_min + 0.05 {
            area += (-n[2] as f64) * 0.5; // pole rzutu na XY
        }
    }
    area
}

// ---------- zapis w projekcie: siatka jako binarny STL w base64 ----------

#[derive(Serialize, Deserialize)]
struct ModelFile {
    name: String,
    /// Puste dla płaskorzeźby — siatka powstaje z obrazu.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    stl_base64: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    relief: Option<ReliefFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shape: Option<ShapeFile>,
    units: f64,
    scale: f64,
    rot: Rot,
    top_allowance: f64,
    pos: [f64; 2],
}

/// Płaskorzeźba w projekcie: obraz w skali szarości (bajty w base64) i ustawienia.
#[derive(Serialize, Deserialize)]
struct ReliefFile {
    image_width: u32,
    image_height: u32,
    gray_base64: String,
    width: f64,
    depth: f64,
    base: f64,
    smooth: f64,
    invert: bool,
    cell: f64,
    // filtry (od 0.8; brak w pliku — wartości neutralne)
    #[serde(default)]
    crop: [f64; 4],
    #[serde(default)]
    mirror: bool,
    #[serde(default)]
    denoise: f64,
    #[serde(default)]
    sharpen: f64,
    #[serde(default)]
    black: f64,
    #[serde(default = "one")]
    white: f64,
    #[serde(default = "one")]
    gamma: f64,
    #[serde(default)]
    background: f64,
    #[serde(default)]
    steps: u32,
    #[serde(default)]
    oval: bool,
    #[serde(default)]
    frame_width: f64,
    #[serde(default = "five")]
    frame_height: f64,
}

/// Kształt z krzywych w projekcie: zarysy i ustawienia.
#[derive(Serialize, Deserialize)]
struct ShapeFile {
    polys: Vec<Vec<[f64; 2]>>,
    profile: String,
    height: f64,
    radius: f64,
    angle: f64,
    base: f64,
    margin: f64,
    cell: f64,
    inverted: bool,
}

fn one() -> f64 {
    1.0
}

fn five() -> f64 {
    5.0
}

impl Serialize for Model3D {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let relief = self.relief.as_ref().map(|r| ReliefFile {
            image_width: r.image.width,
            image_height: r.image.height,
            gray_base64: b64_encode(&r.image.pixels),
            width: r.params.width,
            depth: r.params.depth,
            base: r.params.base,
            smooth: r.params.smooth,
            invert: r.params.invert,
            cell: r.params.cell,
            crop: r.params.crop,
            mirror: r.params.mirror,
            denoise: r.params.denoise,
            sharpen: r.params.sharpen,
            black: r.params.black,
            white: r.params.white,
            gamma: r.params.gamma,
            background: r.params.background,
            steps: r.params.steps,
            oval: r.params.oval,
            frame_width: r.params.frame_width,
            frame_height: r.params.frame_height,
        });
        let shape = self.shape.as_ref().map(|sh| ShapeFile {
            polys: sh.polys.as_ref().clone(),
            profile: sh.params.profile.key().into(),
            height: sh.params.height,
            radius: sh.params.radius,
            angle: sh.params.angle,
            base: sh.params.base,
            margin: sh.params.margin,
            cell: sh.params.cell,
            inverted: sh.params.inverted,
        });
        ModelFile {
            name: self.name.clone(),
            stl_base64: if relief.is_some() || shape.is_some() { String::new() } else { b64_encode(&self.mesh.to_binary()) },
            relief,
            shape,
            units: self.units,
            scale: self.scale,
            rot: self.rot,
            top_allowance: self.top_allowance,
            pos: self.pos,
        }
        .serialize(s)
    }
}

impl<'de> Deserialize<'de> for Model3D {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let f = ModelFile::deserialize(d)?;
        let mut m = match (f.relief, f.shape) {
            (_, Some(sh)) => {
                let params = ShapeParams {
                    profile: ShapeProfile::from_key(&sh.profile),
                    height: sh.height,
                    radius: sh.radius,
                    angle: sh.angle,
                    base: sh.base,
                    margin: sh.margin,
                    cell: sh.cell,
                    inverted: sh.inverted,
                };
                Model3D::from_shape(f.name, sh.polys, params).ok_or_else(|| serde::de::Error::custom("shape"))?
            }
            (Some(r), None) => {
                let pixels = b64_decode(&r.gray_base64).ok_or_else(|| serde::de::Error::custom("base64"))?;
                if r.image_width < 2 || r.image_height < 2 || pixels.len() != (r.image_width * r.image_height) as usize {
                    return Err(serde::de::Error::custom("relief image"));
                }
                let image = GrayImage { width: r.image_width, height: r.image_height, pixels };
                let params = ReliefParams {
                    width: r.width,
                    depth: r.depth,
                    base: r.base,
                    smooth: r.smooth,
                    invert: r.invert,
                    cell: r.cell,
                    crop: r.crop,
                    mirror: r.mirror,
                    denoise: r.denoise,
                    sharpen: r.sharpen,
                    black: r.black,
                    white: r.white,
                    gamma: r.gamma,
                    background: r.background,
                    steps: r.steps,
                    oval: r.oval,
                    frame_width: r.frame_width,
                    frame_height: r.frame_height,
                };
                Model3D::from_relief(f.name, image, params)
            }
            (None, None) => {
                let bytes = b64_decode(&f.stl_base64).ok_or_else(|| serde::de::Error::custom("base64"))?;
                let mesh = cam_io::parse_stl(&bytes).map_err(serde::de::Error::custom)?;
                Model3D::new(f.name, mesh, f.units)
            }
        };
        m.scale = f.scale;
        m.rot = f.rot;
        m.top_allowance = f.top_allowance;
        m.pos = f.pos;
        m.refresh();
        Ok(m)
    }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= c.len() {
                out.push(B64[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let mut val = [255u8; 256];
    for (i, &c) in B64.iter().enumerate() {
        val[c as usize] = i as u8;
    }
    let bytes: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if bytes.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for c in bytes.chunks(4) {
        let mut n = 0u32;
        let mut pad = 0;
        for &b in c {
            n <<= 6;
            if b == b'=' {
                pad += 1;
            } else {
                let v = val[b as usize];
                if v == 255 {
                    return None;
                }
                n |= v as u32;
            }
        }
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block() -> Mesh {
        // prostopadłościan 30 × 20 × 10 (jako 2 trójkąty na każdym końcu wystarczą do wymiarów)
        Mesh { tris: vec![[[0.0, 0.0, 0.0], [30.0, 0.0, 0.0], [30.0, 20.0, 10.0]], [[0.0, 20.0, 10.0], [0.0, 0.0, 0.0], [30.0, 20.0, 0.0]]] }
    }

    /// Prostopadłościan od `lo` do `hi` z trójkątów skierowanych na zewnątrz.
    fn cuboid(lo: [f32; 3], hi: [f32; 3]) -> Vec<[[f32; 3]; 3]> {
        let p = |i: usize| [if i & 1 != 0 { hi[0] } else { lo[0] }, if i & 2 != 0 { hi[1] } else { lo[1] }, if i & 4 != 0 { hi[2] } else { lo[2] }];
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        quads.iter().flat_map(|q| [[p(q[0]), p(q[1]), p(q[2])], [p(q[0]), p(q[2]), p(q[3])]]).collect()
    }

    #[test]
    fn undercuts_are_found() {
        // kostka: tylko spód skierowany w dół — bez podcięć
        let cube = Mesh { tris: cuboid([0.0; 3], [10.0, 10.0, 10.0]) };
        assert_eq!(Model3D::new("k".into(), cube, 1.0).undercut_area(), 0.0);
        // „T”: półka 30 × 10 na słupku 10 × 10 — spód półki wystaje (2 × 10 × 10 = 200 mm²)
        let mut t = cuboid([10.0, 0.0, 0.0], [20.0, 10.0, 10.0]);
        t.extend(cuboid([0.0, 0.0, 10.0], [30.0, 10.0, 15.0]));
        let m = Model3D::new("t".into(), Mesh { tris: t }, 1.0);
        // spód półki liczony w całości (300 mm²; środek nad słupkiem to tylko styk brył w tym teście)
        assert!(m.undercut_area() >= 200.0, "{}", m.undercut_area());
    }

    #[test]
    fn relief_model_saved_as_image() {
        // 4 × 2: ciemna lewa połowa, jasna prawa
        let img = GrayImage { width: 4, height: 2, pixels: vec![0, 0, 255, 255, 0, 0, 255, 255] };
        let p = ReliefParams { width: 40.0, depth: 5.0, base: 2.0, smooth: 0.0, cell: 1.0, steps: 4, frame_width: 2.0, ..Default::default() };
        let mut m = Model3D::from_relief("foto.png".into(), img, p);
        assert_eq!(m.size(), [40.0, 20.0, 7.0]);
        m.set_relief_params(ReliefParams { depth: 8.0, ..p });
        assert_eq!(m.size(), [40.0, 20.0, 10.0]);
        m.top_allowance = 1.0;
        m.refresh();
        let json = serde_json::to_string(&m).unwrap();
        assert!(!json.contains("stl_base64"), "płaskorzeźba zapisana jako obraz, nie siatka");
        let back: Model3D = serde_json::from_str(&json).unwrap();
        assert_eq!(back.size(), m.size());
        assert_eq!(back.relief.as_ref().unwrap().params, m.relief.as_ref().unwrap().params);
        assert_eq!(back.mesh.tris, m.mesh.tris);
        assert_eq!(back.top_allowance, 1.0);
        // projekt z 0.7.x (bez filtrów) — filtry neutralne
        let old = r#"{"name":"a.png","relief":{"image_width":2,"image_height":2,"gray_base64":"AP8A/w==","width":10.0,"depth":1.0,"base":1.0,"smooth":0.0,"invert":false,"cell":1.0},"units":1.0,"scale":1.0,"rot":[[1,0,0],[0,1,0],[0,0,1]],"top_allowance":0.0,"pos":[0.0,0.0]}"#;
        let m: Model3D = serde_json::from_str(old).unwrap();
        let p = m.relief.unwrap().params;
        assert_eq!((p.white, p.gamma, p.steps, p.frame_width), (1.0, 1.0, 0, 0.0));
    }

    #[test]
    fn shape_from_curves_stays_on_them() {
        let sq = vec![vec![[10.0, 20.0], [30.0, 20.0], [30.0, 30.0], [10.0, 30.0]]];
        let p = ShapeParams { profile: ShapeProfile::Round, height: 3.0, base: 2.0, margin: 4.0, cell: 0.25, ..Default::default() };
        let mut m = Model3D::from_shape("k".into(), sq, p).unwrap();
        assert_eq!(m.pos, [6.0, 16.0], "lewy dolny róg = krzywe minus margines");
        assert!((m.size()[2] - 5.0).abs() < 1e-6);
        // przesunięcie (np. nowe zero) przesuwa też zarysy — przeliczenie zostaje na miejscu
        m.translate(cam_geom::Vec2::new(-6.0, -16.0));
        m.set_shape_params(ShapeParams { margin: 2.0, ..p });
        assert_eq!(m.pos, [2.0, 2.0]);
        let json = serde_json::to_string(&m).unwrap();
        assert!(!json.contains("stl_base64"), "kształt zapisany jako zarysy, nie siatka");
        let back: Model3D = serde_json::from_str(&json).unwrap();
        assert_eq!((back.pos, back.size()), (m.pos, m.size()));
        assert_eq!(back.shape.unwrap().params, m.shape.unwrap().params);
        assert_eq!(back.mesh.tris, m.mesh.tris);
    }

    #[test]
    fn side_b_sees_the_bottom_of_the_model() {
        // „T”: półka 30 × 10 (Z 10–15) na słupku 10 × 10 (Z 0–10) — od spodu: słupek i
        // spód półki 10 mm wyżej po odwróceniu
        let mut t = cuboid([10.0, 0.0, 0.0], [20.0, 10.0, 10.0]);
        t.extend(cuboid([0.0, 0.0, 10.0], [30.0, 10.0, 15.0]));
        let m = Model3D::new("t".into(), Mesh { tris: t }, 1.0);
        // płyta 15 mm (jak model), oś odwracania pionowa w x = 15 (środek)
        let mirror = |x: f32, y: f32| (30.0 - x, y);
        let h = m.heights_flipped(1, &mirror, 15.0).unwrap();
        let post = h.height_at(cam_geom::Vec2::new(15.0, 5.0)).unwrap();
        let shelf = h.height_at(cam_geom::Vec2::new(4.0, 5.0)).unwrap();
        assert!(post.abs() < 0.05, "słupek na górze odwróconej płyty: {post}");
        assert!((shelf + 10.0).abs() < 0.05, "spód półki 10 mm niżej: {shelf}");
        // z pamięci przy tym samym kluczu
        assert!(Arc::ptr_eq(&h, &m.heights_flipped(1, &mirror, 15.0).unwrap()));
    }

    #[test]
    fn base64_round_trip() {
        for data in [&b""[..], b"a", b"ab", b"abc", b"abcd", &[0u8, 255, 128, 7, 9]] {
            assert_eq!(b64_decode(&b64_encode(data)).unwrap(), data);
        }
        assert_eq!(b64_encode(b"Man"), "TWFu");
    }

    #[test]
    fn placement_rotation_units_and_save() {
        let mut m = Model3D::new("blok".into(), block(), 1.0);
        assert_eq!(m.size(), [30.0, 20.0, 10.0]);
        // góra modelu na Z = 0, dół na −10
        let zs: Vec<f32> = m.placed().iter().flatten().map(|p| p[2]).collect();
        assert_eq!(zs.iter().cloned().fold(f32::MIN, f32::max), 0.0);
        assert_eq!(zs.iter().cloned().fold(f32::MAX, f32::min), -10.0);
        // obrót wokół X o 90°: wysokość ↔ głębokość
        m.rotate(0);
        assert_eq!(m.size(), [30.0, 10.0, 20.0]);
        m.rotate(0);
        m.rotate(0);
        m.rotate(0);
        assert_eq!(m.rot, IDENTITY, "cztery obroty = bez obrotu");
        // cale, naddatek, położenie
        m.units = 25.4;
        m.top_allowance = 2.0;
        m.pos = [5.0, 5.0];
        m.refresh();
        assert!((m.size()[0] - 762.0).abs() < 1e-3);
        assert!((m.stock_thickness() - (254.0 + 2.0)).abs() < 1e-3);
        assert_eq!(m.footprint().min, cam_geom::Vec2::new(5.0, 5.0));
        // zapis i odczyt
        let json = serde_json::to_string(&m).unwrap();
        let back: Model3D = serde_json::from_str(&json).unwrap();
        assert_eq!(back.size(), m.size());
        assert_eq!(back.mesh.tris, m.mesh.tris);
        assert_eq!((back.units, back.top_allowance, back.pos, back.rot), (m.units, m.top_allowance, m.pos, m.rot));
    }
}
