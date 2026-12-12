//! Historia zmian projektu: cofanie, ponawianie i skok do dowolnego kroku.
//!
//! Każdy krok to pełny stan tego, co użytkownik edytuje: krzywe, operacje,
//! półfabrykat i ustawienia G-code. Zmiana jest wykrywana przez porównanie
//! dokumentu z ostatnim zapisanym krokiem (krzywe — po liczniku zmian), więc
//! historia łapie każdą edycję bez wpisywania jej w każdym miejscu programu.
//! Krzywe są współdzielone między krokami, w których się nie zmieniły.

use cam_i18n::tr;
use crate::doc::{DocContour, Document, ParamEdit, Stock};
use crate::icons::Icon;
use crate::toolbar::Sub;
use cam_ops::Operation;
use cam_post::PostSettings;
use std::rc::Rc;

/// Najwięcej kroków w historii; najstarsze są usuwane.
const MAX_STEPS: usize = 200;

/// Znaczek w rogu ikony kroku: co się stało.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Badge {
    None,
    Add,
    Remove,
    Edit,
    Curves,
    Order,
    On,
    Off,
}

/// Wygląd kroku w panelu historii: ikona, znaczek i operacja (jej kolor).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Mark {
    pub icon: Icon,
    pub badge: Badge,
    pub op: Option<usize>,
}

impl Mark {
    pub fn new(icon: Icon) -> Self {
        Mark { icon, badge: Badge::None, op: None }
    }

    pub fn badge(mut self, b: Badge) -> Self {
        self.badge = b;
        self
    }

    pub fn op(i: usize, op: &Operation, b: Badge) -> Self {
        Mark { icon: Sub::for_op(&op.kind).icon(), badge: b, op: Some(i) }
    }
}

struct Step {
    /// Niepowtarzalny numer kroku (do zapamiętania, który krok jest zapisany w pliku).
    id: u64,
    label: String,
    mark: Mark,
    /// Parametry zmiany (szyk, skala, obrót), jeśli ten krok ją zrobił — do późniejszej edycji.
    param: Option<ParamEdit>,
    contours: Rc<Vec<DocContour>>,
    /// `geom_revision` dokumentu, przy którym zapisano krzywe.
    geom: u64,
    layers: Vec<String>,
    sources: Vec<String>,
    ops: Vec<Operation>,
    stock: Stock,
    post: PostSettings,
}

pub struct History {
    steps: Vec<Step>,
    /// Krok, w którym jest teraz dokument.
    pos: usize,
    /// Zmienia się przy każdej zmianie historii (panel przewija się do bieżącego kroku).
    pub serial: u64,
    next_id: u64,
    /// Krok zapisany w pliku (albo stan zaraz po otwarciu / nowym projekcie).
    saved: Option<u64>,
}

impl History {
    pub fn new(doc: &Document, label: impl Into<String>) -> Self {
        let mut h = History { steps: Vec::new(), pos: 0, serial: 0, next_id: 0, saved: None };
        h.reset(doc, label);
        h
    }

    /// Nowa historia od bieżącego stanu (po otwarciu pliku).
    pub fn reset(&mut self, doc: &Document, label: impl Into<String>) {
        let contours = Rc::new(doc.contours.clone());
        let mut st = step(doc, (Mark::new(Icon::Open), label.into()), contours);
        st.id = self.new_id();
        self.saved = Some(st.id);
        self.steps = vec![st];
        self.pos = 0;
        self.serial += 1;
    }

    fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Dokument zapisany: bieżący stan (z niezatwierdzoną jeszcze zmianą) jest w pliku.
    pub fn mark_saved(&mut self, doc: &mut Document) {
        if self.changed(doc) {
            self.commit(doc);
        }
        self.saved = Some(self.current().id);
    }

    /// Czy są zmiany od ostatniego zapisu (albo od otwarcia pliku).
    pub fn modified(&self, doc: &Document) -> bool {
        self.changed(doc) || self.saved != Some(self.current().id)
    }

    fn current(&self) -> &Step {
        &self.steps[self.pos]
    }

    /// Czy dokument różni się od bieżącego kroku.
    fn changed(&self, doc: &Document) -> bool {
        let c = self.current();
        doc.geom_revision != c.geom
            || doc.ops != c.ops
            || doc.stock != c.stock
            || doc.post != c.post
            || doc.sources != c.sources
            || doc.layers.len() != c.layers.len()
            || doc.layers.iter().zip(&c.layers).any(|(a, b)| &a.name != b)
    }

    /// Wywoływane co klatkę. Zapisuje zmianę jako nowy krok, gdy edycja się
    /// skończyła (`settled`: puszczony przycisk myszy, żadne pole nie jest
    /// edytowane) — przeciąganie suwaka czy krzywej daje jeden krok.
    pub fn track(&mut self, doc: &mut Document, settled: bool) {
        if !self.changed(doc) {
            doc.edit_label = None;
            doc.step_param = None;
            return;
        }
        if settled {
            self.commit(doc);
        }
    }

    fn commit(&mut self, doc: &mut Document) {
        let label = doc.edit_label.take().unwrap_or_else(|| describe(self.current(), doc));
        let contours = if doc.geom_revision == self.current().geom {
            self.current().contours.clone()
        } else {
            Rc::new(doc.contours.clone())
        };
        self.steps.truncate(self.pos + 1);
        let mut st = step(doc, label, contours);
        st.id = self.new_id();
        st.param = doc.step_param.take();
        self.steps.push(st);
        if self.steps.len() > MAX_STEPS {
            self.steps.remove(0);
        }
        self.pos = self.steps.len() - 1;
        self.serial += 1;
    }

    pub fn can_undo(&self) -> bool {
        self.pos > 0
    }

    pub fn can_redo(&self) -> bool {
        self.pos + 1 < self.steps.len()
    }

    /// Cofa jeden krok. Zwraca opis cofniętej zmiany.
    pub fn undo(&mut self, doc: &mut Document) -> Option<String> {
        if self.changed(doc) {
            self.commit(doc); // niezapisana jeszcze zmiana też jest krokiem
        }
        let label = self.current().label.clone();
        self.jump(doc, self.pos.checked_sub(1)?).then_some(label)
    }

    /// Ponawia jeden krok. Zwraca opis przywróconej zmiany.
    pub fn redo(&mut self, doc: &mut Document) -> Option<String> {
        if self.changed(doc) {
            self.commit(doc);
            return None; // po nowej zmianie nie ma czego ponawiać
        }
        let next = self.pos + 1;
        self.jump(doc, next).then(|| self.current().label.clone())
    }

    /// Przywraca dokument do kroku `i`.
    pub fn jump(&mut self, doc: &mut Document, i: usize) -> bool {
        if i >= self.steps.len() || (i == self.pos && !self.changed(doc)) {
            return false;
        }
        if self.changed(doc) {
            self.commit(doc);
        }
        let s = &self.steps[i];
        doc.restore_state((*s.contours).clone(), &s.layers, s.sources.clone(), s.ops.clone(), s.stock.clone(), s.post.clone());
        self.pos = i;
        self.steps[i].geom = doc.geom_revision;
        self.serial += 1;
        true
    }

}

/// Grupa kolejnych kroków pokazywana w panelu jako jedna ikona.
pub struct Group<'a> {
    pub first: usize,
    pub last: usize,
    pub mark: Mark,
    pub labels: Vec<&'a str>,
}

impl History {
    /// Kroki zebrane w grupy: kolejne zmiany tej samej operacji (utworzenie,
    /// krzywe, parametry) albo seria jednakowych zmian (np. kilka przesunięć).
    /// Cofanie dalej działa po jednym kroku.
    pub fn groups(&self) -> Vec<Group<'_>> {
        let mut out: Vec<Group> = Vec::new();
        for (i, s) in self.steps.iter().enumerate() {
            let starts_new = matches!(s.mark.badge, Badge::Add | Badge::Remove) || s.mark.icon == Icon::Open;
            if let Some(g) = out.last_mut().filter(|g| !starts_new && same_subject(&g.mark, &s.mark)) {
                g.last = i;
                g.labels.push(&s.label);
            } else {
                out.push(Group { first: i, last: i, mark: s.mark, labels: vec![&s.label] });
            }
        }
        out
    }

    /// Numer bieżącego kroku.
    pub fn pos(&self) -> usize {
        self.pos
    }

    /// Liczba kroków.
    pub fn len(&self) -> usize {
        self.steps.len()
    }

    /// Parametry zmiany zrobionej w kroku `i` (szyk, skala, obrót).
    pub fn param_edit(&self, i: usize) -> Option<&ParamEdit> {
        self.steps.get(i)?.param.as_ref()
    }

    /// Przywraca krok `i` bez zapisywania bieżących zmian jako kroku — do
    /// przebudowy ostatniej zmiany z innymi parametrami (edycja szyku).
    pub fn revert_to(&mut self, doc: &mut Document, i: usize) {
        let Some(s) = self.steps.get(i) else { return };
        doc.restore_state((*s.contours).clone(), &s.layers, s.sources.clone(), s.ops.clone(), s.stock.clone(), s.post.clone());
        doc.step_param = None;
        self.pos = i;
        self.steps[i].geom = doc.geom_revision;
        self.serial += 1;
    }
}

fn same_subject(a: &Mark, b: &Mark) -> bool {
    match (a.op, b.op) {
        (Some(x), Some(y)) => x == y && a.badge != Badge::Remove,
        (None, None) => a.icon == b.icon && a.icon != Icon::Open,
        _ => false,
    }
}

fn step(doc: &Document, (mark, label): (Mark, String), contours: Rc<Vec<DocContour>>) -> Step {
    Step {
        id: 0,
        label,
        mark,
        param: None,
        contours,
        geom: doc.geom_revision,
        layers: doc.layers.iter().map(|l| l.name.clone()).collect(),
        sources: doc.sources.clone(),
        ops: doc.ops.clone(),
        stock: doc.stock.clone(),
        post: doc.post.clone(),
    }
}

/// Nazwa i ikona zmiany, gdy kod, który ją zrobił, nie podał opisu.
fn describe(prev: &Step, doc: &Document) -> (Mark, String) {
    if doc.geom_revision != prev.geom {
        return (Mark::new(Icon::Curve).badge(Badge::Edit), tr!("Zmiana krzywych").into());
    }
    // dodana / usunięta: pierwsze miejsce, w którym listy się różnią (kopia operacji też się liczy)
    if doc.ops.len() > prev.ops.len() {
        let i = (0..doc.ops.len()).find(|&i| prev.ops.get(i) != Some(&doc.ops[i])).unwrap_or(doc.ops.len() - 1);
        let op = &doc.ops[i];
        return (Mark::op(i, op, Badge::Add), tr!("Nowa operacja: {}", op.name));
    }
    if doc.ops.len() < prev.ops.len() {
        let i = (0..prev.ops.len()).find(|&i| doc.ops.get(i) != Some(&prev.ops[i])).unwrap_or(prev.ops.len() - 1);
        let op = &prev.ops[i];
        return (Mark::op(i, op, Badge::Remove), tr!("Usunięto operację: {}", op.name));
    }
    if doc.ops.len() == prev.ops.len() && doc.ops != prev.ops {
        let changed: Vec<usize> = (0..doc.ops.len()).filter(|&i| doc.ops[i] != prev.ops[i]).collect();
        if changed.len() == 2 && doc.ops[changed[0]] == prev.ops[changed[1]] && doc.ops[changed[1]] == prev.ops[changed[0]] {
            let i = changed[0];
            return (Mark::op(i, &doc.ops[i], Badge::Order), tr!("Kolejność operacji").into());
        }
        if let [i] = changed[..] {
            let (a, b) = (&prev.ops[i], &doc.ops[i]);
            let (badge, what) = if a.contours != b.contours {
                (Badge::Curves, tr!("krzywe"))
            } else if a.name != b.name {
                return (Mark::op(i, b, Badge::Edit), tr!("Nazwa operacji: {}", b.name));
            } else if a.enabled != b.enabled {
                if b.enabled { (Badge::On, tr!("włączona")) } else { (Badge::Off, tr!("wyłączona")) }
            } else if a.tool_id != b.tool_id {
                (Badge::Edit, tr!("narzędzie"))
            } else {
                (Badge::Edit, tr!("parametry"))
            };
            return (Mark::op(i, b, badge), tr!("{}: {}", b.name, what));
        }
        return (Mark::new(Icon::Document).badge(Badge::Edit), tr!("Zmiana operacji").into());
    }
    if doc.stock != prev.stock {
        return (Mark::new(Icon::Stock).badge(Badge::Edit), tr!("Półfabrykat").into());
    }
    if doc.post != prev.post {
        return (Mark::new(Icon::Document).badge(Badge::Edit), tr!("Ustawienia G-code").into());
    }
    (Mark::new(Icon::Document), tr!("Zmiana").into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cam_geom::{Contour, Vec2};

    #[test]
    fn modified_since_save_follows_undo_and_redo() {
        let mut doc = Document::default();
        let mut h = History::new(&doc, "nowy");
        assert!(!h.modified(&doc), "świeży projekt bez zmian");
        doc.stock.thickness = 12.0;
        assert!(h.modified(&doc), "zmiana jeszcze niezatwierdzona też się liczy");
        h.track(&mut doc, true);
        h.mark_saved(&mut doc);
        assert!(!h.modified(&doc));
        doc.stock.thickness = 15.0;
        h.track(&mut doc, true);
        assert!(h.modified(&doc));
        h.undo(&mut doc);
        assert!(!h.modified(&doc), "cofnięte do zapisanego stanu");
        h.undo(&mut doc);
        assert!(h.modified(&doc), "przed zapisanym stanem");
        h.redo(&mut doc);
        assert!(!h.modified(&doc));
        h.reset(&doc, "otwarto");
        assert!(!h.modified(&doc), "po otwarciu pliku bez zmian");
    }

    fn doc_with_square() -> Document {
        let mut d = Document::default();
        let mut sq = Contour::new(true);
        for (x, y) in [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)] {
            sq.verts.push(cam_geom::Vertex::new(x, y, 0.0));
        }
        d.add_contours(&[crate::doc::ClipItem { contour: sq, layer: String::new(), source: String::new() }], Vec2::new(0.0, 0.0));
        d.edit_label = None;
        d
    }

    #[test]
    fn undo_redo_move() {
        let mut d = doc_with_square();
        let mut h = History::new(&d, "Start");
        assert!(d.move_selected(Vec2::new(5.0, 0.0)));
        h.track(&mut d, false); // przeciąganie trwa — jeszcze bez kroku
        assert!(!h.can_undo());
        d.move_selected(Vec2::new(5.0, 0.0));
        h.track(&mut d, true);
        assert_eq!(d.contours[0].bbox.min.x, 10.0);
        assert_eq!(h.pos(), 1, "przeciąganie = jeden krok");

        assert_eq!(h.undo(&mut d).as_deref(), Some("Przesunięcie"));
        assert_eq!(d.contours[0].bbox.min.x, 0.0);
        h.track(&mut d, true);
        assert!(h.can_redo(), "cofnięcie nie może zostać zapisane jako nowa zmiana");
        assert!(h.redo(&mut d).is_some());
        assert_eq!(d.contours[0].bbox.min.x, 10.0);
    }

    #[test]
    fn new_change_drops_redo_and_delete_remaps_ops() {
        let mut d = doc_with_square();
        let sq2 = d.contours[0].contour.clone();
        d.add_contours(&[crate::doc::ClipItem { contour: sq2, layer: String::new(), source: String::new() }], Vec2::new(20.0, 0.0));
        d.ops.push(Operation { contours: vec![0, 1], ..test_op() });
        let mut h = History::new(&d, "Start");

        d.selected = vec![true, false];
        assert_eq!(d.delete_selected(), 1);
        assert_eq!(d.ops[0].contours, vec![0], "operacja wskazuje teraz na przesuniętą krzywą");
        h.track(&mut d, true);
        h.undo(&mut d);
        assert_eq!(d.contours.len(), 2);
        assert_eq!(d.ops[0].contours, vec![0, 1]);

        d.stock.thickness = 12.0;
        h.track(&mut d, true);
        assert!(!h.can_redo());
        let last = h.groups().pop().unwrap();
        assert_eq!((last.labels[0], last.mark.icon), ("Półfabrykat", Icon::Stock));
    }

    #[test]
    fn duplicated_and_disabled_ops_are_named() {
        let mut d = doc_with_square();
        d.ops.push(test_op());
        let mut h = History::new(&d, "Start");
        let copy = d.ops[0].clone();
        d.add_op(copy); // identyczna kopia
        h.track(&mut d, true);
        let last = h.groups().pop().unwrap();
        assert_eq!((last.labels[0], last.mark.badge, last.mark.op), ("Nowa operacja: Profil 1", Badge::Add, Some(1)));
        d.ops[1].enabled = false;
        h.track(&mut d, true);
        let last = h.groups().pop().unwrap();
        assert_eq!(last.labels, vec!["Nowa operacja: Profil 1", "Profil 1: wyłączona"], "ta sama operacja = jedna grupa");
    }

    #[test]
    fn steps_of_one_operation_are_one_group() {
        let mut d = doc_with_square();
        let mut h = History::new(&d, "Start");
        d.add_op(test_op());
        h.track(&mut d, true);
        d.ops[0].contours.push(0);
        h.track(&mut d, true);
        d.ops[0].cut.depth = 7.5;
        h.track(&mut d, true);
        d.move_selected(Vec2::new(1.0, 0.0));
        h.track(&mut d, true);
        d.move_selected(Vec2::new(1.0, 0.0));
        h.track(&mut d, true);
        let g: Vec<(usize, usize)> = h.groups().iter().map(|g| (g.first, g.last)).collect();
        assert_eq!(g, vec![(0, 0), (1, 3), (4, 5)], "start | operacja: 3 kroki | przesunięcia: 2 kroki");
        h.undo(&mut d);
        assert_eq!(h.pos(), 4, "cofanie dalej po jednym kroku");
    }

    #[test]
    fn array_can_be_rebuilt_with_new_parameters() {
        let mut d = doc_with_square();
        let mut h = History::new(&d, "Start");
        assert!(d.array_with_gaps(3, 1, 5.0, 5.0));
        h.track(&mut d, true);
        assert_eq!(d.contours.len(), 3);
        let info = h.param_edit(1).cloned().unwrap();
        assert!(matches!(info, ParamEdit::Array { cols: 3, rows: 1, .. }));
        assert_eq!(info.selection(), &[0]);

        // edycja: powrót do stanu sprzed szyku i szyk z nowymi parametrami
        h.revert_to(&mut d, 0);
        d.selected = vec![false; d.contours.len()];
        for &i in info.selection() {
            d.selected[i] = true;
        }
        assert!(d.array_with_gaps(2, 2, 1.0, 1.0));
        h.track(&mut d, true);
        assert_eq!(d.contours.len(), 4);
        assert_eq!(h.len(), 2, "nowy szyk zastąpił stary krok");
        assert!(matches!(h.param_edit(1), Some(ParamEdit::Array { cols: 2, rows: 2, .. })));

        // skalowanie też da się przebudować
        d.selected = vec![true, false, false, false];
        d.scale_selected(2.0);
        h.track(&mut d, true);
        assert!(matches!(h.param_edit(2), Some(ParamEdit::Scale { pct, .. }) if *pct == 200.0));
    }

    #[test]
    fn machining_order_change_is_one_described_step() {
        let mut d = doc_with_square();
        for n in ["A", "B", "C"] {
            d.ops.push(Operation { name: n.into(), ..test_op() });
        }
        d.op_cache = vec![None, None, None];
        d.selected_op = Some(0);
        let mut h = History::new(&d, "Start");
        d.move_op_to(0, 2); // A na koniec
        h.track(&mut d, true);
        let names: Vec<&str> = d.ops.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names, ["B", "C", "A"]);
        assert_eq!(d.selected_op, Some(2), "zaznaczenie idzie za przeniesioną operacją");
        let last = h.groups().pop().unwrap();
        assert_eq!((last.labels[0], last.mark.badge), ("Kolejność obróbki: A na 3. miejsce", Badge::Order));
        h.undo(&mut d);
        assert_eq!(d.ops[0].name, "A");
    }

    #[test]
    fn grouping_by_tool_keeps_the_cutout_last() {
        let mut d = doc_with_square();
        let op = |name: &str, tool: u32, outside: bool| Operation {
            name: name.into(),
            tool_id: tool,
            kind: if outside {
                cam_ops::OpKind::Profile(Default::default())
            } else {
                cam_ops::OpKind::Pocket(Default::default())
            },
            ..test_op()
        };
        // T1 kieszeń, T2 kieszeń, T1 wycięcie, T2 kieszeń, T1 kieszeń
        d.ops = vec![op("a", 1, false), op("b", 2, false), op("cut", 1, true), op("c", 2, false), op("d", 1, false)];
        d.op_cache = vec![None, None, None, None, None];
        assert_eq!(d.tool_changes(), 4);
        assert_eq!(d.tool_changes_if_grouped(), 2);
        let mut h = History::new(&d, "Start");
        d.group_by_tool();
        h.track(&mut d, true);
        let names: Vec<&str> = d.ops.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names, ["a", "d", "b", "c", "cut"], "grupy narzędzi, wycięcie na końcu");
        assert_eq!(h.groups().pop().unwrap().labels[0], "Kolejność według narzędzi (zmian narzędzia: 4, teraz 2)");
    }

    fn test_op() -> Operation {
        Operation {
            side: cam_ops::Side::A,
            name: "Profil 1".into(),
            enabled: true,
            kind: cam_ops::OpKind::Profile(Default::default()),
            tool_id: 1,
            cut: Default::default(),
            contours: vec![],
        }
    }
}
