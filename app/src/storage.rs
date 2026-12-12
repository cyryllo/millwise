//! Zapis/odczyt: globalna biblioteka narzędzi i maszyn oraz pliki projektu (.millwise).

use cam_i18n::tr;
use crate::doc::{DocContour, Document, Layer, Stock};
use anyhow::{Context, Result};
use cam_geom::Contour;
use cam_ops::{Operation, Tool, ToolLibrary};
use cam_post::{MachineLibrary, PostSettings};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

// ---------- biblioteka narzędzi ----------

/// Plik w katalogu ustawień: ~/.config/millwise (Linux), %APPDATA%\millwise (Windows).
/// Przy pierwszym uruchomieniu po zmianie nazwy kopiuje plik ze starego katalogu „camsoft”.
fn config_file(name: &str) -> Option<PathBuf> {
    let base = dirs::config_dir()?;
    let path = base.join("millwise").join(name);
    let old = base.join("camsoft").join(name);
    if !path.exists() && old.exists() {
        let _ = std::fs::create_dir_all(base.join("millwise"));
        let _ = std::fs::copy(&old, &path);
    }
    Some(path)
}

/// Katalog własnych ikon makr (kopie obrazków wybranych przez użytkownika).
pub fn macro_icons_dir() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("millwise").join("macro-icons"))
}

// ---------- ustawienia programu ----------

/// Język zapisany w ustawieniach (`settings.json`); brak = język systemu.
pub fn saved_language() -> Option<cam_i18n::Lang> {
    let text = std::fs::read_to_string(config_file("settings.json")?).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    cam_i18n::Lang::from_code(v.get("language")?.as_str()?)
}

pub fn save_language(l: cam_i18n::Lang) {
    let Some(p) = config_file("settings.json") else { return };
    let mut v: serde_json::Value = std::fs::read_to_string(&p)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    v["language"] = serde_json::Value::String(l.code().into());
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&p, serde_json::to_string_pretty(&v).unwrap_or_default());
}

/// Ustawienie „symulacja materiału na karcie graficznej” (domyślnie włączone).
pub fn saved_gpu_sim() -> bool {
    let read = || -> Option<bool> {
        let text = std::fs::read_to_string(config_file("settings.json")?).ok()?;
        let v: serde_json::Value = serde_json::from_str(&text).ok()?;
        v.get("gpu_simulation")?.as_bool()
    };
    read().unwrap_or(true)
}

pub fn save_gpu_sim(on: bool) {
    let Some(p) = config_file("settings.json") else { return };
    let mut v: serde_json::Value = std::fs::read_to_string(&p)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    v["gpu_simulation"] = serde_json::Value::Bool(on);
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&p, serde_json::to_string_pretty(&v).unwrap_or_default());
}

/// Ustawienie tak/nie z `settings.json` (np. „machine_control”).
pub fn saved_bool(key: &str, default: bool) -> bool {
    let read = || -> Option<bool> {
        let text = std::fs::read_to_string(config_file("settings.json")?).ok()?;
        let v: serde_json::Value = serde_json::from_str(&text).ok()?;
        v.get(key)?.as_bool()
    };
    read().unwrap_or(default)
}

pub fn save_bool(key: &str, on: bool) {
    let Some(p) = config_file("settings.json") else { return };
    let mut v: serde_json::Value = std::fs::read_to_string(&p)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    v[key] = serde_json::Value::Bool(on);
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&p, serde_json::to_string_pretty(&v).unwrap_or_default());
}

// ---------- ostatnio otwierane ----------

/// Najwięcej zapamiętanych plików na liście „Ostatnio otwierane”.
pub const RECENT_MAX: usize = 8;

/// Ostatnio otwierane pliki (najnowszy pierwszy) z `settings.json`.
pub fn load_recent() -> Vec<PathBuf> {
    let read = || -> Option<Vec<PathBuf>> {
        let text = std::fs::read_to_string(config_file("settings.json")?).ok()?;
        let v: serde_json::Value = serde_json::from_str(&text).ok()?;
        Some(v.get("recent_files")?.as_array()?.iter().filter_map(|x| x.as_str()).map(PathBuf::from).collect())
    };
    read().unwrap_or_default()
}

pub fn save_recent(list: &[PathBuf]) {
    let Some(p) = config_file("settings.json") else { return };
    let mut v: serde_json::Value = std::fs::read_to_string(&p)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    v["recent_files"] = serde_json::Value::Array(list.iter().map(|p| serde_json::Value::String(p.display().to_string())).collect());
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&p, serde_json::to_string_pretty(&v).unwrap_or_default());
}

/// Dopisuje plik na początek listy (bez powtórzeń, najwyżej `RECENT_MAX`).
pub fn push_recent(list: &mut Vec<PathBuf>, path: &Path) {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    list.retain(|p| *p != path);
    list.insert(0, path);
    list.truncate(RECENT_MAX);
}

// ---------- automatyzacja ----------

/// Zapamiętane wybory „co zrobić z warstwą” (nazwa warstwy → kategoria).
pub fn load_layer_rules() -> std::collections::BTreeMap<String, crate::automation::Category> {
    config_file("layer-rules.json")
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save_layer_rules(rules: &std::collections::BTreeMap<String, crate::automation::Category>) {
    if let Some(p) = config_file("layer-rules.json") {
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(t) = serde_json::to_string_pretty(rules) {
            let _ = std::fs::write(p, t);
        }
    }
}

// ---------- grafika ----------

/// Plik-znacznik: ten komputer potrzebuje grafiki przez OpenGL (Vulkan nie otworzył okna).
fn gl_marker() -> Option<PathBuf> {
    config_file("use-opengl")
}

pub fn gl_remembered() -> bool {
    gl_marker().is_some_and(|p| p.exists())
}

pub fn remember_gl() {
    if let Some(p) = gl_marker() {
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(
            &p,
            "Millwise używa tu grafiki przez OpenGL, bo domyślna (Vulkan) nie otworzyła okna.\nUsuń ten plik albo uruchom z --vulkan, żeby spróbować ponownie.\n",
        );
    }
}

pub fn tools_path() -> Option<PathBuf> {
    config_file("tools.json")
}

pub fn load_tools() -> (ToolLibrary, Option<String>) {
    let Some(path) = tools_path() else {
        return (ToolLibrary::with_defaults(), Some(tr!("Brak katalogu konfiguracji — biblioteka nie będzie zapisywana").into()));
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => match serde_json::from_str::<ToolLibrary>(&text) {
            Ok(lib) => (lib, None),
            Err(e) => {
                // nie nadpisujemy uszkodzonego pliku — zachowujemy kopię
                let backup = path.with_extension("json.bak");
                let _ = std::fs::copy(&path, &backup);
                (
                    ToolLibrary::with_defaults(),
                    Some(tr!("Nie można odczytać {}: {}. Kopia: {}", path.display(), e, backup.display())),
                )
            }
        },
        Err(_) => {
            let lib = ToolLibrary::with_defaults();
            let warn = save_tools(&lib).err().map(|e| format!("{e:#}"));
            (lib, warn)
        }
    }
}

pub fn save_tools(lib: &ToolLibrary) -> Result<()> {
    let path = tools_path().context(tr!("Brak katalogu konfiguracji"))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(lib)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

// ---------- maszyny ----------

pub fn machines_path() -> Option<PathBuf> {
    config_file("machines.json")
}

pub fn load_machines() -> (MachineLibrary, Option<String>) {
    let Some(path) = machines_path() else {
        return (MachineLibrary::with_defaults(), None);
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => match serde_json::from_str::<MachineLibrary>(&text) {
            Ok(lib) if !lib.machines.is_empty() => (lib, None),
            Ok(_) => (MachineLibrary::with_defaults(), None),
            Err(e) => {
                let backup = path.with_extension("json.bak");
                let _ = std::fs::copy(&path, &backup);
                (
                    MachineLibrary::with_defaults(),
                    Some(tr!("Nie można odczytać {}: {}. Kopia: {}", path.display(), e, backup.display())),
                )
            }
        },
        Err(_) => {
            let lib = MachineLibrary::with_defaults();
            let warn = save_machines(&lib).err().map(|e| format!("{e:#}"));
            (lib, warn)
        }
    }
}

pub fn save_machines(lib: &MachineLibrary) -> Result<()> {
    let path = machines_path().context(tr!("Brak katalogu konfiguracji"))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(lib)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

// ---------- projekt ----------

#[derive(Serialize, Deserialize)]
struct ProjectFile {
    format: String,
    version: u32,
    source_file: Option<PathBuf>,
    unit_name: String,
    layers: Vec<String>,
    /// Elementy projektu (dodane pliki); starsze projekty ich nie mają.
    #[serde(default)]
    sources: Vec<String>,
    contours: Vec<ProjectContour>,
    stock: Stock,
    operations: Vec<Operation>,
    /// Kopie użytych narzędzi — żeby projekt dało się otworzyć na innym komputerze.
    tools: Vec<Tool>,
    post: PostSettings,
}

#[derive(Serialize, Deserialize)]
struct ProjectContour {
    layer: usize,
    #[serde(default)]
    source: usize,
    contour: Contour,
}

const FORMAT: &str = "millwise-project";
/// Format projektów sprzed zmiany nazwy programu.
const FORMAT_OLD: &str = "camsoft-project";

pub fn save_project(doc: &Document, lib: &ToolLibrary, path: &Path) -> Result<()> {
    let mut tools: Vec<Tool> = Vec::new();
    for op in &doc.ops {
        if let Some(t) = lib.get(op.tool_id) {
            if !tools.iter().any(|x| x.id == t.id) {
                tools.push(t.clone());
            }
        }
    }
    let pf = ProjectFile {
        format: FORMAT.into(),
        version: 1,
        source_file: doc.path.clone(),
        unit_name: doc.unit_name.clone(),
        layers: doc.layers.iter().map(|l| l.name.clone()).collect(),
        sources: doc.sources.clone(),
        contours: doc
            .contours
            .iter()
            .map(|c| ProjectContour { layer: c.layer, source: c.source, contour: c.contour.clone() })
            .collect(),
        stock: doc.stock.clone(),
        operations: doc.ops.clone(),
        tools,
        post: doc.post.clone(),
    };
    std::fs::write(path, serde_json::to_string_pretty(&pf)?)
        .with_context(|| tr!("Nie można zapisać {}", path.display()))?;
    Ok(())
}

/// Wczytuje projekt. Narzędzia z projektu są dopasowywane do biblioteki
/// (po id, potem po numerze i średnicy); brakujące są do niej dodawane.
/// Zwraca dokument i informację, czy biblioteka się zmieniła.
pub fn load_project(path: &Path, lib: &mut ToolLibrary) -> Result<(Document, bool)> {
    let text = std::fs::read_to_string(path).with_context(|| tr!("Nie można odczytać {}", path.display()))?;
    let pf: ProjectFile = serde_json::from_str(&text).context(tr!("Niepoprawny plik projektu"))?;
    if pf.format != FORMAT && pf.format != FORMAT_OLD {
        anyhow::bail!(tr!("To nie jest plik projektu Millwise"));
    }
    let mut lib_changed = false;
    let mut remap: Vec<(u32, u32)> = Vec::new();
    for t in &pf.tools {
        let same = |a: &Tool| (a.diameter - t.diameter).abs() < 1e-9 && a.kind == t.kind;
        let id = if lib.get(t.id).is_some_and(same) {
            t.id
        } else if let Some(m) = lib.tools.iter().find(|a| a.number == t.number && same(a)) {
            m.id
        } else {
            lib_changed = true;
            lib.add(t.clone())
        };
        remap.push((t.id, id));
    }
    let mut ops = pf.operations;
    for op in &mut ops {
        if let Some(&(_, new)) = remap.iter().find(|(old, _)| *old == op.tool_id) {
            op.tool_id = new;
        }
    }
    let mut doc = Document {
        path: pf.source_file,
        project_path: Some(path.to_path_buf()),
        unit_name: pf.unit_name,
        layers: pf.layers.into_iter().map(|name| Layer { name, visible: true }).collect(),
        sources: pf.sources,
        contours: pf
            .contours
            .into_iter()
            .map(|c| {
                let mut d = DocContour::new(c.contour, c.layer);
                d.source = c.source;
                d
            })
            .collect(),
        stock: pf.stock,
        ops,
        post: pf.post,
        ..Default::default()
    };
    doc.finish_load();
    Ok((doc, lib_changed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cam_ops::{CutParams, DrillParams, OpKind, PocketParams, ProfileParams, Tabs};

    /// Każdy łuk w G-code projektu sterownik wykona tak, jak zamierzono — dla
    /// GRBL, FluidNC i LinuxCNC (najostrzejsza tolerancja z INI), a droga z
    /// programu ma tę samą długość co ścieżki (żaden łuk nie stał się pełnym okręgiem).
    fn assert_arcs_ok(doc: &Document, lib: &ToolLibrary) {
        for controller in cam_post::Controller::ALL {
            let machine = cam_post::Machine { controller, ..Default::default() };
            for (name, g) in doc.gcode(lib, &machine).unwrap() {
                let issues = cam_post::check::check_arcs(&g, cam_post::check::LINUXCNC_STRICTEST_TOL);
                assert!(issues.is_empty(), "{controller:?} {name}: {:?}", &issues[..issues.len().min(5)]);
                let len = |pts: &[(cam_ops::P3, bool)]| -> f64 { pts.windows(2).filter(|w| !w[1].1).map(|w| w[0].0.distance(w[1].0)).sum() };
                let expected: f64 = doc.op_cache.iter().flatten().map(|c| len(&c.result.toolpath.polyline(0.002))).sum();
                let got = len(&cam_post::check::trace(&g));
                // program ma też dojazdy między operacjami — dopuszczalnie trochę dłuższy
                assert!(got >= expected * 0.999 && got <= expected * 1.05 + 50.0, "{controller:?} {name}: droga {got:.1} zamiast {expected:.1}");
            }
        }
    }

    /// Buduje projekt demonstracyjny z samples/test.dxf, zapisuje, wczytuje
    /// ponownie i porównuje. Zapisuje też samples/demo.millwise.
    #[test]
    fn project_roundtrip() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut lib = ToolLibrary::with_defaults();
        let mut doc = Document::load_dxf(&root.join("samples/test.dxf")).unwrap();
        let layer = |doc: &Document, name: &str| -> Vec<usize> {
            (0..doc.contours.len()).filter(|&i| doc.layers[doc.contours[i].layer].name == name).collect()
        };
        let mk = |name: &str, kind: OpKind, tool: &Tool, depth: f64, contours: Vec<usize>| {
            let mut cut = CutParams { depth, ..Default::default() };
            cut.apply_tool(tool, cam_ops::DEFAULT_MATERIAL);
            Operation { side: cam_ops::Side::A, name: name.into(), enabled: true, kind, tool_id: tool.id, cut, contours }
        };
        let by_no = |n: u32| lib.tools.iter().find(|t| t.number == n).unwrap().clone();
        let (t6, t3, drill) = (by_no(1), by_no(2), by_no(6));
        doc.add_op(mk("Wiercenie", OpKind::Drill(DrillParams::default()), &drill, 18.0, layer(&doc, "OTWORY")));
        doc.add_op(mk("Kieszeń", OpKind::Pocket(PocketParams::default()), &t6, 4.0, layer(&doc, "KIESZEN")));
        doc.add_op(mk(
            "Profil",
            OpKind::Profile(ProfileParams { tabs: Some(Tabs { count: 4, width: 6.0, height: 2.0 }), ..Default::default() }),
            &t3,
            18.0,
            layer(&doc, "OBRYS"),
        ));
        doc.selected_op = Some(1);
        doc.regenerate(&lib, None);
        let machine = cam_post::Machine::default();
        let g1 = doc.gcode(&lib, &machine).unwrap();
        assert_arcs_ok(&doc, &lib);

        let out = root.join("samples/demo.millwise");
        save_project(&doc, &lib, &out).unwrap();
        // drugi komputer: pusta biblioteka → narzędzia dodane z projektu
        let mut other = ToolLibrary::default();
        let (mut doc2, changed) = load_project(&out, &mut other).unwrap();
        assert!(changed);
        assert_eq!(other.tools.len(), 3);
        doc2.regenerate(&other, None);
        assert_eq!(doc2.ops.len(), 3);
        assert_eq!(doc2.contours.len(), doc.contours.len());
        assert_eq!(doc2.gcode(&other, &machine).unwrap(), g1);
        // ta sama biblioteka → bez zmian
        let (_, changed) = load_project(&out, &mut lib).unwrap();
        assert!(!changed);
    }

    /// Model 3D z operacjami zgrubną i wykańczającą: ścieżki, G-code, zapis i odczyt
    /// projektu (model w środku) dają ten sam G-code; wynik 3D jest brany z pamięci.
    #[test]
    fn model_3d_project() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let lib = ToolLibrary::with_defaults();
        let mesh = cam_io::load_stl(&root.join("samples/model.stl")).unwrap();
        let mut doc = Document::default();
        doc.finish_load();
        doc.set_model(crate::model3d::Model3D::new("model.stl".into(), mesh, 1.0));
        doc.place_at_origin();
        let flat = lib.tools.iter().find(|t| t.number == 1).unwrap().clone();
        let ball = lib.tools.iter().find(|t| matches!(t.kind, cam_ops::ToolKind::BallEnd)).unwrap().clone();
        let low = -doc.stock.model.as_ref().unwrap().heights().unwrap().lowest_top().unwrap();
        let mk = |name: &str, kind: OpKind, tool: &Tool| {
            let mut cut = CutParams { depth: low, ..Default::default() };
            cut.apply_tool(tool, cam_ops::DEFAULT_MATERIAL);
            Operation { side: cam_ops::Side::A, name: name.into(), enabled: true, kind, tool_id: tool.id, cut, contours: vec![] }
        };
        doc.add_op(mk("Zgrubna", OpKind::Rough3D(Default::default()), &flat));
        doc.add_op(mk("Wykańczająca", OpKind::Finish3D(cam_ops::Finish3DParams { stepover: 0.3, ..Default::default() }), &ball));
        doc.regenerate(&lib, None);
        for c in doc.op_cache.iter().flatten() {
            assert!(c.result.warnings.is_empty(), "{:?}", c.result.warnings);
            assert!(c.result.toolpath.moves.len() > 100);
        }
        let machine = cam_post::Machine::default();
        let g1 = doc.gcode(&lib, &machine).unwrap();
        assert!(g1[0].1.lines().count() > 1000);
        assert_arcs_ok(&doc, &lib);
        // ponowne przeliczenie bez zmian: wynik z pamięci (ten sam G-code)
        doc.regenerate(&lib, None);
        assert_eq!(doc.gcode(&lib, &machine).unwrap(), g1);
        let dir = std::env::temp_dir().join(format!("millwise-3d-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("model.millwise");
        save_project(&doc, &lib, &out).unwrap();
        let mut lib2 = lib.clone();
        let (mut doc2, _) = load_project(&out, &mut lib2).unwrap();
        doc2.regenerate(&lib2, None);
        assert_eq!(doc2.gcode(&lib2, &machine).unwrap(), g1);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Dodanie pliku DXF i drugiego projektu do bieżącego: krzywe obok, operacje
    /// wskazują na swoje krzywe, cofnięcie usuwa wszystko, zapis zachowuje elementy.
    #[test]
    fn merge_files_into_project() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut lib = ToolLibrary::with_defaults();
        // własny projekt testowy (samples/demo.millwise zapisuje równolegle inny test)
        let proj_path = std::env::temp_dir().join(format!("millwise-merge-src-{}.millwise", std::process::id()));
        {
            let mut d = Document::load_dxf(&root.join("samples/test.dxf")).unwrap();
            let t = lib.tools[0].clone();
            let cut = CutParams { depth: 3.0, ..Default::default() };
            d.add_op(Operation { side: cam_ops::Side::A, name: "Profil".into(), enabled: true, kind: OpKind::Profile(ProfileParams::default()), tool_id: t.id, cut, contours: vec![0, 2] });
            save_project(&d, &lib, &proj_path).unwrap();
        }
        let (mut doc, _) = load_project(&proj_path, &mut lib).unwrap();
        let proj_name = proj_path.file_name().unwrap().to_string_lossy().into_owned();
        let n0 = doc.contours.len();
        let ops0 = doc.ops.len();
        let right0 = doc.bbox.unwrap().max.x;
        let mut h = crate::history::History::new(&doc, "Start");

        let dxf = Document::load_dxf(&root.join("samples/test.dxf")).unwrap();
        assert_eq!(doc.merge(dxf, None), (n0, 0));
        h.track(&mut doc, true);
        // element bazowy nosi nazwę rysunku, z którego powstał projekt; ten sam plik dodany drugi raz dostaje numer
        assert_eq!(doc.sources, vec!["test.dxf".to_string(), "test.dxf (2)".to_string()]);
        assert!(doc.contours[n0..].iter().all(|c| c.bbox.min.x > right0), "nowe krzywe stoją obok");
        assert!(doc.contours[n0..].iter().all(|c| c.source == 1));
        assert_eq!(doc.selected_count(), n0, "zaznaczone są tylko dodane");
        let layers0 = doc.layers.len();

        let (proj, _) = load_project(&proj_path, &mut lib).unwrap();
        let _ = std::fs::remove_file(&proj_path);
        doc.merge(proj, None);
        h.track(&mut doc, true);
        assert_eq!(doc.ops.len(), ops0 * 2);
        assert_eq!(doc.layers.len(), layers0, "warstwy o tych samych nazwach są łączone");
        assert_eq!(doc.sources[2], proj_name, "dodany projekt z jednym elementem nazywa się jak plik projektu");
        for (a, b) in doc.ops[..ops0].iter().zip(&doc.ops[ops0..]) {
            let shifted: Vec<usize> = a.contours.iter().map(|i| i + 2 * n0).collect();
            assert_eq!(b.contours, shifted, "operacje dodanego projektu wskazują na jego krzywe");
        }

        // zapis i odczyt zachowuje elementy
        let tmp = std::env::temp_dir().join(format!("millwise-merge-{}.millwise", std::process::id()));
        save_project(&doc, &lib, &tmp).unwrap();
        let (back, _) = load_project(&tmp, &mut lib).unwrap();
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(back.sources, doc.sources);
        assert_eq!(back.source_counts(), vec![n0, n0, n0]);

        // cofnięcie dwóch dodań przywraca projekt
        h.undo(&mut doc);
        h.undo(&mut doc);
        assert_eq!((doc.contours.len(), doc.ops.len(), doc.sources.len()), (n0, ops0, 1));
    }
}
