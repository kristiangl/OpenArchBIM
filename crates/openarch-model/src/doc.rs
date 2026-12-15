//! The document: all elements, plus transactions with undo/redo.

use std::collections::BTreeMap;

use crate::sectionbox::SectionBox;
use crate::curve::Curve;
use crate::element::*;
use crate::geom::{polygon_area_abs, Point};
use crate::view::*;

#[derive(Debug, Clone)]
pub(crate) struct Change {
    pub(crate) id: Id,
    pub(crate) before: Option<Element>,
    pub(crate) after: Option<Element>,
}

#[derive(Debug, Clone)]
struct Entry {
    name: String,
    changes: Vec<Change>,
}

#[derive(Debug, Clone)]
pub struct Document {
    pub(crate) elements: BTreeMap<Id, Element>,
    pub(crate) next_id: Id,
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    /// How many of the oldest undo steps have been dropped (`trim_undo`). An edit mark counts from the first step
    /// ever made, so a mark handed out before a trim still names the same step after it.
    undo_base: usize,
    /// How many earlier saves of the project file are kept beside it as numbered backups. Kept in the project
    /// file itself (not an element, so not undone); changing it makes the project unsaved.
    pub(crate) max_backups: u32,
    pub(crate) revision: u64,
    /// Counts every write through a transaction, rollback, undo and redo; keys the solved-family cache.
    pub(crate) edit_count: u64,
    pub(crate) solve_cache: crate::faminst::SolveCache,
    /// Depth of `grouped` calls open; dimension constraints settle when the outermost one ends.
    defer_settle: u32,
    /// Set while the constraint solver itself is moving elements.
    settling: bool,
    pub(crate) key_writing: bool,
    pub(crate) room_cache: std::cell::RefCell<crate::rooms::RoomCache>,
    /// What each view's filters do to its elements, as last worked out (viewfilter.rs).
    pub(crate) filter_cache: std::cell::RefCell<crate::viewfilter::FilterCache>,
    /// Temporary View Properties: the template over a view for now, by view (viewtemplate.rs). Not saved.
    pub(crate) temp_templates: std::cell::RefCell<BTreeMap<Id, Id>>,
    /// Temporary Hide/Isolate and Reveal Hidden Elements: the session's, not saved and not undone.
    pub(crate) display: crate::hide::ViewDisplay,
    /// The phase new physical elements are built in: the active view's (phasing.rs). Not saved.
    pub(crate) creation_phase: Option<Id>,
    /// Which element is the project's phasing, as of a revision (phasing.rs).
    pub(crate) phasing_cache: std::cell::Cell<(Option<u64>, Option<Id>)>,
    /// The design option being edited (designopt.rs). Not saved.
    pub(crate) active_option: Option<Id>,
    /// Set while every opening counts, whatever option it is in (working out infills).
    pub(crate) all_openings: std::cell::Cell<bool>,
    pub(crate) options_cache: std::cell::Cell<(Option<u64>, Option<Id>)>,
    /// The view being drawn, while it is (phasing.rs): openings follow its phase. None outside drawing.
    pub(crate) drawing_view: std::cell::Cell<Option<Id>>,
    /// The phase being exported, while it is (phasing.rs): openings follow it. None outside export.
    pub(crate) export_phase: std::cell::Cell<Option<Id>>,
    /// What the material generator made for the parametric materials, by values and generator version
    /// (generated.rs). Saved with the project, not undone.
    pub(crate) generated: std::cell::RefCell<BTreeMap<String, crate::generated::GeneratedEntry>>,
}

/// Handle passed to a transaction closure. Every change is recorded so the
/// whole transaction can be undone as one step.
pub struct Tx<'a> {
    doc: &'a mut Document,
    changes: Vec<Change>,
}

/// A transaction that ends without `transact` taking its changes was cut short by a panic: put back what it
/// changed, so the model is never left half edited with nothing in the undo history to say so.
impl Drop for Tx<'_> {
    fn drop(&mut self) {
        if !self.changes.is_empty() {
            Document::apply(&mut self.doc.elements, &self.changes, true);
            self.doc.edit_count += 1;
        }
    }
}

impl Tx<'_> {
    pub fn add(&mut self, e: Element) -> Id {
        let id = self.doc.next_id;
        self.doc.next_id += 1;
        self.doc.edit_count += 1;
        self.doc.elements.insert(id, e.clone());
        self.changes.push(Change { id, before: None, after: Some(e) });
        id
    }

    pub fn update(&mut self, id: Id, e: Element) -> Result<(), String> {
        let before = self.doc.elements.get(&id).cloned().ok_or_else(|| format!("no element {id}"))?;
        self.doc.check_key_change(id, &before, &e)?;
        self.doc.check_revision_change(id,&before,Some(&e))?;
        self.doc.edit_count += 1;
        self.doc.elements.insert(id, e.clone());
        self.changes.push(Change { id, before: Some(before), after: Some(e) });
        Ok(())
    }

    pub fn remove(&mut self, id: Id) -> Result<(), String> {
        if let Some(before)=self.doc.get(id){self.doc.check_revision_change(id,before,None)?;}
        if matches!(self.doc.get(id), Some(Element::ProjectParameter(_))) && self.doc.schedules().iter().any(|(_, v)| v.schedule.as_ref().and_then(|s| s.key.as_ref()).is_some_and(|k| k.bindings.values().any(|b| b.project_parameter == Some(id)))) {
            return Err("That parameter is used by a key schedule.".into());
        }
        // area boundaries that followed a deleted wall stay where it put them
        let frozen: Vec<(Id, crate::areas::AreaBoundary, Vec<crate::curve::Curve>)> = if matches!(self.doc.get(id), Some(Element::Wall(_))) {
            let follow: Vec<(Id, crate::areas::AreaBoundary)> = self.doc.iter().filter_map(|(bid, e)| match e { Element::AreaBoundary(b) if b.wall == Some(id) => Some((bid, b.clone())), _ => None }).collect();
            follow.into_iter().map(|(bid, mut b)| { let pieces = self.doc.area_boundary_pieces(bid); b.wall = None; (bid, b, pieces) }).collect()
        } else { vec![] };
        self.doc.edit_count += 1;
        let before = self.doc.elements.remove(&id).ok_or_else(|| format!("no element {id}"))?;
        // a boundary the wall split by the areas beside it stays as its parts, one line each
        for (bid, b, pieces) in frozen {
            if !self.doc.elements.contains_key(&bid) { continue; }
            let mut pieces = pieces.into_iter();
            self.update(bid, Element::AreaBoundary(crate::areas::AreaBoundary { curve: pieces.next().unwrap_or_else(|| b.curve.clone()), ..b.clone() }))?;
            for c in pieces { self.add(Element::AreaBoundary(crate::areas::AreaBoundary { curve: c, pinned: false, ..b.clone() })); }
        }
        let is_annotation = matches!(before, Element::Dimension(_) | Element::Spot(_));
        self.changes.push(Change { id, before: Some(before), after: None });
        let tags:Vec<_>=self.doc.iter().filter_map(|(tid,e)|match e{Element::RoomTag(t) if t.room==id || t.view==id=>Some(tid),Element::RevisionTag(t)if t.cloud==id||t.view==id=>Some(tid),Element::ElementTag(t) if t.element==id||t.view==id=>Some(tid),Element::FamilyInstance(i) if i.face_host.is_some_and(|h|h.element==id)=>Some(tid),Element::AreaTag(t) if t.area==id||t.view==id=>Some(tid),Element::AreaBoundary(b) if b.view==id=>Some(tid),Element::Area(a) if a.view==id=>Some(tid),Element::ColorFillLegend(l) if l.view==id=>Some(tid),Element::ContourLabel(l) if l.view==id=>Some(tid),Element::CadImport(c) if c.view==Some(id)=>Some(tid),Element::RevisionCloud(c)if c.view==id=>Some(tid),_=>None}).collect();
        // one dependant can go with another first (an area's tag with the area, both with their view)
        for tid in tags { if self.doc.elements.contains_key(&tid) { self.remove(tid)?; } }
        if !is_annotation {
            // Remove references before IDs can be reused after a project is reopened.
            let keys: Vec<_> = self.doc.schedules().into_iter().filter_map(|(sid, v)| {
                let mut v = v.clone(); let key = v.schedule.as_mut()?.key.as_mut()?;
                key.assignments.remove(&id).map(|_| (sid, v))
            }).collect();
            for (sid, v) in keys { self.update(sid, Element::View(v))?; }
            let params: Vec<_> = self.doc.project_parameters().into_iter().filter_map(|(pid, p)| { let mut p = p.clone(); p.values.remove(&id).map(|_| (pid, p)) }).collect();
            for (pid, p) in params { self.update(pid, Element::ProjectParameter(p))?; }
            // spots standing on this element go with it
            for sid in self.doc.spots_on(&[id]) {
                if self.doc.elements.contains_key(&sid) {
                    self.remove(sid)?;
                }
            }
            // dimensions that measured this element drop that reference and close up around the gap
            for (did, healed) in self.doc.healed_dimensions(id) {
                match healed {
                    Some(d) => self.update(did, Element::Dimension(d))?,
                    None => self.remove(did)?,
                }
            }
        }
        Ok(())
    }

    pub fn get(&self, id: Id) -> Option<&Element> {
        self.doc.elements.get(&id)
    }

    pub(crate) fn doc_ref(&self) -> &Document {
        self.doc
    }
}

/// The highest a wall can be made by its own height (a wall up to a level is as high as the level makes it).
pub const MAX_WALL_HEIGHT_MM: f64 = 1_000_000.0;

impl Default for Document {
    fn default() -> Self {
        Document { elements: BTreeMap::new(), next_id: 1, undo: vec![], redo: vec![], undo_base: 0, max_backups: crate::store::DEFAULT_BACKUPS, revision: 0, edit_count: 0, solve_cache: Default::default(), defer_settle: 0, settling: false, key_writing: false, room_cache: Default::default(), filter_cache: Default::default(), temp_templates: Default::default(), display: Default::default(), creation_phase: None, phasing_cache: Default::default(), active_option: None, options_cache: Default::default(), all_openings: Default::default(), drawing_view: Default::default(), export_phase: Default::default(), generated: Default::default() }
    }
}

fn layer(material: &str, t: f64, function: LayerFunction, core: bool) -> Layer {
    Layer::new(material, t, function, core)
}

fn void(name: &str, t: f64, core: bool) -> Layer {
    Layer { is_void: true, ..Layer::new(name, t, LayerFunction::ThermalAir, core) }
}

/// Floor layers carry a function too, for the same reasons.
fn floor_layer(material: &str, t: f64, function: LayerFunction) -> Layer {
    layer(material, t, function, function == LayerFunction::Structure)
}

/// What to change in `Document::set_wall_join`. `None` leaves a setting alone.
#[derive(Debug, Clone, Copy, Default)]
pub struct JoinChange {
    pub allowed: Option<bool>,
    pub kind: Option<JoinKind>,
    pub through: Option<Id>,
    pub cleanup: Option<JoinCleanup>,
}

impl Document {
    /// A new project with two levels and a starter set of Australian types.
    pub fn new_project() -> Self {
        let mut d = Document::default();
        use LayerFunction::{Finish1 as F1, Finish2 as F2, Structure as St};
        d.transact("New project", |tx| {
            tx.add(Element::Level(Level::new("Ground", 0.0)));
            tx.add(Element::Level(Level::new("Level 1", 3000.0)));
            for (name, layers) in [
                (
                    "Internal Stud 90",
                    vec![
                        layer("Plasterboard", 13.0, F1, false),
                        layer("Timber Frame", 90.0, St, true),
                        layer("Plasterboard", 13.0, F2, false),
                    ],
                ),
                (
                    "Brick Veneer",
                    vec![
                        layer("Face Brick", 110.0, F1, false),
                        void("Cavity", 40.0, false),
                        layer("Timber Frame", 90.0, St, true),
                        layer("Plasterboard", 13.0, F2, false),
                    ],
                ),
                (
                    "Double Brick Cavity",
                    vec![layer("Face Brick", 110.0, St, true), void("Cavity", 50.0, true), layer("Face Brick", 110.0, St, true)],
                ),
                ("Concrete 200", vec![layer("Concrete", 200.0, St, true)]),
                ("Blockwork 190", vec![layer("Concrete Block", 190.0, St, true)]),
                // WA construction: 90 brick leaves with a 50 cavity, rendered outside and hard plastered inside
                (
                    "Rendered Double Brick 230",
                    vec![
                        layer("Render", 12.0, F1, false),
                        layer("Face Brick", 90.0, St, true),
                        void("Cavity", 50.0, true),
                        layer("Face Brick", 90.0, St, true),
                        layer("Hard Plaster", 10.0, F2, false),
                    ],
                ),
                ("Plastered Brick 90", vec![layer("Hard Plaster", 10.0, F1, false), layer("Face Brick", 90.0, St, true), layer("Hard Plaster", 10.0, F2, false)]),
                ("Rendered Brick 90", vec![layer("Render", 12.0, F1, false), layer("Face Brick", 90.0, St, true)]),
            ] {
                tx.add(Element::WallType(WallType { name: name.into(), layers, wrap_ends: Wrap::None, wrap_inserts: Wrap::None, coarse_fill: default_coarse_fill(), function: WallFunction::default(), info: TypeInfo::default(), sample_height_mm: 6000.0, curtain: None, sweeps: vec![] }));
            }
            for (name, layers) in [
                ("Concrete Slab 200", vec![floor_layer("Concrete", 200.0, St)]),
                ("Timber Floor 190", vec![floor_layer("Timber Flooring", 19.0, F1), floor_layer("Timber Joist", 170.0, St)]),
                ("Concrete Slab 100", vec![floor_layer("Concrete", 100.0, St)]),
            ] {
                tx.add(Element::FloorType(FloorType { name: name.into(), layers, coarse_fill: default_coarse_fill(), function: FloorFunction::default(), info: TypeInfo::default() }));
            }
            tx.add_roof_types();
            for t in crate::ceiling::starter_ceiling_types() {
                tx.add(Element::CeilingType(t));
            }
            for t in crate::topo::starter_toposolid_types() {
                tx.add(Element::ToposolidType(t));
            }
            for t in crate::stairs::starter_stair_types() {
                tx.add(Element::StairType(t));
            }
            for t in crate::railing::starter_railing_types() {
                tx.add(Element::RailingType(t));
            }
            for t in crate::ramp::starter_ramp_types() {
                tx.add(Element::RampType(t));
            }
            let levels: Vec<(Id, String)> = tx
                .doc
                .elements
                .iter()
                .filter_map(|(id, e)| if let Element::Level(l) = e { Some((*id, l.name.clone())) } else { None })
                .collect();
            for (id, name) in levels {
                tx.add(Element::View(View::floor_plan(&name, id)));
            }
            tx.add(Element::View(View::three_d("{3D}")));
            tx.add_starter_families(&[]);
            tx.add_style_defaults();
            Ok(())
        })
        .expect("default project");
        d.ensure_area_schemes().expect("default area schemes");
        d.ensure_site_defaults();
        d.ensure_annotation_defaults();
        d.ensure_view_types();
        d.ensure_view_marker_types();
        // New projects use the supplied head/tail pair; opening an existing project keeps its symbols.
        if let Some((marker, _)) = d.default_view_type(ViewKind::Section).and_then(|id| d.view_type(id)).and_then(|t| t.marker_type).and_then(|id| d.view_marker_type(id).map(|t| (id, t))) {
            let tail = d.annotation_families().into_iter().find(|(_, f)| f.kind == crate::annotation::AnnotationKind::SectionMarker && f.name == "Section Tail").map(|(id, _)| id);
            d.patch_view_marker_type(marker, &serde_json::json!({ "tail": tail })).expect("default section tail");
        }
        d.ensure_detail_defaults();
        d.ensure_curtain_types();
        d.ensure_stacked_wall_types();
        d.ensure_soffit_types().expect("starter soffit types");
        d.undo.clear(); // starting state is not undoable
        d
    }

    /// Run `f` as one undoable step. On error everything it did is rolled back.
    pub fn transact<T>(&mut self, name: &str, f: impl FnOnce(&mut Tx) -> Result<T, String>) -> Result<T, String> {
        let mut tx = Tx { doc: self, changes: Vec::new() };
        let out = f(&mut tx);
        let mut changes = std::mem::take(&mut tx.changes);
        drop(tx);
        match out {
            Ok(v) => {
                // physical elements added while a view of another phase is active are built in that phase
                let added: Vec<Id> = changes.iter().filter(|c| c.before.is_none() && c.after.is_some()).map(|c| c.id).collect();
                if !added.is_empty() {
                    if let Some((pid, before, after)) = self.phase_new_elements(&added) {
                        self.elements.insert(pid, after.clone());
                        self.edit_count += 1;
                        changes.push(Change { id: pid, before: Some(before), after: Some(after) });
                    }
                }
                // elements added while a design option is edited go into it
                if !added.is_empty() {
                    if let Some((oid, before, after)) = self.option_new_elements(&added) {
                        self.elements.insert(oid, after.clone());
                        self.edit_count += 1;
                        changes.push(Change { id: oid, before: Some(before), after: Some(after) });
                    }
                }
                // a door may not sit in a wall of another option, nor a main-model door in an option's wall
                let hosted: Vec<Id> = if changes.iter().any(|c| matches!(c.after, Some(Element::DesignOptions(_)))) {
                    self.iter().filter(|(_, e)| matches!(e, Element::FamilyInstance(_))).map(|(id, _)| id).collect()
                } else {
                    changes.iter().filter(|c| matches!(c.after, Some(Element::FamilyInstance(_)))).map(|c| c.id).collect()
                };
                if let Some(e) = self.option_host_problem(&hosted) {
                    Self::apply(&mut self.elements, &changes, true);
                    self.edit_count += 1;
                    return Err(e);
                }
                // stacked walls and their member walls are kept to each other, in the same undo step
                for c in self.stack_plan(&changes) {
                    match &c.after {
                        Some(e) => {
                            self.elements.insert(c.id, e.clone());
                        }
                        None => {
                            self.elements.remove(&c.id);
                        }
                    }
                    if c.before.is_none() {
                        self.next_id = self.next_id.max(c.id + 1);
                    }
                    self.edit_count += 1;
                    changes.push(c);
                }
                // floors and ceilings carry the shafts through them, in the same undo step
                for c in self.shaft_plan(&changes) {
                    self.elements.insert(c.id, c.after.clone().expect("a shaft plan only updates"));
                    self.edit_count += 1;
                    changes.push(c);
                }
                // infills follow the doors and windows demolished in their walls, in the same undo step
                if changes.iter().any(|c| matches!(c.after.as_ref().or(c.before.as_ref()), Some(Element::Wall(_) | Element::FamilyInstance(_) | Element::FamilyType(_) | Element::Family(_) | Element::Level(_) | Element::Phasing(_) | Element::DesignOptions(_) | Element::WallType(_)))) {
                    for c in self.infill_plan() {
                        match &c.after {
                            Some(e) => {
                                self.elements.insert(c.id, e.clone());
                            }
                            None => {
                                self.elements.remove(&c.id);
                            }
                        }
                        if c.before.is_none() {
                            self.next_id = self.next_id.max(c.id + 1);
                        }
                        self.edit_count += 1;
                        changes.push(c);
                    }
                }
                if !changes.is_empty() {
                    let model = changes.iter().any(|c| !matches!(c.after.as_ref().or(c.before.as_ref()), Some(Element::Dimension(_) | Element::DimensionType(_) | Element::Spot(_) | Element::SpotType(_) | Element::DetailLine(_) | Element::DetailRegion(_) | Element::FilledRegionType(_) | Element::TextNote(_) | Element::TextNoteType(_))));
                    let redo = if model && self.defer_settle == 0 && !self.settling { Some(self.redo.clone()) } else { None };
                    self.undo.push(Entry { name: name.to_string(), changes });
                    self.redo.clear();
                    self.revision += 1;
                    if let Some(redo) = redo {
                        let from = self.undo.len() - 1;
                        if let Err(e) = self.settle(from) {
                            self.redo = redo;
                            return Err(e);
                        }
                    }
                }
                Ok(v)
            }
            Err(e) => {
                Self::apply(&mut self.elements, &changes, true);
                self.edit_count += 1;
                Err(e)
            }
        }
    }

    /// Bring locked and equal dimensions back to what they say after the edits from undo step `from`
    /// on. The solver's own moves are folded into that step. When the constraints cannot all hold
    /// the whole step is undone and the reason returned.
    /// Like `transact`, then runs the dimension solver even when only a dimension changed (switching
    /// Equality on moves the elements now). A refusal undoes the whole change.
    pub(crate) fn transact_solving<T>(&mut self, name: &str, f: impl FnOnce(&mut Tx) -> Result<T, String>) -> Result<T, String> {
        let (n, redo) = (self.undo.len(), self.redo.clone());
        let out = self.transact(name, f)?;
        if let Err(e) = self.settle(n) {
            self.redo = redo;
            return Err(e);
        }
        Ok(out)
    }

    fn settle(&mut self, from: usize) -> Result<(), String> {
        if self.settling || !(self.has_dimension_constraints() || self.has_global_links()) {
            return Ok(());
        }
        self.settling = true;
        // the locks and labels hold, then reporting parameters read what their dimensions measure
        let r = self.solve_dimension_constraints().and_then(|_| self.check_round_holds()).and_then(|_| self.read_reporting());
        self.settling = false;
        match r {
            Ok(()) => {
                if self.undo.len() > from + 1 {
                    let name = self.undo[from].name.clone();
                    let merged: Vec<Change> = self.undo.drain(from..).flat_map(|e| e.changes).collect();
                    self.undo.push(Entry { name, changes: merged });
                }
                Ok(())
            }
            Err(e) => {
                while self.undo.len() > from {
                    let en = self.undo.pop().unwrap();
                    Self::apply(&mut self.elements, &en.changes, true);
                }
                self.edit_count += 1;
                Err(e)
            }
        }
    }

    /// Run `f`, which may make several edits, and fold them into one undo step called `name`.
    /// If `f` fails everything it did is undone and the redo history is left as it was.
    pub fn grouped<T>(&mut self, name: &str, f: impl FnOnce(&mut Self) -> Result<T, String>) -> Result<T, String> {
        let (n, redo) = (self.undo.len(), self.redo.clone());
        self.defer_settle += 1;
        let out = f(self);
        self.defer_settle -= 1;
        match out {
            Ok(v) => {
                if self.undo.len() > n + 1 {
                    let merged: Vec<Change> = self.undo.drain(n..).flat_map(|e| e.changes).collect();
                    self.undo.push(Entry { name: name.to_string(), changes: merged });
                } else if self.undo.len() == n + 1 {
                    self.undo[n].name = name.to_string();
                }
                if self.defer_settle == 0 && self.undo.len() > n {
                    if let Err(e) = self.settle(n) {
                        self.redo = redo;
                        return Err(e);
                    }
                }
                Ok(v)
            }
            Err(e) => {
                while self.undo.len() > n {
                    let en = self.undo.pop().unwrap();
                    Self::apply(&mut self.elements, &en.changes, true);
                }
                self.edit_count += 1;
                self.redo = redo;
                Err(e)
            }
        }
    }

    /// Where the undo history stands, for a dialog that edits live but may still be cancelled
    /// (Type Properties): `fold_since` keeps its edits as one step, `roll_back_to` drops them.
    /// How many numbered backups of the project file a save keeps.
    pub fn max_backups(&self) -> u32 {
        self.max_backups
    }

    /// Sets how many numbered backups a save keeps (0 keeps none). The project then has an unsaved change.
    pub fn set_max_backups(&mut self, count: u32) -> Result<(), String> {
        if count > crate::store::MOST_BACKUPS {
            return Err(format!("At most {} backups can be kept.", crate::store::MOST_BACKUPS));
        }
        if count != self.max_backups {
            self.max_backups = count;
            self.revision += 1;
        }
        Ok(())
    }

    pub fn edit_mark(&self) -> usize {
        self.undo_base + self.undo.len()
    }

    /// Keep only the newest `max` undo steps. Called between requests, never inside one, because the code that
    /// folds and rolls back steps holds positions in the history while it runs.
    pub fn trim_undo(&mut self, max: usize) {
        if self.undo.len() > max && self.defer_settle == 0 && !self.settling {
            let gone = self.undo.len() - max;
            self.undo.drain(..gone);
            self.undo_base += gone;
        }
    }

    /// Put the document right after a request panicked part-way: undo the steps it had finished since `mark`
    /// (the open transaction has already put its own changes back) and clear what it was in the middle of.
    pub fn recover_after_panic(&mut self, mark: usize) {
        self.defer_settle = 0;
        self.settling = false;
        self.key_writing = false;
        self.solve_cache = Default::default();
        self.room_cache = Default::default();
        self.roll_back_to(mark);
        self.edit_count += 1;
    }

    /// Fold the undo steps made since `mark` into one step called `name` (OK or Apply).
    pub fn fold_since(&mut self, mark: usize, name: &str) {
        let n = mark.saturating_sub(self.undo_base).min(self.undo.len());
        if self.undo.len() > n + 1 {
            let merged: Vec<Change> = self.undo.drain(n..).flat_map(|e| e.changes).collect();
            self.undo.push(Entry {
                name: name.to_string(),
                changes: merged,
            });
        } else if self.undo.len() == n + 1 {
            self.undo[n].name = name.to_string();
        }
    }

    /// Undo every step made since `mark` without leaving them to redo (Cancel).
    pub fn roll_back_to(&mut self, mark: usize) {
        let mark = mark.saturating_sub(self.undo_base);
        let mut changed = false;
        while self.undo.len() > mark {
            let en = self.undo.pop().unwrap();
            Self::apply(&mut self.elements, &en.changes, true);
            changed = true;
        }
        if changed {
            self.revision += 1;
            self.edit_count += 1;
        }
    }

    /// Give the latest undo step a more specific name.
    pub(crate) fn rename_last(&mut self, name: &str) {
        if let Some(e) = self.undo.last_mut() {
            e.name = name.to_string();
        }
    }

    fn apply(elements: &mut BTreeMap<Id, Element>, changes: &[Change], backwards: bool) {
        let iter: Box<dyn Iterator<Item = &Change>> = if backwards { Box::new(changes.iter().rev()) } else { Box::new(changes.iter()) };
        for c in iter {
            let target = if backwards { &c.before } else { &c.after };
            match target {
                Some(e) => {
                    elements.insert(c.id, e.clone());
                }
                None => {
                    elements.remove(&c.id);
                }
            }
        }
    }

    pub fn undo(&mut self) -> Option<String> {
        let e = self.undo.pop()?;
        Self::apply(&mut self.elements, &e.changes, true);
        let name = e.name.clone();
        self.redo.push(e);
        self.revision += 1;
        self.edit_count += 1;
        Some(name)
    }

    pub fn redo(&mut self) -> Option<String> {
        let e = self.redo.pop()?;
        Self::apply(&mut self.elements, &e.changes, false);
        let name = e.name.clone();
        self.undo.push(e);
        self.revision += 1;
        self.edit_count += 1;
        Some(name)
    }

    pub fn undo_name(&self) -> Option<&str> {
        self.undo.last().map(|e| e.name.as_str())
    }

    pub fn redo_name(&self) -> Option<&str> {
        self.redo.last().map(|e| e.name.as_str())
    }

    /// Increases on every change, undo and redo. The UI uses it to know when to redraw.
    /// Forget undo history (used after setup steps that are not the user's edits).
    pub(crate) fn clear_history(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn get(&self, id: Id) -> Option<&Element> {
        self.elements.get(&id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (Id, &Element)> {
        self.elements.iter().map(|(k, v)| (*k, v))
    }

    pub fn levels(&self) -> Vec<(Id, &Level)> {
        let mut v: Vec<_> = self
            .iter()
            .filter_map(|(i, e)| if let Element::Level(l) = e { Some((i, l)) } else { None })
            .collect();
        v.sort_by(|a, b| a.1.elevation_mm.partial_cmp(&b.1.elevation_mm).unwrap());
        v
    }

    pub fn wall_types(&self) -> Vec<(Id, &WallType)> {
        self.iter().filter_map(|(i, e)| if let Element::WallType(t) = e { Some((i, t)) } else { None }).collect()
    }

    pub fn floor_types(&self) -> Vec<(Id, &FloorType)> {
        self.iter().filter_map(|(i, e)| if let Element::FloorType(t) = e { Some((i, t)) } else { None }).collect()
    }

    pub fn level(&self, id: Id) -> Option<&Level> {
        match self.get(id)? {
            Element::Level(l) => Some(l),
            _ => None,
        }
    }

    pub fn wall_type(&self, id: Id) -> Option<&WallType> {
        match self.get(id)? {
            Element::WallType(t) => Some(t),
            _ => None,
        }
    }

    pub fn floor_type(&self, id: Id) -> Option<&FloorType> {
        match self.get(id)? {
            Element::FloorType(t) => Some(t),
            _ => None,
        }
    }

    // ---- authoring commands (each is one undo step) ----------------------

    pub fn add_wall(&mut self, wall_type: Id, level: Id, start: Point, end: Point, height_mm: f64) -> Result<Id, String> {
        if self.wall_type(wall_type).is_none() {
            return Err("unknown wall type".into());
        }
        if self.level(level).is_none() {
            return Err("unknown level".into());
        }
        if start.dist(&end) < 1.0 {
            return Err("wall is too short".into());
        }
        if height_mm <= 0.0 {
            return Err("wall height must be positive".into());
        }
        self.add_wall_with(Wall::new(wall_type, level, start, end, height_mm))
    }

    /// Check a wall is one that can exist: known type and level, some length and height, and
    /// for a curved wall an open curve that runs between its ends and bends no tighter than
    /// its thickness allows.
    pub fn check_wall(&self, w: &Wall) -> Result<(), String> {
        if self.wall_type(w.wall_type).is_none() && self.stacked_wall_type(w.wall_type).is_none() {
            return Err("unknown wall type".into());
        }
        if self.level(w.base_level).is_none() {
            return Err("unknown level".into());
        }
        if w.start.dist(&w.end) < 1.0 && w.curve.is_none() {
            return Err("wall is too short".into());
        }
        if w.top_level.is_none() && w.height_mm <= 0.0 {
            return Err("wall height must be positive".into());
        }
        if w.top_level.is_none() && !(w.height_mm <= MAX_WALL_HEIGHT_MM) {
            return Err(format!("a wall can be at most {} m high", MAX_WALL_HEIGHT_MM / 1000.0));
        }
        if let Some(c) = &w.curve {
            if c.is_closed() {
                return Err("a curved wall must be an open curve (a circle is two arc walls)".into());
            }
            if c.start().dist(&w.start) > 1.0 || c.end().dist(&w.end) > 1.0 {
                return Err("the curve must start and end at the ends of the wall".into());
            }
            let path = w.path();
            if path.length() < 1.0 {
                return Err("wall is too short".into());
            }
            // radius of curvature at each bend of the path, against how far the wall reaches to each side
            let (l, r) = self.wall_extents(w);
            let reach = l.max(r);
            for i in 1..path.pts.len() - 1 {
                let (a, b, c2) = (path.pts[i - 1], path.pts[i], path.pts[i + 1]);
                let (d1, d2) = (Point::new(b.x - a.x, b.y - a.y), Point::new(c2.x - b.x, c2.y - b.y));
                let turn = (d1.x * d2.y - d1.y * d2.x).atan2(d1.x * d2.x + d1.y * d2.y).abs();
                if turn > 1e-6 {
                    let radius = (a.dist(&b) + b.dist(&c2)) / 2.0 / turn;
                    if radius < reach + 1.0 {
                        return Err("the curve is too tight for this wall's thickness".into());
                    }
                }
            }
        }
        Ok(())
    }

    /// Add a fully specified wall (location line, constraints and so on).
    pub fn add_wall_with(&mut self, w: Wall) -> Result<Id, String> {
        // a stacked wall type places a stacked wall along the line
        if self.stacked_wall_type(w.wall_type).is_some() {
            self.check_wall(&w)?;
            return self.add_stacked_wall(w.wall_type, &w);
        }
        self.check_wall(&w)?;
        self.transact("Create wall", |tx| Ok(tx.add(Element::Wall(w))))
    }

    /// Add several walls as one undo step (a rectangle or polygon of walls).
    pub fn add_walls_with(&mut self, walls: Vec<Wall>) -> Result<Vec<Id>, String> {
        for w in &walls {
            self.check_wall(w)?;
        }
        if walls.is_empty() {
            return Err("no walls to add".into());
        }
        for w in &walls {
            if let Some(t) = self.stacked_wall_type(w.wall_type) {
                t.check(self)?;
            }
        }
        let stacked: Vec<bool> = walls.iter().map(|w| self.stacked_wall_type(w.wall_type).is_some()).collect();
        self.transact(if walls.len() == 1 { "Create wall" } else { "Create walls" }, |tx| {
            Ok(walls
                .into_iter()
                .zip(stacked)
                .map(|(w, st)| if st { tx.add(Element::StackedWall(crate::stackwall::StackedWall::from_wall(w.wall_type, &w))) } else { tx.add(Element::Wall(w)) })
                .collect())
        })
    }

    pub fn add_floor(&mut self, floor_type: Id, level: Id, boundary: Vec<Point>) -> Result<Id, String> {
        if boundary.len() < 3 || polygon_area_abs(&boundary) < 1.0 {
            return Err("floor boundary needs at least three points enclosing an area".into());
        }
        let n = boundary.len();
        let curves: Vec<Curve> = (0..n).map(|i| Curve::line(boundary[i], boundary[(i + 1) % n])).collect();
        self.add_floor_sketch(floor_type, level, curves, None, None)
    }

    /// Check a sketch the way Finish Edit Mode does and return its loops.
    pub fn check_floor_sketch(&self, curves: &[Curve]) -> Result<Vec<Vec<Curve>>, String> {
        let loops = crate::curve::sketch_loops(curves).map_err(|e| e.to_string())?;
        let polys: Vec<Vec<Point>> = loops.iter().map(|l| crate::curve::loop_polygon(l, 0.5)).collect();
        for r in crate::geom::regions(&polys) {
            if r.area() < 1.0 {
                return Err("the boundary encloses no area".into());
            }
            if crate::geom::triangulate_region(&r).is_none() {
                return Err("the boundary could not be filled: check it for crossing lines".into());
            }
        }
        Ok(loops)
    }

    /// Create a floor from sketch curves (the loose lines of a sketch), with an optional slope
    /// arrow and span direction. The sketch is checked and refused with a message if invalid.
    pub fn add_floor_sketch(&mut self, floor_type: Id, level: Id, curves: Vec<Curve>, slope: Option<SlopeArrow>, span: Option<SpanDirection>) -> Result<Id, String> {
        if self.floor_type(floor_type).is_none() {
            return Err("unknown floor type".into());
        }
        if self.level(level).is_none() {
            return Err("unknown level".into());
        }
        let loops = self.check_floor_sketch(&curves)?;
        self.check_slope(slope.as_ref(), level)?;
        let mut f = Floor::new(floor_type, level, loops);
        f.slope = slope;
        f.span = span;
        self.transact("Create floor", |tx| Ok(tx.add(Element::Floor(f))))
    }

    /// Replace a floor's sketch (Edit Boundary, Finish Edit Mode), one undo step.
    pub fn set_floor_sketch(&mut self, id: Id, curves: Vec<Curve>, slope: Option<SlopeArrow>, span: Option<SpanDirection>) -> Result<(), String> {
        let Some(Element::Floor(f)) = self.get(id).cloned() else { return Err("not a floor".into()) };
        self.refuse_pinned(&[id], "edited")?;
        let loops = self.check_floor_sketch(&curves)?;
        self.check_slope(slope.as_ref(), f.level)?;
        if slope.is_some() && f.shaped() { return Err("A shape edited floor can't take a slope arrow: use Reset Shape first.".into()); }
        let mut nf = f;
        nf.boundary.clear();
        nf.loops = loops;
        nf.slope = slope;
        nf.span = span;
        // points and split lines outside the new boundary go
        Self::keep_floor_points_within(&mut nf);
        self.transact("Edit floor boundary", |tx| tx.update(id, Element::Floor(nf)))
    }

    fn check_slope(&self, s: Option<&SlopeArrow>, level: Id) -> Result<(), String> {
        let Some(s) = s else { return Ok(()) };
        if s.tail.dist(&s.head) < 1.0 {
            return Err("the slope arrow needs a tail and a head that are apart".into());
        }
        for l in [s.tail_level, s.head_level].into_iter().flatten() {
            if self.level(l).is_none() {
                return Err("the slope arrow refers to a level that does not exist".into());
            }
        }
        let _ = level;
        Ok(())
    }

    /// The surface a floor's top lies on: flat at its level plus offset, or tilted by its slope arrow.
    pub fn floor_surface(&self, f: &Floor) -> Option<FloorSurface> {
        let elev = |l: Option<Id>| -> Option<f64> { self.level(l.unwrap_or(f.level)).map(|l| l.elevation_mm) };
        let flat = elev(None)? + f.offset_mm;
        let Some(s) = &f.slope else {
            return Some(FloorSurface { base: flat, origin: Point::new(0.0, 0.0), dir: Point::new(1.0, 0.0), rise: 0.0 });
        };
        let len = s.tail.dist(&s.head);
        if len < 1e-6 {
            return Some(FloorSurface { base: flat, origin: s.tail, dir: Point::new(1.0, 0.0), rise: 0.0 });
        }
        let dir = Point::new((s.head.x - s.tail.x) / len, (s.head.y - s.tail.y) / len);
        let (tail_z, rise) = match s.spec {
            SlopeSpec::HeightAtTail { tail_offset_mm, head_offset_mm } => {
                let tz = elev(s.tail_level)? + tail_offset_mm + f.offset_mm;
                let hz = elev(s.head_level)? + head_offset_mm + f.offset_mm;
                (tz, (hz - tz) / len)
            }
            SlopeSpec::Slope { tail_offset_mm, percent } => (elev(s.tail_level)? + tail_offset_mm + f.offset_mm, percent / 100.0),
        };
        Some(FloorSurface { base: tail_z, origin: s.tail, dir, rise })
    }

    /// Whether an element is pinned (walls, floors, doors and windows can be).
    pub fn is_pinned(&self, id: Id) -> bool {
        match self.get(id) {
            Some(Element::Room(r)) => r.pinned,
            Some(Element::RoomTag(r)) => r.pinned,
            Some(Element::RoomSeparation(r)) => r.pinned,
            Some(Element::RevisionCloud(r)) => r.pinned,
            Some(Element::RevisionTag(r)) => r.pinned,
            Some(Element::ElementTag(t)) => t.pinned,
            Some(Element::Wall(w)) => w.pinned,
            Some(Element::Floor(f)) => f.pinned,
            Some(Element::Ceiling(c)) => c.pinned,
            Some(Element::Soffit(s)) => s.pinned,
            Some(Element::Shaft(s)) => s.pinned,
            Some(Element::ScopeBox(s)) => s.pinned,
            Some(Element::Matchline(m)) => m.pinned,
            Some(Element::ViewReference(r)) => r.pinned,
            Some(Element::Toposolid(t)) => t.pinned,
            Some(Element::ContourLabel(l)) => l.pinned,
            Some(Element::PropertyLine(p)) => p.pinned,
            Some(Element::LineMarking(x)) => x.pinned,
            Some(Element::ParkingRow(x)) => x.pinned,
            Some(Element::Kerb(x)) => x.pinned,
            Some(Element::StructuralColumn(x)) => x.pinned,
            Some(Element::Beam(x)) => x.pinned,
            Some(Element::BeamSystem(x)) => x.pinned,
            Some(Element::Truss(x)) => x.pinned,
            Some(Element::KerbRamp(x)) => x.pinned,
            Some(Element::CadImport(x)) => x.pinned,
            Some(Element::Stair(s)) => s.pinned,
            Some(Element::Railing(r)) => r.pinned,
            Some(Element::Ramp(r)) => r.pinned,
            Some(Element::Area(a)) => a.pinned,
            Some(Element::AreaTag(t)) => t.pinned,
            Some(Element::AreaBoundary(b)) => b.pinned,
            Some(Element::ColorFillLegend(l)) => l.pinned,
            Some(Element::Roof(r)) => r.pinned,
            Some(Element::FamilyInstance(i)) => i.pinned,
            Some(Element::ElevationMarker(m)) => m.pinned,
            Some(Element::Section(s)) => s.pinned,
            Some(Element::Callout(c)) => c.pinned,
            Some(Element::Level(l)) => l.pinned,
            Some(Element::Grid(g)) => g.pinned,
            Some(Element::GroupInstance(g)) => g.pinned,
            Some(Element::LegendComponent(c)) => c.pinned,
            Some(Element::AnnotationSymbol(s)) => s.pinned,
            Some(Element::ImageItem(i)) => i.pinned,
            Some(Element::ModelLine(l)) => l.pinned,
            Some(Element::RefPlane(r)) => r.pinned,
            Some(Element::WallFoundation(f)) => f.pinned,
            Some(Element::IsolatedFooting(f)) => f.pinned,
            Some(Element::SlabEdge(s)) => s.pinned,
            Some(Element::ModelText(t)) => t.pinned,
            _ => false,
        }
    }

    /// Error out when any of `ids` is pinned. `what` completes "cannot be ...".
    pub fn refuse_pinned(&self, ids: &[Id], what: &str) -> Result<(), String> {
        let n = ids.iter().filter(|i| self.is_pinned(**i)).count();
        match n {
            0 => Ok(()),
            1 => Err(format!("a pinned element cannot be {what}; unpin it first")),
            n => Err(format!("{n} pinned elements cannot be {what}; unpin them first")),
        }
    }

    /// Pin or unpin elements (Modify > Pin / Unpin), one undo step. Elements that
    /// cannot be pinned are skipped.
    pub fn set_pinned(&mut self, ids: &[Id], pinned: bool) -> Result<(), String> {
        let mut edits = vec![];
        for &id in ids {
            let mut e = match self.get(id) {
                Some(e @ (Element::StructuralColumn(_) | Element::Beam(_) | Element::BeamSystem(_) | Element::Truss(_) | Element::Wall(_) | Element::Floor(_) | Element::Roof(_) | Element::FamilyInstance(_) | Element::ElevationMarker(_) | Element::Section(_) | Element::Level(_) | Element::Grid(_) | Element::GroupInstance(_) | Element::Room(_) | Element::RoomTag(_) | Element::RoomSeparation(_) | Element::RevisionCloud(_) | Element::RevisionTag(_) | Element::ElementTag(_) | Element::Ceiling(_) | Element::Soffit(_) | Element::Shaft(_) | Element::ScopeBox(_) | Element::Matchline(_) | Element::ViewReference(_) | Element::Toposolid(_) | Element::ContourLabel(_) | Element::PropertyLine(_) | Element::LineMarking(_) | Element::ParkingRow(_) | Element::Kerb(_) | Element::KerbRamp(_) | Element::CadImport(_) | Element::Stair(_) | Element::Railing(_) | Element::Ramp(_) | Element::Area(_) | Element::AreaTag(_) | Element::AreaBoundary(_) | Element::ColorFillLegend(_) | Element::LegendComponent(_) | Element::AnnotationSymbol(_) | Element::ImageItem(_) | Element::ModelLine(_) | Element::RefPlane(_) | Element::WallFoundation(_) | Element::IsolatedFooting(_) | Element::SlabEdge(_) | Element::ModelText(_))) => e.clone(),
                _ => continue,
            };
            match &mut e {
                Element::LegendComponent(c)=>c.pinned=pinned,
                Element::AnnotationSymbol(s)=>s.pinned=pinned,
                Element::ImageItem(i)=>i.pinned=pinned,
                Element::ModelLine(l)=>l.pinned=pinned,
                Element::RefPlane(r)=>r.pinned=pinned,
                Element::WallFoundation(f)=>f.pinned=pinned,
                Element::IsolatedFooting(f)=>f.pinned=pinned,
                Element::SlabEdge(s)=>s.pinned=pinned,
                Element::ModelText(t)=>t.pinned=pinned,
                Element::Room(r)=>r.pinned=pinned,
                Element::RoomTag(r)=>r.pinned=pinned,
                Element::RoomSeparation(r)=>r.pinned=pinned,
                Element::RevisionCloud(r)=>r.pinned=pinned,
                Element::RevisionTag(r)=>r.pinned=pinned,
                Element::ElementTag(t)=>t.pinned=pinned,
                Element::Ceiling(c)=>c.pinned=pinned,
                Element::Soffit(s)=>s.pinned=pinned,
                Element::Shaft(s)=>s.pinned=pinned,
                Element::ScopeBox(s)=>s.pinned=pinned,
                Element::Matchline(m)=>m.pinned=pinned,
                Element::ViewReference(r)=>r.pinned=pinned,
                Element::Toposolid(t)=>t.pinned=pinned,
                Element::ContourLabel(l)=>l.pinned=pinned,
                Element::PropertyLine(p)=>p.pinned=pinned,
                Element::LineMarking(x)=>x.pinned=pinned,
                Element::ParkingRow(x)=>x.pinned=pinned,
                Element::Kerb(x)=>x.pinned=pinned,
                Element::StructuralColumn(x)=>x.pinned=pinned,
                Element::Beam(x)=>x.pinned=pinned,
                Element::BeamSystem(x)=>x.pinned=pinned,
                Element::Truss(x)=>x.pinned=pinned,
                Element::KerbRamp(x)=>x.pinned=pinned,
                Element::CadImport(x)=>x.pinned=pinned,
                Element::Stair(s) => s.pinned = pinned,
                Element::Railing(r) => r.pinned = pinned,
                Element::Ramp(r) => r.pinned = pinned,
                Element::Area(a)=>a.pinned=pinned,
                Element::AreaTag(t)=>t.pinned=pinned,
                Element::AreaBoundary(b)=>b.pinned=pinned,
                Element::ColorFillLegend(l)=>l.pinned=pinned,
                Element::Wall(w) => w.pinned = pinned,
                Element::Floor(f) => f.pinned = pinned,
                Element::Roof(r) => r.pinned = pinned,
                Element::FamilyInstance(i) => i.pinned = pinned,
                Element::ElevationMarker(m) => m.pinned = pinned,
                Element::Section(s) => s.pinned = pinned,
                Element::Callout(c) => c.pinned = pinned,
                Element::Level(l) => l.pinned = pinned,
                Element::Grid(g) => g.pinned = pinned,
                Element::GroupInstance(g) => g.pinned = pinned,
                _ => {}
            }
            if self.get(id) != Some(&e) {
                edits.push((id, e));
            }
        }
        if edits.is_empty() {
            return Ok(());
        }
        self.transact(if pinned { "Pin" } else { "Unpin" }, |tx| {
            for (id, e) in edits {
                tx.update(id, e)?;
            }
            Ok(())
        })
    }

    pub fn delete(&mut self, ids: &[Id]) -> Result<(), String> {
        self.refuse_pinned(ids, "deleted")?;
        for id in ids {
            match self.get(*id) {
                Some(Element::Wall(_)) | Some(Element::Floor(_)) | Some(Element::Roof(_)) | Some(Element::View(_)) => {}
                Some(Element::ViewTemplate(_)) | Some(Element::FamilyInstance(_)) | Some(Element::Grid(_)) | Some(Element::Dimension(_)) | Some(Element::Spot(_)) => {}
                Some(Element::Room(_))|Some(Element::RoomTag(_))|Some(Element::RoomSeparation(_))|Some(Element::Revision(_))|Some(Element::RevisionCloud(_))|Some(Element::RevisionTag(_))|Some(Element::ElementTag(_))|Some(Element::Ceiling(_))|Some(Element::Soffit(_))|Some(Element::Shaft(_))|Some(Element::Matchline(_))|Some(Element::ViewReference(_))|Some(Element::Toposolid(_))|Some(Element::ContourLabel(_))|Some(Element::PropertyLine(_))|Some(Element::LineMarking(_))|Some(Element::ParkingRow(_))|Some(Element::Kerb(_))|Some(Element::KerbRamp(_))|Some(Element::CadImport(_))|Some(Element::Stair(_))|Some(Element::Railing(_))|Some(Element::Ramp(_))|Some(Element::Area(_))|Some(Element::AreaTag(_))|Some(Element::AreaBoundary(_))|Some(Element::ColorFillLegend(_)) => {},
                Some(Element::DetailLine(_)) | Some(Element::DetailRegion(_)) | Some(Element::TextNote(_)) | Some(Element::LegendComponent(_)) | Some(Element::AnnotationSymbol(_)) | Some(Element::ImageItem(_)) | Some(Element::ModelLine(_)) | Some(Element::RefPlane(_)) | Some(Element::WallFoundation(_)) | Some(Element::IsolatedFooting(_)) | Some(Element::SlabEdge(_)) | Some(Element::ModelText(_)) => {}
                Some(Element::StructuralColumn(_)) | Some(Element::Beam(_)) | Some(Element::BeamSystem(_)) | Some(Element::Truss(_)) | Some(Element::PropertyLineTag(_)) => {}
                Some(Element::Sheet(_)) | Some(Element::Viewport(_)) | Some(Element::SheetSchedule(_)) => {}
                Some(Element::SheetCollection(_)) => self.check_collection_delete(*id)?,
                Some(_) => return Err("only walls, floors, roofs, doors, windows, grids, dimensions, spot annotations, detail lines, regions, text notes, views, view templates, sheets, sheet collections and viewports can be deleted for now".into()),
                None => return Err(format!("no element {id}")),
            }
        }
        // doors and windows go with the wall they are hosted in; detail items go with their view
        let mut ids: Vec<Id> = ids.to_vec();
        let views: Vec<Id> = ids.iter().copied().filter(|i| matches!(self.get(*i), Some(Element::View(_)))).collect();
        for (i, e) in self.iter() {
            let view = match e {
                Element::DetailLine(l) => Some(l.view),
                Element::LegendComponent(c) => Some(c.view),
                Element::AnnotationSymbol(s) => Some(s.view),
                Element::ViewReference(r) => Some(r.view),
                Element::ImageItem(i) => Some(i.view),
                Element::DetailRegion(r) => Some(r.view),
                Element::TextNote(t) => Some(t.view),
                Element::PropertyLineTag(t) => Some(t.view),
                _ => None,
            };
            // a wall's footing goes with it, a floor's thickened edge with the floor
            if let Element::WallFoundation(f) = e {
                if ids.contains(&f.wall) && !ids.contains(&i) { ids.push(i); }
            }
            if let Element::SlabEdge(s) = e {
                if ids.contains(&s.floor) && !ids.contains(&i) { ids.push(i); }
            }
            // model lines on a reference plane go with it
            if let Element::ModelLine(l) = e {
                if l.plane.is_some_and(|p| ids.contains(&p)) && !ids.contains(&i) { ids.push(i); }
            }
            // a property line's tags go with it
            if let Element::PropertyLineTag(t) = e {
                if ids.contains(&t.line) && !ids.contains(&i) { ids.push(i); }
            }
            if view.is_some_and(|v| views.contains(&v) || ids.contains(&v)) && !ids.contains(&i) {
                ids.push(i);
            }
            // a viewport goes with its view and with its sheet; a schedule on a sheet with its schedule and its sheet
            if let Element::Viewport(vp) = e {
                if (views.contains(&vp.view) || ids.contains(&vp.sheet)) && !ids.contains(&i) {
                    ids.push(i);
                }
            }
            if let Element::SheetSchedule(s) = e {
                if (views.contains(&s.schedule) || ids.contains(&s.sheet)) && !ids.contains(&i) {
                    ids.push(i);
                }
            }
            // a stair's railings go with it
            if let Element::Railing(r) = e {
                if r.host.is_some_and(|h| ids.contains(&h.stair)) && !ids.contains(&i) {
                    ids.push(i);
                }
            }
            // a toposolid's sub-divisions go with it
            if let Element::Toposolid(t) = e {
                if t.host.is_some_and(|h| ids.contains(&h)) && !ids.contains(&i) {
                    ids.push(i);
                }
            }
        }
        for h in self.hosted_in(&ids.clone()) {
            if !ids.contains(&h) {
                ids.push(h);
            }
        }
        let ids = &ids[..];
        let name = if ids.len() == 1 { "Delete element" } else { "Delete elements" };
        // views that used a deleted template stop pointing at it
        let orphans: Vec<(Id, View)> = self
            .views()
            .into_iter()
            .filter(|(_, v)| v.template.is_some_and(|t| ids.contains(&t)))
            .map(|(i, v)| (i, v.clone()))
            .collect();
        // sheets in a deleted collection leave it
        let loose: Vec<(Id, crate::sheet::Sheet)> = self.sheets().into_iter().filter(|(i, s)| !ids.contains(i) && s.collection.is_some_and(|c| ids.contains(&c))).map(|(i, s)| (i, s.clone())).collect();
        self.transact(name, |tx| {
            for (vid, v) in orphans {
                if !ids.contains(&vid) {
                    tx.update(vid, Element::View(View { template: None, ..v }))?;
                }
            }
            for (sid, s) in loose {
                tx.update(sid, Element::Sheet(crate::sheet::Sheet { collection: None, ..s }))?;
            }
            for id in ids {
                tx.remove(*id)?;
            }
            Ok(())
        })
    }

    pub fn set_wall_type(&mut self, id: Id, wall_type: Id) -> Result<(), String> {
        let Some(Element::Wall(w)) = self.get(id).cloned() else { return Err("not a wall".into()) };
        // a stack's member, or a stacked type: the stack takes the change
        if w.stack.is_some() || self.stacked_wall_type(wall_type).is_some() {
            return self.set_stack_type(id, wall_type).map(|_| ());
        }
        if self.wall_type(wall_type).is_none() {
            return Err("unknown wall type".into());
        }
        if w.wall_type == wall_type {
            return Ok(()); // nothing to do, and no empty undo step
        }
        // a curtain wall has panels and mullions where a door or window would sit in the wall's body
        if self.wall_type(wall_type).is_some_and(|t| t.curtain.is_some()) && self.curtain_of(&w).is_none() {
            let hosted = self.instances().iter().filter(|(_, i)| i.host.is_some_and(|h| h.wall == id)).count();
            if hosted > 0 {
                return Err(format!("This wall has {hosted} door{} or window{} in it. Remove {} before making it a curtain wall.", if hosted == 1 { "" } else { "s" }, if hosted == 1 { "" } else { "s" }, if hosted == 1 { "it" } else { "them" }));
            }
        }
        self.transact("Change wall type", |tx| tx.update(id, Element::Wall(Wall { wall_type, ..w })))
    }

    pub fn set_floor_type(&mut self, id: Id, floor_type: Id) -> Result<(), String> {
        let Some(Element::Floor(f)) = self.get(id).cloned() else { return Err("not a floor".into()) };
        if self.floor_type(floor_type).is_none() {
            return Err("unknown floor type".into());
        }
        if f.floor_type == floor_type {
            return Ok(());
        }
        self.transact("Change floor type", |tx| tx.update(id, Element::Floor(Floor { floor_type, ..f })))
    }

    /// Change a floor's instance properties (Height Offset From Level, Structural, Pinned) with a JSON patch.
    pub fn patch_floor(&mut self, id: Id, patch: &serde_json::Value) -> Result<(), String> {
        let Some(Element::Floor(f)) = self.get(id).cloned() else { return Err("not a floor".into()) };
        let nf: Floor = apply_patch(&f, patch)?;
        if nf == f {
            return Ok(());
        }
        if self.floor_type(nf.floor_type).is_none() {
            return Err("unknown floor type".into());
        }
        if self.level(nf.level).is_none() {
            return Err("unknown level".into());
        }
        if !nf.offset_mm.is_finite() {
            return Err("the offset must be a number".into());
        }
        self.transact("Change floor properties", |tx| tx.update(id, Element::Floor(nf)))
    }

    pub fn set_wall_height(&mut self, id: Id, height_mm: f64) -> Result<(), String> {
        let Some(Element::Wall(w)) = self.get(id).cloned() else { return Err("not a wall".into()) };
        if height_mm <= 0.0 {
            return Err("wall height must be positive".into());
        }
        if !(height_mm <= MAX_WALL_HEIGHT_MM) {
            return Err(format!("a wall can be at most {} m high", MAX_WALL_HEIGHT_MM / 1000.0));
        }
        if w.top_level.is_none() && w.height_mm == height_mm {
            return Ok(());
        }
        let nw = Wall { top_level: None, height_mm, ..w };
        self.check_hosted_fit(id, &nw)?;
        self.transact("Change wall height", |tx| tx.update(id, Element::Wall(nw)))
    }

    // ---- generic property edits (the Properties palette) -------------------

    /// Apply a JSON merge patch to a wall's properties as one undo step. Any
    /// stored property can be changed this way, so new properties need no new
    /// command. `null` resets a property to its default.
    pub fn patch_wall(&mut self, id: Id, patch: &serde_json::Value) -> Result<(), String> {
        let Some(Element::Wall(w)) = self.get(id).cloned() else { return Err("not a wall".into()) };
        let nw: Wall = apply_patch(&w, patch)?;
        if nw == w {
            return Ok(());
        }
        if self.wall_type(nw.wall_type).is_none() {
            return Err("unknown wall type".into());
        }
        if self.level(nw.base_level).is_none() {
            return Err("unknown base level".into());
        }
        match nw.top_level {
            Some(t) if self.level(t).is_none() => return Err("unknown top level".into()),
            None if nw.height_mm <= 0.0 => return Err("wall height must be positive".into()),
            None if !(nw.height_mm <= MAX_WALL_HEIGHT_MM) => return Err(format!("a wall can be at most {} m high", MAX_WALL_HEIGHT_MM / 1000.0)),
            _ => {}
        }
        if nw.start.dist(&nw.end) < 1.0 {
            return Err("wall is too short".into());
        }
        let (z0, z1) = self.wall_extent(&nw);
        if z1 <= z0 {
            return Err("wall top must be above its base".into());
        }
        self.check_hosted_fit(id, &nw)?;
        self.transact("Change wall properties", |tx| tx.update(id, Element::Wall(nw)))
    }

    pub fn views(&self) -> Vec<(Id, &View)> {
        self.elements.iter().filter_map(|(id, e)| if let Element::View(v) = e { Some((*id, v)) } else { None }).collect()
    }

    pub fn view(&self, id: Id) -> Option<&View> {
        match self.get(id) {
            Some(Element::View(v)) => Some(v),
            _ => None,
        }
    }

    pub fn view_templates(&self) -> Vec<(Id, &ViewTemplate)> {
        self.elements.iter().filter_map(|(id, e)| if let Element::ViewTemplate(v) = e { Some((*id, v)) } else { None }).collect()
    }

    pub fn view_template(&self, id: Id) -> Option<&ViewTemplate> {
        match self.get(id) {
            Some(Element::ViewTemplate(v)) => Some(v),
            _ => None,
        }
    }

    /// View names are unique within a kind of view: a floor plan and a ceiling plan can both be called "Level 1".
    pub(crate) fn view_name_taken(&self, name: &str, kind: ViewKind, except: Option<Id>) -> bool {
        self.views().iter().any(|(id, v)| v.name == name && v.view_kind == kind && Some(*id) != except)
    }

    pub fn view_types(&self) -> Vec<(Id, &crate::view::ViewType)> {
        self.elements.iter().filter_map(|(id, e)| if let Element::ViewType(t) = e { Some((*id, t)) } else { None }).collect()
    }

    pub fn view_type(&self, id: Id) -> Option<&crate::view::ViewType> {
        match self.get(id) {
            Some(Element::ViewType(t)) => Some(t),
            _ => None,
        }
    }

    /// The view types a project starts with, one for each kind of view that has types.
    pub const DEFAULT_VIEW_TYPES: [(&'static str, ViewKind); 5] = [
        ("Floor Plan", ViewKind::FloorPlan),
        ("Ceiling Plan", ViewKind::CeilingPlan),
        ("3D View", ViewKind::ThreeD),
        ("Building Elevation", ViewKind::Elevation),
        ("Building Section", ViewKind::Section),
    ];

    /// The type a view of a kind gets when it has none: the first of that kind.
    pub fn default_view_type(&self, kind: ViewKind) -> Option<Id> {
        self.view_types().into_iter().filter(|(_, t)| t.view_kind == kind).map(|(id, _)| id).min()
    }

    /// A view's type: its own, or the default of its kind.
    pub fn view_type_of(&self, v: &View) -> Option<Id> {
        v.view_type.filter(|t| self.view_type(*t).is_some_and(|x| x.view_kind == v.view_kind)).or_else(|| self.default_view_type(v.view_kind))
    }

    /// A copy of a view type under a new name (one undo step): views of it are grouped in the Project Browser.
    pub fn duplicate_view_type(&mut self, id: Id, name: &str) -> Result<Id, String> {
        let t = self.view_type(id).cloned().ok_or("not a view type")?;
        let name = name.trim();
        if name.is_empty() || self.view_types().iter().any(|(_, x)| x.name == name) {
            return Err("A view type needs a name of its own.".into());
        }
        self.transact("Duplicate View Type", |tx| Ok(tx.add(Element::ViewType(crate::view::ViewType { name: name.into(), ..t }))))
    }

    /// Give a project the view types it needs (new projects, and projects saved before view types), and point
    /// the views that have none at the type of their kind. Not an undo step.
    pub fn ensure_view_types(&mut self) {
        let have = |d: &Document, k: ViewKind| d.view_types().iter().any(|(_, t)| t.view_kind == k);
        if Self::DEFAULT_VIEW_TYPES.iter().all(|(_, k)| have(self, *k)) {
            return;
        }
        let _ = self.transact("View types", |tx| {
            let mut ids = Vec::new();
            for (name, kind) in Self::DEFAULT_VIEW_TYPES {
                if !have(tx.doc_ref(), kind) {
                    ids.push((kind, tx.add(Element::ViewType(crate::view::ViewType { name: name.into(), view_kind: kind, template_for_new: None, new_views_dependent: true, marker_type: None }))));
                }
            }
            let plans: Vec<(Id, View)> = tx.doc_ref().views().into_iter().filter(|(_, v)| v.view_type.is_none()).map(|(i, v)| (i, v.clone())).collect();
            for (vid, mut v) in plans {
                if let Some((_, t)) = ids.iter().find(|(k, _)| *k == v.view_kind) {
                    v.view_type = Some(*t);
                    tx.update(vid, Element::View(v))?;
                }
            }
            Ok(())
        });
        self.clear_history();
    }

    /// New Plan: a plan of `view_type`'s kind for each of `levels`. With `skip_existing` a level that already has a
    /// plan of that kind is left alone; otherwise a further one is made and numbered, "Level 1(1)". `scale` is 1:n.
    /// One undo step; the new views in level order.
    pub fn create_plan_views(&mut self, view_type: Id, levels: &[Id], skip_existing: bool, scale: Option<u32>) -> Result<Vec<Id>, String> {
        let vt = self.view_type(view_type).ok_or("unknown view type")?.clone();
        if !matches!(vt.view_kind, ViewKind::FloorPlan | ViewKind::CeilingPlan) {
            return Err("only floor plans and ceiling plans can be made here so far".into());
        }
        if levels.is_empty() {
            return Err("pick at least one level".into());
        }
        if scale == Some(0) {
            return Err("scale must be positive".into());
        }
        let mut todo: Vec<(Id, String)> = Vec::new();
        for &l in levels {
            let lv = self.level(l).ok_or("unknown level")?;
            let has = self.views().iter().any(|(_, v)| v.view_kind == vt.view_kind && v.level == Some(l));
            if has && skip_existing {
                continue;
            }
            if !todo.iter().any(|(x, _)| *x == l) {
                todo.push((l, lv.name.clone()));
            }
        }
        todo.sort_by(|a, b| {
            let z = |id: Id| self.level(id).map_or(0.0, |l| l.elevation_mm);
            z(a.0).total_cmp(&z(b.0))
        });
        let template = vt.template_for_new.filter(|t| self.view_template(*t).is_some_and(|x| x.view_kind == vt.view_kind));
        let mut made: Vec<(Id, View)> = Vec::new();
        let mut names: Vec<String> = Vec::new();
        for (l, base) in todo {
            let taken = |d: &Document, n: &str, names: &[String]| d.view_name_taken(n, vt.view_kind, None) || names.iter().any(|x| x == n);
            let mut name = base.clone();
            let mut k = 1;
            while taken(self, &name, &names) {
                name = format!("{base}({k})");
                k += 1;
            }
            let mut v = if vt.view_kind == ViewKind::CeilingPlan { View::ceiling_plan(&name, l) } else { View::floor_plan(&name, l) };
            v.view_type = Some(view_type);
            if let Some(s) = scale {
                v.settings.scale = s;
            }
            if let Some(t) = template {
                if vt.new_views_dependent {
                    v.template = Some(t);
                } else if let Some(tt) = self.view_template(t) {
                    v.settings = tt.settings.clone();
                }
            }
            names.push(name);
            made.push((0, v));
        }
        if made.is_empty() {
            return Err("every level picked already has a plan of this kind (clear Do not duplicate existing views to make another)".into());
        }
        let label = if vt.view_kind == ViewKind::CeilingPlan { "Create ceiling plan" } else { "Create floor plan" };
        self.transact(label, |tx| Ok(made.into_iter().map(|(_, v)| tx.add(Element::View(v))).collect()))
    }

    /// Apply a JSON merge patch to a view (name, scale, view range, crop,
    /// graphics overrides, template link, and so on).
    pub fn patch_view(&mut self, id: Id, patch: &serde_json::Value) -> Result<(), String> {
        // a dependent view keeps its name and crop; the rest of the change is its primary's
        if let Some((primary, own, shared)) = self.split_dependent_patch(id, patch) {
            return self.grouped("View properties", |d| {
                if own.as_object().is_some_and(|o| !o.is_empty()) {
                    d.patch_view(id, &own)?;
                }
                d.patch_view(primary, &shared)
            });
        }
        let Some(v) = self.view(id).cloned() else { return Err("not a view".into()) };
        let mut nv: View = apply_patch(&v, patch)?;
        // a section box turned on for the first time starts round the whole model
        if nv.section_box.enabled && !v.section_box.enabled && !nv.section_box.has_extent() {
            nv.section_box = SectionBox { rotation_deg: nv.section_box.rotation_deg, ..self.section_box_around_model() };
        }
        // a camera view: its eye and target set the orbit, and an orbit moves them
        if let Some(c) = nv.camera.clone() {
            if nv.camera != v.camera {
                c.check()?;
                nv.orbit = Some(c.orbit());
            } else if nv.orbit != v.orbit {
                if let Some(o) = nv.orbit {
                    nv.camera = Some(c.from_orbit(o));
                }
            }
        }
        if nv == v {
            return Ok(());
        }
        if nv.section_box != v.section_box {
            if nv.view_kind != ViewKind::ThreeD {
                return Err("only a 3D view has a section box".into());
            }
            nv.section_box.check()?;
        }
        if nv.name.trim().is_empty() {
            return Err("a view needs a name".into());
        }
        if self.view_name_taken(&nv.name, nv.view_kind, Some(id)) {
            return Err(format!("a view named '{}' already exists", nv.name));
        }
        if let Some(l) = nv.level {
            if self.level(l).is_none() {
                return Err("unknown level".into());
            }
        }
        if nv.view_type.is_some_and(|t| !self.view_type(t).is_some_and(|t| t.view_kind == nv.view_kind)) {
            return Err("that type belongs to a different kind of view".into());
        }
        if nv.view_kind.is_plan() && nv.level.is_none() {
            return Err("a plan view needs a level".into());
        }
        if nv.settings.scale == 0 {
            return Err("scale must be positive".into());
        }
        check_depth_cue(&nv.settings)?;
        if let Some(t) = nv.template {
            match self.view_template(t) {
                None => return Err("unknown view template".into()),
                Some(t) if t.view_kind != nv.view_kind => return Err("that template is for a different kind of view".into()),
                _ => {}
            }
        }
        if nv.view_kind.is_plan() {
            let eff = if nv.template.is_some() { self.effective_settings_of(&nv) } else { nv.settings.clone() };
            if let Some(r) = self.resolve_view_range(&nv, &eff) {
                if !(r.top >= r.cut && r.cut >= r.bottom && r.bottom >= r.depth) {
                    return Err("view range must run from the top plane down through the cut plane and bottom plane to the view depth".into());
                }
            }
        }
        for l in [nv.underlay.base_level, nv.underlay.top_level].into_iter().flatten() {
            if self.level(l).is_none() {
                return Err("unknown underlay level".into());
            }
        }
        let siblings: Vec<Id> = if nv.view_type != v.view_type {
            nv.elevation.as_ref().and_then(|e| self.elevation_marker(e.marker))
                .map(|m| m.slots.iter().flatten().copied().filter(|other| *other != id).collect()).unwrap_or_default()
        } else { vec![] };
        // a plan callout's crop region and its callout's box are one: the box in the parent plan follows the crop
        let callout = match (nv.callout, nv.crop.region) {
            (Some(cid), Some((a, b))) if nv.view_kind.is_plan() && nv.crop.region != v.crop.region => self.callout(cid).map(|c| {
                let mut c = c.clone();
                c.min = Point::new(a.x.min(b.x), a.y.min(b.y));
                c.max = Point::new(a.x.max(b.x), a.y.max(b.y));
                (cid, c)
            }),
            _ => None,
        };
        if nv.callout != v.callout {
            return Err("a view stays with the callout that made it".into());
        }
        self.transact("Change view properties", |tx| {
            if let Some((cid, c)) = callout {
                tx.update(cid, Element::Callout(c))?;
            }
            for other in siblings {
                if let Some(mut sibling) = tx.doc_ref().view(other).cloned() {
                    sibling.view_type = nv.view_type;
                    tx.update(other, Element::View(sibling))?;
                }
            }
            tx.update(id, Element::View(nv))
        })
    }

    pub fn patch_view_template(&mut self, id: Id, patch: &serde_json::Value) -> Result<(), String> {
        let Some(t) = self.view_template(id).cloned() else { return Err("not a view template".into()) };
        let nt: ViewTemplate = apply_patch(&t, patch)?;
        if nt == t {
            return Ok(());
        }
        if nt.name.trim().is_empty() {
            return Err("a view template needs a name".into());
        }
        if self.view_templates().iter().any(|(i, o)| *i != id && o.name == nt.name) {
            return Err(format!("a view template named '{}' already exists", nt.name));
        }
        check_depth_cue(&nt.settings)?;
        self.transact("Change view template", |tx| tx.update(id, Element::ViewTemplate(nt)))
    }

    /// Duplicate a view ("Level 1 Copy 1"). Detailing and dependent copies come later.
    pub fn duplicate_view(&mut self, id: Id) -> Result<Id, String> {
        let Some(v) = self.view(id).cloned() else { return Err("not a view".into()) };
        let mut n = 1;
        let name = loop {
            let c = format!("{} Copy {n}", v.name);
            if !self.view_name_taken(&c, v.view_kind, None) {
                break c;
            }
            n += 1;
        };
        // a drafting view is what is drawn in it, so its detailing comes along
        let drafting = matches!(v.view_kind, ViewKind::Drafting | ViewKind::Legend);
        let extra = if drafting { self.detail_copies(id, id) } else { vec![] };
        self.transact("Duplicate view", |tx| {
            let nid = tx.add(Element::View(View { name, ..v }));
            for e in extra {
                tx.add(with_view(e, nid));
            }
            Ok(nid)
        })
    }

    pub fn add_floor_plan(&mut self, level: Id, name: &str) -> Result<Id, String> {
        if self.level(level).is_none() {
            return Err("unknown level".into());
        }
        if name.trim().is_empty() || self.view_name_taken(name, ViewKind::FloorPlan, None) {
            return Err("view name is empty or already used".into());
        }
        self.transact("Create floor plan", |tx| Ok(tx.add(Element::View(View::floor_plan(name, level)))))
    }

    /// New view template from a view's current settings (all properties included).
    pub fn create_view_template(&mut self, name: &str, from_view: Id) -> Result<Id, String> {
        let Some(v) = self.view(from_view).cloned() else { return Err("not a view".into()) };
        if name.trim().is_empty() || self.view_templates().iter().any(|(_, t)| t.name == name) {
            return Err("template name is empty or already used".into());
        }
        let t = ViewTemplate {
            name: name.into(),
            view_kind: v.view_kind,
            included: TemplateProp::ALL.into_iter().collect(),
            settings: self.effective_settings(from_view).unwrap_or(v.settings),
        };
        self.transact("Create view template", |tx| Ok(tx.add(Element::ViewTemplate(t))))
    }

    /// The settings a view actually uses: its own, with every property its
    /// template includes taken from the template.
    pub fn effective_settings(&self, id: Id) -> Option<ViewSettings> {
        self.view(id)?;
        // a dependent view shows its primary's settings
        let id = self.annotation_view(id);
        let mut s = self.effective_settings_of(self.view(id)?);
        // Temporary View Properties: a template over the view for now
        if let Some(t) = self.temp_view_template(id).and_then(|t| self.view_template(t)) {
            for p in &t.included {
                s.take(&t.settings, *p);
            }
        }
        Some(s)
    }

    /// Like `effective_settings` for a view value that may not be stored yet.
    pub fn effective_settings_of(&self, v: &View) -> ViewSettings {
        let mut s = v.settings.clone();
        if let Some(t) = v.template.and_then(|t| self.view_template(t)) {
            for p in &t.included {
                s.take(&t.settings, *p);
            }
        }
        s
    }

    /// Elevations of a plan view's range planes.
    pub fn resolve_view_range(&self, view: &View, settings: &ViewSettings) -> Option<ResolvedRange> {
        let assoc = self.level(view.level?)?.elevation_mm;
        let mut elevs: Vec<f64> = self.levels().iter().map(|(_, l)| l.elevation_mm).collect();
        elevs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let plane = |p: &RangePlane, unlimited: f64| -> f64 {
            let base = match p.level {
                RangeLevel::Associated => Some(assoc),
                RangeLevel::Above => elevs.iter().copied().find(|e| *e > assoc + 1e-6),
                RangeLevel::Below => elevs.iter().copied().rev().find(|e| *e < assoc - 1e-6),
                RangeLevel::Level(id) => self.level(id).map(|l| l.elevation_mm),
                RangeLevel::Unlimited => None,
            };
            base.map_or(unlimited, |b| b + p.offset_mm)
        };
        let r = &settings.view_range;
        Some(ResolvedRange {
            top: plane(&r.top, f64::INFINITY),
            cut: assoc + r.cut_offset_mm,
            bottom: plane(&r.bottom, f64::NEG_INFINITY),
            depth: plane(&r.depth, f64::NEG_INFINITY),
        })
    }

    // ---- derived values ---------------------------------------------------

    /// Base and top elevation of a wall, mm.
    /// A wall that lies along another on the same level, over some of its length and height: what a wall
    /// drawn twice by mistake looks like. Straight or curved, either way round. Walls that never stand at
    /// the same time (one demolished in a phase before the other is built) or that sit in different options
    /// of a design option set do not count, nor do the walls that fill demolished openings. Gives the other
    /// wall's type name, for a warning (it is not refused).
    pub fn wall_overlap(&self, id: Id) -> Option<String> {
        let other = self.wall_overlap_with(id)?;
        Some(match self.get(other) {
            Some(Element::Wall(o)) => self.wall_type(o.wall_type).map_or_else(|| "another wall".to_string(), |t| t.name.clone()),
            _ => "another wall".to_string(),
        })
    }

    /// The wall this one overlaps (see `wall_overlap`).
    pub fn wall_overlap_with(&self, id: Id) -> Option<Id> {
        let Some(Element::Wall(w)) = self.get(id) else { return None };
        if w.infill.is_some() {
            return None;
        }
        // the wall's location line as points; a closed curve comes back to its start
        let line = |w: &Wall| -> Vec<Point> {
            match &w.curve {
                None => vec![w.start, w.end],
                Some(c) => {
                    let mut v = c.tessellate(0.5);
                    if c.is_closed() && !v.is_empty() {
                        v.push(v[0]);
                    }
                    v
                }
            }
        };
        let bbox = |v: &[Point]| v.iter().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |b, p| (b.0.min(p.x), b.1.min(p.y), b.2.max(p.x), b.3.max(p.y)));
        let mine = line(w);
        // points along this wall every 25 mm or less, each with the length it stands for
        let mut samples: Vec<(Point, f64)> = vec![];
        for s in mine.windows(2) {
            let len = s[0].dist(&s[1]);
            let n = (len / 25.0).ceil().max(1.0);
            for i in 0..n as usize {
                let t = (i as f64 + 0.5) / n;
                samples.push((Point::new(s[0].x + (s[1].x - s[0].x) * t, s[0].y + (s[1].y - s[0].y) * t), len / n));
            }
        }
        if samples.iter().map(|s| s.1).sum::<f64>() < 1.0 {
            return None;
        }
        let near = |p: Point, v: &[Point]| v.windows(2).map(|s| {
            let (dx, dy) = (s[1].x - s[0].x, s[1].y - s[0].y);
            let l2 = dx * dx + dy * dy;
            let t = if l2 < 1e-9 { 0.0 } else { (((p.x - s[0].x) * dx + (p.y - s[0].y) * dy) / l2).clamp(0.0, 1.0) };
            p.dist(&Point::new(s[0].x + dx * t, s[0].y + dy * t))
        }).fold(f64::MAX, f64::min);
        let b0 = bbox(&mine);
        let (z0, z1) = self.wall_extent(w);
        // the phases a wall stands in, by index: from its Phase Created up to (not including) its Phase Demolished
        let ph = self.phasing().map(|(_, ph)| ph);
        let span = |x: Id| -> (usize, usize) {
            match (ph, self.element_phases(x)) {
                (Some(ph), Some((c, d))) => (ph.index(c).unwrap_or(0), d.and_then(|d| ph.index(d)).unwrap_or(usize::MAX)),
                _ => (0, usize::MAX),
            }
        };
        let (s0, s1) = span(id);
        let opt = self.option_of(id);
        self.iter().find_map(|(other, e)| {
            let Element::Wall(o) = e else { return None };
            if other == id || o.infill.is_some() || o.base_level != w.base_level {
                return None;
            }
            if matches!((opt, self.option_of(other)), (Some(a), Some(b)) if a != b) {
                return None;
            }
            let (t0, t1) = span(other);
            if t0.max(s0) >= t1.min(s1) {
                return None;
            }
            let (y0, y1) = self.wall_extent(o);
            if y1.min(z1) - y0.max(z0) <= 10.0 {
                return None;
            }
            let theirs = line(o);
            let b1 = bbox(&theirs);
            if b1.0 > b0.2 + 2.0 || b0.0 > b1.2 + 2.0 || b1.1 > b0.3 + 2.0 || b0.1 > b1.3 + 2.0 {
                return None;
            }
            // two straight walls must lie on one line; a curve is drawn from facets, so allow for them
            let tol = if w.curve.is_none() && o.curve.is_none() { 1.0 } else { 1.5 };
            let shared: f64 = samples.iter().filter(|(p, _)| near(*p, &theirs) <= tol).map(|s| s.1).sum();
            (shared > 10.0).then_some(other)
        })
    }

    /// The first of these elements that is a wall overlapping another, as a warning for the status bar.
    pub fn walls_overlap_warning(&self, ids: &[Id]) -> Option<String> {
        ids.iter().find_map(|&i| self.wall_overlap(i)).map(|other| format!("The wall overlaps another wall ({other}). One of them may be a mistake."))
    }

    /// Base and top elevation of a wall, mm.
    pub fn wall_extent(&self, w: &Wall) -> (f64, f64) {
        let base = self.level(w.base_level).map_or(0.0, |l| l.elevation_mm) + w.base_offset_mm;
        let top = match w.top_level.and_then(|t| self.level(t)) {
            Some(l) => l.elevation_mm + w.top_offset_mm,
            None => base + w.height_mm,
        };
        (base, top)
    }

    /// How far the wall body reaches to the left and right of its location line
    /// (mm), looking from start to end. The exterior face is on the left.
    pub fn wall_extents(&self, w: &Wall) -> (f64, f64) {
        // the location line names a face or the core relative to the exterior, so a
        // flipped wall measures the same line and then mirrors across it
        let (l, r) = self.wall_type(w.wall_type).map_or((50.0, 50.0), |t| t.extents(w.location_line));
        if w.flipped { (r, l) } else { (l, r) }
    }

    /// The wall's core: its thickness, and how far its centre lies to the left of
    /// the centre of the whole wall body (mm), looking from start to end.
    pub fn wall_core(&self, w: &Wall) -> (f64, f64) {
        let Some(t) = self.wall_type_for(w) else { return (0.0, 0.0) };
        let (cs, ce) = t.core_span();
        let (wl, wr) = self.wall_extents(w);
        ((ce - cs).max(0.0), (wl - (cs + ce) / 2.0) - (wl - wr) / 2.0)
    }

    /// The wall's type as it sits in this wall: layers reversed (and exterior and
    /// interior wrapping swapped) when the wall is flipped. Everything that lays
    /// layers out across the wall goes through this.
    pub fn wall_type_for(&self, w: &Wall) -> Option<crate::element::WallType> {
        use crate::element::Wrap;
        let mut t = self.wall_type(w.wall_type)?.clone();
        if w.flipped {
            t.layers.reverse();
            let swap = |x: Wrap| match x {
                Wrap::Exterior => Wrap::Interior,
                Wrap::Interior => Wrap::Exterior,
                o => o,
            };
            t.wrap_ends = swap(t.wrap_ends);
            t.wrap_inserts = swap(t.wrap_inserts);
        }
        Some(t)
    }

    /// Flip walls (Spacebar or the flip arrows) as one undo step.
    pub fn flip_walls(&mut self, ids: &[Id]) -> Result<(), String> {
        self.refuse_pinned(ids, "flipped")?;
        let mut edits = vec![];
        for &id in ids {
            let Some(Element::Wall(w)) = self.get(id) else { continue };
            let mut nw = w.clone();
            nw.flipped = !nw.flipped;
            edits.push((id, nw));
        }
        if edits.is_empty() {
            return Err("select walls to flip".into());
        }
        self.transact("Flip wall", |tx| {
            for (id, nw) in edits {
                tx.update(id, Element::Wall(nw))?;
            }
            Ok(())
        })
    }

    /// Walls whose end `which` (0 = start, 1 = end) sits on the same node as this
    /// wall's, on the same level, including the wall itself.
    pub fn walls_at_end(&self, id: Id, which: u8) -> Vec<(Id, u8)> {
        let Some(Element::Wall(w)) = self.get(id) else { return vec![] };
        let p = if which == 0 { w.start } else { w.end };
        let mut v = vec![];
        for (oid, e) in self.iter() {
            if let Element::Wall(o) = e {
                if o.base_level != w.base_level {
                    continue;
                }
                for (ow, op) in [(0u8, o.start), (1u8, o.end)] {
                    if op.dist(&p) <= 1.0 {
                        v.push((oid, ow));
                    }
                }
            }
        }
        v
    }

    /// Change how a wall end joins (what the Wall Joins tool does).
    ///
    /// `allowed` applies to this end only (Disallow Join). `kind`, `through` and
    /// `cleanup` apply to every wall end at the same node so the join stays
    /// consistent. `through` names the wall that should run through; the others
    /// butt into it.
    pub fn set_wall_join(&mut self, id: Id, which: u8, c: JoinChange) -> Result<(), String> {
        if which > 1 {
            return Err("end must be 0 (start) or 1 (end)".into());
        }
        let Some(Element::Wall(_)) = self.get(id) else { return Err("not a wall".into()) };
        let at = self.walls_at_end(id, which);
        if let Some(t) = c.through {
            if !at.iter().any(|(w, _)| *w == t) {
                return Err("that wall is not part of this join".into());
            }
        }
        let mut edits: Vec<(Id, Wall)> = vec![];
        for (wid, end) in at {
            let Some(Element::Wall(w)) = self.get(wid).cloned() else { continue };
            let mut nw = w.clone();
            let j = if end == 0 { &mut nw.start_join } else { &mut nw.end_join };
            if wid == id && end == which {
                if let Some(a) = c.allowed {
                    j.allowed = a;
                }
            }
            if let Some(k) = c.kind {
                j.kind = k;
            }
            if let Some(cl) = c.cleanup {
                j.cleanup = cl;
            }
            if let Some(t) = c.through {
                j.through = Some(wid == t);
            }
            if nw != w {
                edits.push((wid, nw));
            }
        }
        if edits.is_empty() {
            return Ok(());
        }
        self.transact("Change wall join", |tx| {
            for (wid, nw) in edits {
                tx.update(wid, Element::Wall(nw))?;
            }
            Ok(())
        })
    }

    /// The walls as join input. A curved wall comes as one wall per facet of its path, mitred
    /// to the next, so joins and layers work on it the way they do on straight walls; ids carry
    /// the wall and the facet number (see `wallpath`).
    /// The walls that clean up with one another, in groups: the main model's, and each design option's (spec 5.2:
    /// an option's walls do not clean up with the main model's).
    pub(crate) fn join_groups(&self) -> Vec<Vec<crate::join::JoinWall>> {
        let member = self.design_options().map(|(_, d)| d.member.clone()).unwrap_or_default();
        let mut by: BTreeMap<Option<Id>, Vec<crate::join::JoinWall>> = BTreeMap::new();
        for (id, e) in self.iter() {
            if let Element::Wall(w) = e {
                if self.curtain_of(w).is_none() && w.infill.is_none() {
                    by.entry(member.get(&id).copied()).or_default().extend(self.wall_facets(id, w));
                }
            }
        }
        by.into_values().collect()
    }

    /// Every wall facet's joined outline, group by group, and the infills' alone.
    fn joined_facets(&self) -> BTreeMap<Id, [Point; 4]> {
        let mut out = BTreeMap::new();
        for g in self.join_groups() {
            out.extend(crate::join::join_walls(&g));
        }
        out.extend(self.infill_outlines());
        out
    }

    pub(crate) fn join_walls_list(&self) -> Vec<crate::join::JoinWall> {
        // curtain walls take no part in joins: they stop at a wall's face, and an embedded one cuts its host
        // nor do infills: one sits in its host's opening, on its own
        self.iter().filter_map(|(id, e)| if let Element::Wall(w) = e { (self.curtain_of(w).is_none() && w.infill.is_none()).then(|| self.wall_facets(id, w)) } else { None }).flatten().collect()
    }

    /// Each infill wall's facets, joined alone (square ends).
    fn infill_outlines(&self) -> BTreeMap<Id, [Point; 4]> {
        let walls: Vec<crate::join::JoinWall> = self.iter().filter_map(|(id, e)| if let Element::Wall(w) = e { w.infill.is_some().then(|| self.wall_facets(id, w)) } else { None }).flatten().collect();
        walls.iter().flat_map(|w| crate::join::join_walls(std::slice::from_ref(w))).collect()
    }

    /// The curtain wall types a project starts with, added to projects saved before curtain walls.
    pub(crate) fn ensure_curtain_types(&mut self) {
        if self.wall_types().iter().any(|(_, t)| t.curtain.is_some()) {
            return;
        }
        let taken: Vec<String> = self.wall_types().iter().map(|(_, t)| t.name.clone()).collect();
        let _ = self.transact("Curtain wall types", |tx| {
            for (name, spec) in crate::curtain::starter_types() {
                if taken.contains(&name) {
                    continue;
                }
                let layers = vec![spec.layer()];
                tx.add(Element::WallType(WallType {
                    name,
                    layers,
                    wrap_ends: Wrap::None,
                    wrap_inserts: Wrap::None,
                    coarse_fill: default_coarse_fill(),
                    function: WallFunction::Exterior,
                    info: TypeInfo::default(),
                    sample_height_mm: 6000.0,
                    curtain: Some(spec),
                    sweeps: vec![],
                }));
            }
            Ok(())
        });
        self.clear_history();
    }

    pub(crate) fn wall_facets(&self, id: Id, w: &Wall) -> Vec<crate::join::JoinWall> {
        use crate::wallpath::facet_id;
        let (left, right) = self.wall_extents(w);
        let facets = w.path().facets();
        let n = facets.len();
        let inner = EndJoin { kind: JoinKind::Miter, ..EndJoin::default() };
        facets
            .into_iter()
            .enumerate()
            .map(|(k, (a, b))| crate::join::JoinWall {
                id: facet_id(id, k),
                level: w.base_level,
                start: a,
                end: b,
                left,
                right,
                start_join: if k == 0 { w.start_join } else { inner },
                end_join: if k + 1 == n { w.end_join } else { inner },
            })
            .collect()
    }

    /// Joined plan outline of every straight wall (corners mitred, T junctions butted).
    /// Curved walls are left out; see `wall_polygons`.
    pub fn wall_outlines(&self) -> BTreeMap<Id, [Point; 4]> {
        let mut by_facet = self.joined_facets();
        self.iter()
            .filter_map(|(id, e)| match e {
                Element::Wall(w) if w.curve.is_none() => by_facet.remove(&crate::wallpath::facet_id(id, 0)).map(|o| (id, o)),
                _ => None,
            })
            .collect()
    }

    /// Joined plan outline of every wall as a polygon: the quad of a straight wall, and for a
    /// curved wall the left side from start to end then the right side back.
    pub fn wall_polygons(&self) -> BTreeMap<Id, Vec<Point>> {
        use crate::wallpath::{facet_id};
        let by_facet = self.joined_facets();
        let mut out = BTreeMap::new();
        for (id, e) in self.iter() {
            let Element::Wall(w) = e else { continue };
            let n = w.path().pts.len() - 1;
            if self.curtain_of(w).is_some() {
                out.insert(id, self.curtain_outline(w));
                continue;
            }
            let quads: Vec<&[Point; 4]> = (0..n).filter_map(|k| by_facet.get(&facet_id(id, k))).collect();
            if quads.len() != n || n == 0 {
                continue;
            }
            // each quad is [start-right, end-right, end-left, start-left]
            let mut poly: Vec<Point> = quads.iter().map(|q| q[3]).collect();
            poly.push(quads[n - 1][2]);
            poly.push(quads[n - 1][1]);
            poly.extend(quads.iter().rev().map(|q| q[0]));
            out.insert(id, poly);
        }
        out
    }

    /// Wall ends that land on another wall (T joins): `(wall, end)` to the host wall.
    /// Ends whose join is disallowed are left out.
    pub fn mid_join_hosts(&self) -> BTreeMap<(Id, u8), Id> {
        use crate::wallpath::{facet_no, wall_of};
        let mut out = BTreeMap::new();
        for walls in self.join_groups() {
        for n in crate::join::classify(&walls) {
            if let crate::join::Node::Mid { e, other } = n {
                let (wall, host) = (wall_of(e.id), wall_of(walls[other].id));
                // only the ends of the wall itself, not the joints between its facets
                let last = self.get(wall).map_or(0, |w| if let Element::Wall(w) = w { w.path().pts.len() - 2 } else { 0 });
                let k = facet_no(e.id);
                if (e.which == 0 && k == 0) || (e.which == 1 && k == last) {
                    out.insert((wall, e.which), host);
                }
            }
        }
        }
        out
    }

    pub fn wall_length_mm(w: &Wall) -> f64 {
        w.length()
    }
}

/// Depth cueing fades from a start to an end along the view depth (the start no further than the end) down to a
/// fade limit, all percentages.
fn check_depth_cue(s: &ViewSettings) -> Result<(), String> {
    let g = &s.graphic_display;
    if g.depth_cue_start > 100 || g.depth_cue_end > 100 || g.depth_cue_fade > 100 {
        return Err("depth cueing values are percentages from 0 to 100".into());
    }
    if g.depth_cue_start > g.depth_cue_end {
        return Err("depth cueing must start no further back than it ends".into());
    }
    if g.transparency > 100 {
        return Err("transparency is a percentage from 0 to 100".into());
    }
    if g.sketchy_jitter > 10 || g.sketchy_extension > 10 {
        return Err("sketchy lines' jitter and extension are 0 to 10".into());
    }
    Ok(())
}

/// Serialise `value`, merge `patch` into it (RFC 7396), and read it back.
pub fn apply_patch<T: serde::Serialize + serde::de::DeserializeOwned>(value: &T, patch: &serde_json::Value) -> Result<T, String> {
    fn merge(target: &mut serde_json::Value, patch: &serde_json::Value) {
        use serde_json::Value;
        if let Value::Object(p) = patch {
            if !target.is_object() {
                *target = Value::Object(Default::default());
            }
            let t = target.as_object_mut().unwrap();
            for (k, v) in p {
                if v.is_null() {
                    t.remove(k);
                } else {
                    merge(t.entry(k.clone()).or_insert(Value::Null), v);
                }
            }
        } else {
            *target = patch.clone();
        }
    }
    let mut v = serde_json::to_value(value).map_err(|e| e.to_string())?;
    merge(&mut v, patch);
    serde_json::from_value(v).map_err(|e| format!("bad value: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    fn setup() -> (Document, Id, Id) {
        let d = Document::new_project();
        let lvl = d.levels()[0].0;
        let wt = d.wall_types()[0].0;
        (d, lvl, wt)
    }

    #[test]
    fn new_project_has_defaults_and_is_clean() {
        let (d, _, _) = setup();
        assert_eq!(d.levels().len(), 2);
        assert!(d.wall_types().len() >= 4);
        assert!(d.floor_types().len() >= 2);
        assert_eq!(d.undo_name(), None);
        let brick = d.wall_types().into_iter().find(|(_, t)| t.name == "Brick Veneer").unwrap().1;
        assert_eq!(brick.thickness_mm(), 253.0);
    }

    #[test]
    fn flipping_a_wall_mirrors_its_layers_across_the_location_line() {
        let (mut d, lvl, _) = setup();
        let brick = d.wall_types().into_iter().find(|(_, t)| t.name == "Brick Veneer").unwrap().0;
        let w = d.add_wall(brick, lvl, p(0., 0.), p(5000., 0.), 2700.).unwrap();
        let first_layer_y = |d: &Document| {
            let g = d.wall_layer_geometry();
            let l = &g[&w].layers[0];
            let ring = &l.shapes[0][0];
            (l.material.clone(), ring.iter().map(|q| q.y).sum::<f64>() / ring.len() as f64)
        };
        let (m0, y0) = first_layer_y(&d);
        let (el, er) = {
            let Some(Element::Wall(x)) = d.get(w) else { panic!() };
            d.wall_extents(x)
        };
        d.flip_walls(&[w]).unwrap();
        assert_eq!(d.undo_name(), Some("Flip wall"));
        let (m1, _) = first_layer_y(&d);
        // the exterior layer is now on the right of the line, and the first layer left is the old interior one
        assert!(y0 > 0.0 || el > er, "exterior starts on the left");
        assert_ne!(m0, m1);
        let Some(Element::Wall(x)) = d.get(w) else { panic!() };
        assert_eq!(d.wall_extents(x), (er, el));
        let g = d.wall_layer_geometry();
        let last = g[&w].layers.last().unwrap();
        assert_eq!(last.material, m0, "old first layer is now last");
        let ring = &last.shapes[0][0];
        assert!(ring.iter().map(|q| q.y).sum::<f64>() < 0.0, "and sits on the right");
        d.undo();
        assert_eq!(first_layer_y(&d).0, m0);
    }

    #[test]
    fn undo_redo_walls() {
        let (mut d, lvl, wt) = setup();
        let w = d.add_wall(wt, lvl, p(0., 0.), p(5000., 0.), 2700.).unwrap();
        assert!(d.get(w).is_some());
        assert_eq!(d.undo_name(), Some("Create wall"));
        assert_eq!(d.undo(), Some("Create wall".to_string()));
        assert!(d.get(w).is_none());
        assert_eq!(d.redo_name(), Some("Create wall"));
        d.redo();
        assert!(d.get(w).is_some());
        // a new change clears the redo stack
        d.undo();
        d.add_wall(wt, lvl, p(0., 0.), p(1000., 0.), 2700.).unwrap();
        assert_eq!(d.redo_name(), None);
    }

    #[test]
    fn a_panic_inside_a_transaction_puts_its_changes_back() {
        let (mut d, _, _) = setup();
        let (before, mark) = (d.iter().count(), d.edit_mark());
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = d.transact("bad", |tx| -> Result<(), String> {
                tx.add(Element::Level(Level::new("x", 1.0)));
                panic!("boom")
            });
        }));
        assert!(r.is_err());
        assert_eq!(d.iter().count(), before);
        assert_eq!(d.edit_mark(), mark);
    }

    #[test]
    fn recovering_after_a_panic_undoes_the_finished_steps_of_a_group() {
        let (mut d, lvl, wt) = setup();
        d.add_wall(wt, lvl, p(0., 0.), p(5000., 0.), 2700.).unwrap();
        let (before, mark) = (d.iter().count(), d.edit_mark());
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = d.grouped("two walls", |d| -> Result<(), String> {
                d.add_wall(wt, lvl, p(0., 1000.), p(5000., 1000.), 2700.)?;
                panic!("boom")
            });
        }));
        assert!(r.is_err());
        assert_eq!(d.iter().count(), before + 1);
        d.recover_after_panic(mark);
        assert_eq!(d.iter().count(), before);
        assert_eq!(d.undo_name(), Some("Create wall"));
        // the document works again afterwards
        d.add_wall(wt, lvl, p(0., 2000.), p(5000., 2000.), 2700.).unwrap();
        assert_eq!(d.iter().count(), before + 1);
    }

    #[test]
    fn trimming_the_undo_history_keeps_edit_marks_true() {
        let (mut d, lvl, wt) = setup();
        for i in 0..5 {
            d.add_wall(wt, lvl, p(0., i as f64 * 1000.), p(5000., i as f64 * 1000.), 2700.).unwrap();
        }
        let mark = d.edit_mark();
        let count = d.iter().count();
        d.add_wall(wt, lvl, p(0., 9000.), p(5000., 9000.), 2700.).unwrap();
        d.add_wall(wt, lvl, p(0., 10000.), p(5000., 10000.), 2700.).unwrap();
        d.trim_undo(3);
        assert_eq!(d.edit_mark(), mark + 2);
        // Cancel in a dialog opened before the trim still drops just its own two steps
        d.roll_back_to(mark);
        assert_eq!(d.iter().count(), count);
        assert_eq!(d.edit_mark(), mark);
        // only the newest steps are left to undo
        assert!(d.undo().is_some());
        assert!(d.undo().is_none());
    }

    #[test]
    fn failed_transaction_rolls_back() {
        let (mut d, lvl, wt) = setup();
        let before = d.iter().count();
        let r: Result<(), String> = d.transact("bad", |tx| {
            tx.add(Element::Level(Level::new("x", 1.0)));
            tx.remove(9999)
        });
        assert!(r.is_err());
        assert_eq!(d.iter().count(), before);
        assert!(d.add_wall(wt, lvl, p(0., 0.), p(0., 0.5), 2700.).is_err());
        assert!(d.add_wall(wt, 9999, p(0., 0.), p(1000., 0.), 2700.).is_err());
    }

    #[test]
    fn change_type_and_height_undo() {
        let (mut d, lvl, wt) = setup();
        let other = d.wall_types()[1].0;
        let w = d.add_wall(wt, lvl, p(0., 0.), p(5000., 0.), 2700.).unwrap();
        d.set_wall_type(w, other).unwrap();
        d.set_wall_type(w, other).unwrap(); // repeating a change adds no undo step
        d.set_wall_height(w, 3300.).unwrap();
        d.set_wall_height(w, 3300.).unwrap();
        let Some(Element::Wall(x)) = d.get(w) else { panic!() };
        assert_eq!((x.wall_type, x.height_mm), (other, 3300.0));
        d.undo();
        d.undo();
        let Some(Element::Wall(x)) = d.get(w) else { panic!() };
        assert_eq!((x.wall_type, x.height_mm), (wt, 2700.0));
    }

    #[test]
    fn floors_validate_boundaries() {
        let (mut d, lvl, _) = setup();
        let ft = d.floor_types()[0].0;
        assert!(d.add_floor(ft, lvl, vec![p(0., 0.), p(1., 1.)]).is_err());
        // bow-tie crosses itself
        assert!(d.add_floor(ft, lvl, vec![p(0., 0.), p(4000., 4000.), p(4000., 0.), p(0., 4000.)]).is_err());
        let f = d.add_floor(ft, lvl, vec![p(0., 0.), p(4000., 0.), p(4000., 3000.), p(0., 3000.)]).unwrap();
        d.delete(&[f]).unwrap();
        assert!(d.get(f).is_none());
        d.undo();
        assert!(d.get(f).is_some());
    }

    fn quarter_wall(d: &mut Document, lvl: Id, wt: Id, r: f64) -> Id {
        let mut w = Wall::new(wt, lvl, p(r, 0.), p(0., r), 2700.);
        w.curve = Some(Curve::Arc { start: p(r, 0.), end: p(0., r), centre: p(0., 0.), ccw: true });
        d.add_wall_with(w).unwrap()
    }

    #[test]
    fn a_curved_wall_gets_one_smooth_shape_per_layer_with_the_right_area() {
        let (mut d, lvl, _) = setup();
        let brick = d.wall_types().into_iter().find(|(_, t)| t.name == "Brick Veneer").unwrap().0;
        let w = quarter_wall(&mut d, lvl, brick, 5000.0);
        let g = d.wall_layer_geometry();
        let layers = &g[&w].layers;
        assert!(layers.len() >= 3);
        let thick: f64 = layers.iter().map(|l| l.thickness).sum();
        let mut area = 0.0;
        for l in layers {
            // each layer is one piece (the facets merge) following the curve
            assert_eq!(l.shapes.len(), 1, "{} should be one piece", l.material);
            assert!(l.shapes[0][0].len() > 20);
            assert_eq!(l.shapes[0].len(), 1, "no holes or slivers");
            area += polygon_area_abs(&l.shapes[0][0]);
        }
        // the band between two arcs: thickness x arc length at the middle of the wall
        let (left, right) = d.wall_extents(match d.get(w) { Some(Element::Wall(w)) => w, _ => panic!() });
        let mid = 5000.0 + (right - left) / 2.0; // left of an anticlockwise path is towards the centre
        let want = thick * mid * std::f64::consts::FRAC_PI_2;
        assert!((area - want).abs() / want < 0.01, "area {area} vs {want}");
        assert_eq!(g[&w].free, [true, true]);
        let poly = &d.wall_polygons()[&w];
        assert!(poly.len() > 40);
        assert!((polygon_area_abs(poly) - want).abs() / want < 0.01);
        assert!(d.wall_outlines().get(&w).is_none());
    }

    #[test]
    fn a_straight_wall_butts_into_the_end_of_a_curved_wall_like_any_other_join() {
        let (mut d, lvl, wt) = setup();
        let c = quarter_wall(&mut d, lvl, wt, 4000.0);
        let s = d.add_wall(wt, lvl, p(0., 4000.), p(-3000., 4000.), 2700.).unwrap();
        // the straight wall starts where the arc ends: they join, so neither end is free
        let g = d.wall_layer_geometry();
        assert!(!g[&c].free[1] && !g[&s].free[0]);
        assert!(g[&c].free[0] && g[&s].free[1]);
        // the join shows in the outlines: the straight wall's start corners sit on the arc wall's end faces
        let o = d.wall_outlines()[&s];
        assert!(o[0].dist(&p(0., 4000.)) < 200.0 && o[3].dist(&p(0., 4000.)) < 200.0);
        // and the host of an end that lands on a curved wall is found by wall, not by facet
        let t = d.add_wall(wt, lvl, p(4000. * 0.7071, 4000. * 0.7071), p(2000., 2000.), 2700.).unwrap();
        let hosts = d.mid_join_hosts();
        assert_eq!(hosts.get(&(t, 0)), Some(&c));
    }

    #[test]
    fn a_curve_that_bends_tighter_than_the_wall_is_thick_is_refused() {
        let (mut d, lvl, _) = setup();
        let brick = d.wall_types().into_iter().find(|(_, t)| t.name == "Brick Veneer").unwrap().0;
        let mut w = Wall::new(brick, lvl, p(100., 0.), p(0., 100.), 2700.);
        w.curve = Some(Curve::Arc { start: p(100., 0.), end: p(0., 100.), centre: p(0., 0.), ccw: true });
        assert!(d.add_wall_with(w).unwrap_err().contains("too tight"));
        // a closed curve is not a wall either
        let mut c = Wall::new(brick, lvl, p(5000., 0.), p(5000., 0.), 2700.);
        c.curve = Some(Curve::Circle { centre: p(0., 0.), radius: 5000.0 });
        assert!(d.add_wall_with(c).is_err());
        // an arc whose ends are not the wall's ends
        let mut m = Wall::new(brick, lvl, p(1., 0.), p(0., 5000.), 2700.);
        m.curve = Some(Curve::Arc { start: p(5000., 0.), end: p(0., 5000.), centre: p(0., 0.), ccw: true });
        assert!(d.add_wall_with(m).unwrap_err().contains("ends"));
    }

    #[test]
    fn wall_extent_follows_levels() {
        let (mut d, lvl, wt) = setup();
        let w = d.add_wall(wt, lvl, p(0., 0.), p(5000., 0.), 2700.).unwrap();
        let Some(Element::Wall(mut wall)) = d.get(w).cloned() else { panic!() };
        assert_eq!(d.wall_extent(&wall), (0.0, 2700.0));
        wall.top_level = Some(d.levels()[1].0);
        wall.top_offset_mm = -200.0;
        assert_eq!(d.wall_extent(&wall), (0.0, 2800.0));
    }

    #[test]
    fn wall_join_settings_apply_to_the_whole_node_and_undo() {
        let (mut d, lvl, wt) = setup();
        let a = d.add_wall(wt, lvl, p(0., 0.), p(4000., 0.), 2700.).unwrap();
        let b = d.add_wall(wt, lvl, p(4000., 0.), p(4000., 3000.), 2700.).unwrap();
        let before = d.wall_outlines();
        d.set_wall_join(a, 1, JoinChange { kind: Some(JoinKind::Miter), ..Default::default() }).unwrap();
        // both ends at the node changed together
        let Some(Element::Wall(wa)) = d.get(a) else { panic!() };
        let Some(Element::Wall(wb)) = d.get(b) else { panic!() };
        assert_eq!(wa.end_join.kind, JoinKind::Miter);
        assert_eq!(wb.start_join.kind, JoinKind::Miter);
        assert_ne!(d.wall_outlines()[&a], before[&a]);
        // making b run through flips the roles
        d.set_wall_join(b, 0, JoinChange { kind: Some(JoinKind::Butt), through: Some(b), ..Default::default() }).unwrap();
        let Some(Element::Wall(wb)) = d.get(b) else { panic!() };
        assert_eq!(wb.start_join.through, Some(true));
        // repeating the same change is a no-op with no undo step
        let depth = d.undo_name().map(|s| s.to_string());
        d.set_wall_join(b, 0, JoinChange { through: Some(b), ..Default::default() }).unwrap();
        assert_eq!(d.undo_name().map(|s| s.to_string()), depth);
        d.undo();
        d.undo();
        assert_eq!(d.wall_outlines(), before);
        assert!(d.set_wall_join(a, 1, JoinChange { through: Some(999), ..Default::default() }).is_err());
    }

    #[test]
    fn disallow_join_affects_only_that_end() {
        let (mut d, lvl, wt) = setup();
        let a = d.add_wall(wt, lvl, p(0., 0.), p(4000., 0.), 2700.).unwrap();
        let b = d.add_wall(wt, lvl, p(4000., 0.), p(4000., 3000.), 2700.).unwrap();
        d.set_wall_join(a, 1, JoinChange { allowed: Some(false), ..Default::default() }).unwrap();
        let Some(Element::Wall(wa)) = d.get(a) else { panic!() };
        let Some(Element::Wall(wb)) = d.get(b) else { panic!() };
        assert!(!wa.end_join.allowed);
        assert!(wb.start_join.allowed);
    }

    #[test]
    fn walls_without_join_fields_still_load() {
        // a wall saved before join settings existed
        let json = r#"{"kind":"Wall","wall_type":1,"start":{"x":0,"y":0},"end":{"x":1000,"y":0},"base_level":1,"top_level":null,"height_mm":2700}"#;
        let e: Element = serde_json::from_str(json).unwrap();
        let Element::Wall(w) = e else { panic!() };
        assert!(w.start_join.allowed && w.end_join.kind == JoinKind::Butt);
    }

    #[test]
    fn location_line_moves_the_wall_body_across_its_layers() {
        let mut d = Document::new_project();
        let lvl = d.levels()[0].0;
        let brick_veneer = d.wall_types()[1].0; // 110 brick, 40 cavity, 90 frame (core), 13 board = 253
        let id = d.add_wall(brick_veneer, lvl, p(0., 0.), p(4000., 0.), 2700.).unwrap();
        let ext = |d: &Document| {
            let Some(Element::Wall(w)) = d.get(id) else { panic!() };
            d.wall_extents(w)
        };
        assert_eq!(ext(&d), (126.5, 126.5));
        let set = |d: &mut Document, ll| d.patch_wall(id, &serde_json::json!({ "location_line": ll })).unwrap();
        set(&mut d, "finish_face_exterior");
        assert_eq!(ext(&d), (0.0, 253.0));
        set(&mut d, "finish_face_interior");
        assert_eq!(ext(&d), (253.0, 0.0));
        set(&mut d, "core_face_exterior"); // core starts 150 in
        assert_eq!(ext(&d), (150.0, 103.0));
        set(&mut d, "core_centreline"); // core 150..240
        assert_eq!(ext(&d), (195.0, 58.0));
        d.undo();
        assert_eq!(ext(&d), (150.0, 103.0));
    }

    #[test]
    fn new_project_has_a_plan_per_level_and_a_3d_view() {
        let d = Document::new_project();
        let names: Vec<&str> = d.views().iter().map(|(_, v)| v.name.as_str()).collect();
        assert_eq!(names, ["Ground", "Level 1", "{3D}", "Site", "North", "South", "East", "West"]);
        let (id, v) = d.views()[1];
        let r = d.resolve_view_range(v, &d.effective_settings(id).unwrap()).unwrap();
        assert_eq!((r.top, r.cut, r.bottom, r.depth), (5300.0, 4200.0, 3000.0, 3000.0));
    }

    #[test]
    fn view_range_levels_resolve() {
        let mut d = Document::new_project();
        let (id, _) = d.views()[0];
        d.patch_view(id, &serde_json::json!({ "settings": { "view_range": {
            "top": { "level": "above", "offset_mm": 0.0 },
            "bottom": { "level": "unlimited", "offset_mm": 0.0 },
            "depth": { "level": "below", "offset_mm": 0.0 }
        }}})).unwrap();
        let v = d.view(id).unwrap();
        let r = d.resolve_view_range(v, &d.effective_settings(id).unwrap()).unwrap();
        // Ground is the lowest level: nothing below it
        assert_eq!((r.top, r.cut, r.bottom, r.depth), (3000.0, 1200.0, f64::NEG_INFINITY, f64::NEG_INFINITY));
    }

    #[test]
    fn view_edits_are_validated_and_undoable() {
        let mut d = Document::new_project();
        let (a, _) = d.views()[0];
        d.patch_view(a, &serde_json::json!({ "settings": { "scale": 50, "detail_level": "fine" } })).unwrap();
        assert_eq!(d.view(a).unwrap().settings.scale, 50);
        assert!(d.patch_view(a, &serde_json::json!({ "name": "Level 1" })).is_err()); // taken
        assert!(d.patch_view(a, &serde_json::json!({ "settings": { "scale": 0 } })).is_err());
        assert!(d.patch_view(a, &serde_json::json!({ "level": 9999 })).is_err());
        let depth = d.undo_name().map(str::to_string);
        d.patch_view(a, &serde_json::json!({ "settings": { "scale": 50 } })).unwrap(); // no change, no undo step
        assert_eq!(d.undo_name().map(str::to_string), depth);
        d.undo();
        assert_eq!(d.view(a).unwrap().settings.scale, 100);
    }

    #[test]
    fn templates_control_only_their_included_properties() {
        let mut d = Document::new_project();
        let (a, b) = (d.views()[0].0, d.views()[1].0);
        d.patch_view(a, &serde_json::json!({ "settings": { "scale": 50, "detail_level": "fine" } })).unwrap();
        let t = d.create_view_template("Working Plan", a).unwrap();
        // only scale is included
        d.patch_view_template(t, &serde_json::json!({ "included": ["scale"] })).unwrap();
        d.patch_view(b, &serde_json::json!({ "template": t, "settings": { "detail_level": "coarse" } })).unwrap();
        let eff = d.effective_settings(b).unwrap();
        assert_eq!(eff.scale, 50); // from the template
        assert_eq!(eff.detail_level, DetailLevel::Coarse); // the view's own
        // changing the template flows through to the linked view
        d.patch_view_template(t, &serde_json::json!({ "settings": { "scale": 200 } })).unwrap();
        assert_eq!(d.effective_settings(b).unwrap().scale, 200);
        // deleting the template unlinks the view in the same undo step
        d.delete(&[t]).unwrap();
        assert_eq!(d.view(b).unwrap().template, None);
        d.undo();
        assert_eq!(d.view(b).unwrap().template, Some(t));
        // a template for another kind of view is refused
        let three_d = d.views()[2].0;
        assert!(d.patch_view(three_d, &serde_json::json!({ "template": t })).is_err());
    }

    #[test]
    fn category_overrides_round_trip_through_a_patch() {
        let mut d = Document::new_project();
        let (a, _) = d.views()[0];
        d.patch_view(a, &serde_json::json!({ "settings": { "overrides": { "model": { "Walls": {
            "halftone": true,
            "cut_lines": { "color": [200, 0, 0], "weight": 5 },
            "cut_foreground": { "color": [250, 220, 220], "pattern": "Solid fill" }
        }}}}})).unwrap();
        let v = d.view(a).unwrap();
        let w = &v.settings.overrides.model["Walls"];
        assert!(w.halftone && w.visible);
        assert_eq!(w.cut_lines.weight, Some(5));
        assert_eq!(w.cut_foreground.color, Some([250, 220, 220]));
        // hiding a single element in the view
        d.patch_view(a, &serde_json::json!({ "hidden_elements": [5, 6] })).unwrap();
        assert!(d.view(a).unwrap().hidden_elements.contains(&6));
    }

    #[test]
    fn wall_properties_patch_validates() {
        let (mut d, lvl, wt) = setup();
        let id = d.add_wall(wt, lvl, p(0., 0.), p(4000., 0.), 2700.).unwrap();
        d.patch_wall(id, &serde_json::json!({ "mark": "W01", "comments": "party wall", "room_bounding": false, "structural": true, "structural_usage": "bearing" })).unwrap();
        let Some(Element::Wall(w)) = d.get(id) else { panic!() };
        assert_eq!((w.mark.as_str(), w.room_bounding, w.structural_usage), ("W01", false, StructuralUsage::Bearing));
        assert_eq!(w.ifc.guid.len(), 22);
        assert!(d.patch_wall(id, &serde_json::json!({ "wall_type": 9999 })).is_err());
        assert!(d.patch_wall(id, &serde_json::json!({ "height_mm": -5 })).is_err());
        assert!(d.patch_wall(id, &serde_json::json!({ "location_line": "nonsense" })).is_err());
    }

    #[test]
    fn ifc_guids_are_22_characters_and_unique() {
        let a = new_ifc_guid();
        let b = new_ifc_guid();
        assert_eq!(a.len(), 22);
        assert_ne!(a, b);
        assert!(a.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$'));
        assert!("0123".contains(a.chars().next().unwrap())); // first character carries only 2 bits
    }

    #[test]
    fn view_range_planes_must_stay_in_order() {
        let mut d = Document::new_project();
        let (a, _) = d.views()[0];
        // cut plane above the top plane
        assert!(d.patch_view(a, &serde_json::json!({ "settings": { "view_range": { "cut_offset_mm": 2500.0 } } })).is_err());
        // bottom above the cut plane
        assert!(d.patch_view(a, &serde_json::json!({ "settings": { "view_range": { "bottom": { "offset_mm": 1500.0 } } } })).is_err());
        assert!(d.patch_view(a, &serde_json::json!({ "settings": { "view_range": { "cut_offset_mm": 1500.0 } } })).is_ok());
    }
}

/// A plane: height `base` at `origin`, rising `rise` mm per mm along `dir`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FloorSurface {
    pub base: f64,
    pub origin: Point,
    pub dir: Point,
    pub rise: f64,
}

impl FloorSurface {
    pub fn z(&self, p: Point) -> f64 {
        self.base + self.rise * ((p.x - self.origin.x) * self.dir.x + (p.y - self.origin.y) * self.dir.y)
    }

    /// Slope as a percentage (rise over run).
    pub fn percent(&self) -> f64 {
        self.rise * 100.0
    }
}

/// A view-specific element moved to another view (Duplicate with Detailing, Convert to Independent).
pub(crate) fn with_view(mut e: Element, view: Id) -> Element {
    match &mut e {
        Element::DetailLine(l) => l.view = view,
        Element::DetailRegion(r) => r.view = view,
        Element::TextNote(t) => t.view = view,
        Element::LegendComponent(c) => c.view = view,
        Element::AnnotationSymbol(s) => s.view = view,
        Element::ViewReference(r) => r.view = view,
        Element::ImageItem(i) => i.view = view,
        _ => {}
    }
    e
}
