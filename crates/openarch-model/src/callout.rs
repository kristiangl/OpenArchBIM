//! Callouts: a box drawn in a plan, section or elevation that makes a view of what lies inside it, usually at a
//! larger scale (an enlarged wet area plan, a wall detail cut from a section).
//!
//! The callout is its own element in the view it was drawn in (its parent). Its boundary is kept in that view's
//! drawing coordinates: plan x and y for a plan, and across (u) and up (z) for an elevation or section, measured the
//! way the parent's frame measures them. The view it makes is a copy of the parent's kind of view: a plan callout is
//! a plan of the same level, cropped to the box; a section or elevation callout looks along the same cut or marker
//! and is cropped to the box by its frame (`callout_box`). So everything a plan, section or elevation can show, the
//! callout shows too, and it is listed with them in the Project Browser.
//!
//! A reference callout points at an existing view (a detail drawn once and called up from several places) and makes
//! none of its own. Deleting a callout deletes the view it makes; deleting the parent view deletes its callouts.

use serde::{Deserialize, Serialize};

use crate::doc::{apply_patch, Document};
use crate::element::{Element, Id};
use crate::geom::Point;
use crate::view::{DetailLevel, View, ViewKind};

/// The smallest callout box, in the parent's drawing units (mm).
pub const MIN_SIZE_MM: f64 = 50.0;

/// Scales offered for callout views, largest drawing first.
const SCALES: [u32; 9] = [1, 2, 5, 10, 20, 25, 50, 100, 200];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Callout {
    /// The view the callout is drawn in.
    pub parent: Id,
    /// The view it makes. A reference callout has none.
    #[serde(default)]
    pub view: Option<Id>,
    /// A reference callout points at this existing view instead of making its own.
    #[serde(default)]
    pub reference: Option<Id>,
    /// The boundary's corners in the parent's drawing coordinates (plan x, y or elevation u, z), mm.
    pub min: Point,
    pub max: Point,
    /// A sketched boundary (Edit Sketch), in the same coordinates. Empty for a rectangle.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sketch: Vec<Point>,
    /// Where the head sits, in the parent's coordinates. `None` puts it just outside the top right corner.
    #[serde(default)]
    pub head: Option<Point>,
    /// A bend in the leader from the boundary to the head.
    #[serde(default)]
    pub elbow: Option<Point>,
    /// The callout tag type it is drawn with (head family, corner radius). `None` for the default.
    #[serde(default)]
    pub marker_type: Option<Id>,
    /// Rounding of the boundary's corners on paper, mm.
    #[serde(default = "default_radius")]
    pub corner_radius_mm: f64,
    #[serde(default)]
    pub pinned: bool,
}

fn default_radius() -> f64 {
    3.0
}

impl Callout {
    pub fn new(parent: Id, a: Point, b: Point) -> Callout {
        Callout {
            parent,
            view: None,
            reference: None,
            min: Point::new(a.x.min(b.x), a.y.min(b.y)),
            max: Point::new(a.x.max(b.x), a.y.max(b.y)),
            sketch: vec![],
            head: None,
            elbow: None,
            marker_type: None,
            corner_radius_mm: default_radius(),
            pinned: false,
        }
    }
}

/// The scale a new callout of a view at `parent` takes: about five times larger, on the usual scales.
pub fn callout_scale(parent: u32) -> u32 {
    let want = parent as f64 / 5.0;
    SCALES.iter().copied().min_by(|a, b| (*a as f64 - want).abs().total_cmp(&(*b as f64 - want).abs())).unwrap_or(20)
}

impl Document {
    pub fn callouts(&self) -> Vec<(Id, &Callout)> {
        self.iter().filter_map(|(id, e)| if let Element::Callout(c) = e { Some((id, c)) } else { None }).collect()
    }

    pub fn callout(&self, id: Id) -> Option<&Callout> {
        match self.get(id) {
            Some(Element::Callout(c)) => Some(c),
            _ => None,
        }
    }

    /// The callouts drawn in a view.
    pub fn callouts_in(&self, view: Id) -> Vec<(Id, &Callout)> {
        self.callouts().into_iter().filter(|(_, c)| c.parent == view).collect()
    }

    /// The callout a view was made by.
    pub fn callout_of_view(&self, view: Id) -> Option<(Id, &Callout)> {
        let cid = self.view(view)?.callout?;
        self.callout(cid).map(|c| (cid, c))
    }

    /// The box a section or elevation callout view is cropped to, in its frame's u (across) and z (up). Plans crop
    /// with their own crop region, which follows the callout.
    pub(crate) fn callout_box(&self, view: Id) -> Option<(Point, Point)> {
        let v = self.view(view)?;
        if v.view_kind.is_plan() {
            return None;
        }
        let (_, c) = self.callout_of_view(view)?;
        Some((c.min, c.max))
    }

    fn next_callout_name(&self, parent: &View) -> String {
        let base = format!("Callout of {}", parent.name);
        if !self.view_name_taken(&base, parent.view_kind, None) {
            return base;
        }
        let mut k = 2;
        loop {
            let name = format!("{base} {k}");
            if !self.view_name_taken(&name, parent.view_kind, None) {
                return name;
            }
            k += 1;
        }
    }

    fn check_callout_parent(&self, parent: Id) -> Result<&View, String> {
        let v = self.view(parent).ok_or("not a view")?;
        let ok = v.view_kind.is_plan() || matches!(v.view_kind, ViewKind::Section | ViewKind::Elevation) && (v.section.is_some() || v.elevation.is_some());
        if ok {
            Ok(v)
        } else {
            Err("a callout is drawn in a plan, section or elevation view".into())
        }
    }

    fn check_callout_box(a: Point, b: Point) -> Result<(), String> {
        if ![a.x, a.y, b.x, b.y].iter().all(|v| v.is_finite()) {
            return Err("the callout's corners must be numbers".into());
        }
        if (a.x - b.x).abs() < MIN_SIZE_MM || (a.y - b.y).abs() < MIN_SIZE_MM {
            return Err(format!("a callout is at least {MIN_SIZE_MM:.0} mm each way"));
        }
        Ok(())
    }

    /// Draw a callout in a view: a box from corner `a` to corner `b` that makes a view of what lies inside it. The
    /// callout and its view are one undo step.
    pub fn add_callout(&mut self, parent: Id, a: Point, b: Point) -> Result<Id, String> {
        let p = self.check_callout_parent(parent)?.clone();
        Self::check_callout_box(a, b)?;
        let name = self.next_callout_name(&p);
        let c = Callout::new(parent, a, b);
        self.transact("Create callout", |tx| {
            let id = tx.add(Element::Callout(c.clone()));
            let mut v = View { name, title_on_sheet: String::new(), callout: Some(id), orbit: None, ..p.clone() };
            v.settings.scale = callout_scale(p.settings.scale.max(1));
            v.settings.detail_level = DetailLevel::Fine;
            v.crop.enabled = true;
            v.crop.region_visible = true;
            v.crop.annotation_crop = false;
            v.crop.region = v.view_kind.is_plan().then_some((c.min, c.max));
            let view = tx.add(Element::View(v));
            tx.update(id, Element::Callout(Callout { view: Some(view), ..c }))?;
            Ok(id)
        })
    }

    /// Draw a callout that points at an existing view (Reference Other View). It makes no view of its own.
    pub fn add_reference_callout(&mut self, parent: Id, a: Point, b: Point, target: Id) -> Result<Id, String> {
        self.check_callout_parent(parent)?;
        Self::check_callout_box(a, b)?;
        self.check_callout_target(target, None)?;
        let c = Callout { reference: Some(target), ..Callout::new(parent, a, b) };
        self.transact("Create reference callout", |tx| Ok(tx.add(Element::Callout(c))))
    }

    /// The views a reference callout can point at: drafting views, callout views and section views.
    pub fn callout_targets(&self, parent: Id) -> Vec<(Id, &View)> {
        self.views().into_iter().filter(|(id, _)| self.check_callout_target(*id, Some(parent)).is_ok()).collect()
    }

    fn check_callout_target(&self, target: Id, parent: Option<Id>) -> Result<(), String> {
        let v = self.view(target).ok_or("the referenced view does not exist")?;
        if Some(target) == parent {
            return Err("a callout cannot point at the view it is drawn in".into());
        }
        let ok = v.callout.is_some() || matches!(v.view_kind, ViewKind::Drafting | ViewKind::Callout) || v.view_kind == ViewKind::Section && v.section.is_some();
        if ok {
            Ok(())
        } else {
            Err("a reference callout points at a drafting, callout or section view".into())
        }
    }

    /// Change a callout with a JSON patch: min and max (the box), sketch, head, elbow, corner radius, the view a
    /// reference callout points at, pin. A plan callout's view crop follows its box. One undo step.
    pub fn patch_callout(&mut self, id: Id, patch: &serde_json::Value) -> Result<(), String> {
        let Some(old) = self.callout(id).cloned() else { return Err("not a callout".into()) };
        let mut new: Callout = apply_patch(&old, patch)?;
        if new == old {
            return Ok(());
        }
        if new.parent != old.parent || new.view != old.view {
            return Err("a callout stays in the view it was drawn in".into());
        }
        let (a, b) = (new.min, new.max);
        new.min = Point::new(a.x.min(b.x), a.y.min(b.y));
        new.max = Point::new(a.x.max(b.x), a.y.max(b.y));
        Self::check_callout_box(new.min, new.max)?;
        if !new.corner_radius_mm.is_finite() || new.corner_radius_mm < 0.0 {
            return Err("the corner radius cannot be negative".into());
        }
        match (old.reference, new.reference) {
            (None, Some(_)) => return Err("a callout that makes its own view cannot become a reference callout".into()),
            (Some(_), None) => return Err("a reference callout points at a view".into()),
            (_, Some(r)) => self.check_callout_target(r, Some(new.parent))?,
            _ => {}
        }
        if old.pinned && new.pinned && (old.min, old.max, &old.sketch) != (new.min, new.max, &new.sketch) {
            return Err("the callout is pinned; unpin it first".into());
        }
        let crop = match new.view.and_then(|v| self.view(v).map(|x| (v, x.clone()))) {
            Some((vid, mut v)) if v.view_kind.is_plan() && (new.min, new.max) != (old.min, old.max) => {
                v.crop.region = Some((new.min, new.max));
                Some((vid, v))
            }
            _ => None,
        };
        self.transact("Change callout", |tx| {
            if let Some((vid, v)) = crop {
                tx.update(vid, Element::View(v))?;
            }
            tx.update(id, Element::Callout(new))
        })
    }

    /// Delete a callout and the view it makes, with that view's own detailing and callouts.
    pub fn delete_callout(&mut self, id: Id) -> Result<(), String> {
        let Some(c) = self.callout(id) else { return Err("not a callout".into()) };
        if c.pinned {
            return Err("the callout is pinned; unpin it first".into());
        }
        let gone = self.callout_cascade(&[id]);
        self.transact("Delete callout", |tx| {
            for i in gone {
                tx.remove(i)?;
            }
            Ok(())
        })
    }

    /// Everything that goes with these callouts: each one, the view it makes and that view's detailing, the callouts
    /// drawn in that view in turn, and reference callouts pointing at a view that goes.
    fn callout_cascade(&self, callouts: &[Id]) -> Vec<Id> {
        let mut out: Vec<Id> = vec![];
        let mut todo: Vec<Id> = callouts.to_vec();
        while let Some(cid) = todo.pop() {
            if out.contains(&cid) {
                continue;
            }
            let Some(c) = self.callout(cid) else { continue };
            out.push(cid);
            if let Some(v) = c.view {
                out.extend(self.view_details(v));
                out.push(v);
                todo.extend(self.callouts().into_iter().filter(|(_, x)| x.parent == v || x.reference == Some(v)).map(|(i, _)| i));
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// After a delete: callouts whose parent view has gone go too (with their views), and a callout whose view was
    /// deleted on its own goes with it. Reference callouts pointing at a view that has gone are removed.
    pub(crate) fn prune_callouts(&mut self) -> Result<(), String> {
        let orphans: Vec<Id> = self
            .callouts()
            .into_iter()
            .filter(|(_, c)| self.view(c.parent).is_none() || c.view.is_some_and(|v| self.view(v).is_none()) || c.reference.is_some_and(|v| self.view(v).is_none()))
            .map(|(i, _)| i)
            .collect();
        if orphans.is_empty() {
            return Ok(());
        }
        let gone: Vec<Id> = self.callout_cascade(&orphans).into_iter().filter(|i| self.get(*i).is_some()).collect();
        self.transact("Delete callouts", |tx| {
            for i in gone {
                tx.remove(i)?;
            }
            Ok(())
        })
    }

    /// The numbers a callout's head shows: the detail number of the viewport its view (or the view it points at) is
    /// placed in, that sheet's number, and the view's name. A view not yet on a sheet reads "-" for both numbers.
    pub fn callout_labels(&self, c: &Callout) -> (String, String, String) {
        let shown = c.reference.or(c.view);
        let name = shown.and_then(|v| self.view(v)).map(|v| v.name.clone()).unwrap_or_default();
        let placed = shown.and_then(|v| self.sheet_of_view(v));
        let number = placed
            .and_then(|(_, vp)| match self.get(vp) {
                Some(Element::Viewport(p)) if !p.detail_number.trim().is_empty() => Some(p.detail_number.trim().to_string()),
                _ => None,
            })
            .unwrap_or_else(|| "-".into());
        let sheet = placed.and_then(|(sh, _)| self.sheet(sh)).map(|s| s.number.clone()).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| "-".into());
        (number, sheet, name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::ViewKind;

    fn house() -> (Document, Id, Id) {
        let mut d = Document::new_project();
        let level = d.levels()[0].0;
        let plan = d.views().into_iter().find(|(_, v)| v.view_kind == ViewKind::FloorPlan && v.level == Some(level)).unwrap().0;
        let wt = d.wall_types()[0].0;
        d.add_wall(wt, level, Point::new(0.0, 0.0), Point::new(6000.0, 0.0), 2700.0).unwrap();
        (d, level, plan)
    }

    #[test]
    fn a_plan_callout_makes_a_cropped_plan_at_a_larger_scale() {
        let (mut d, level, plan) = house();
        d.patch_view(plan, &serde_json::json!({ "settings": { "scale": 100 } })).unwrap();
        let c = d.add_callout(plan, Point::new(4000.0, 2000.0), Point::new(1000.0, -500.0)).unwrap();
        let co = d.callout(c).unwrap().clone();
        assert_eq!((co.min, co.max), (Point::new(1000.0, -500.0), Point::new(4000.0, 2000.0)));
        let v = d.view(co.view.unwrap()).unwrap();
        assert_eq!((v.view_kind, v.level, v.settings.scale, v.callout), (ViewKind::FloorPlan, Some(level), 20, Some(c)));
        assert_eq!(v.name, format!("Callout of {}", d.view(plan).unwrap().name));
        assert!(v.crop.enabled && v.crop.region_visible);
        assert_eq!(v.crop.region, Some((co.min, co.max)));
        assert_eq!(d.callouts_in(plan).len(), 1);
        // a second callout of the same plan takes the next name
        let c2 = d.add_callout(plan, Point::new(0.0, 0.0), Point::new(500.0, 500.0)).unwrap();
        assert!(d.view(d.callout(c2).unwrap().view.unwrap()).unwrap().name.ends_with(" 2"));
        // one undo takes the callout and its view away
        assert!(d.undo().is_some());
        assert!(d.callout(c2).is_none());
    }

    #[test]
    fn moving_the_box_moves_a_plan_callouts_crop() {
        let (mut d, _, plan) = house();
        let c = d.add_callout(plan, Point::new(0.0, 0.0), Point::new(2000.0, 2000.0)).unwrap();
        d.patch_callout(c, &serde_json::json!({ "max": { "x": 3000.0, "y": 2500.0 } })).unwrap();
        let v = d.callout(c).unwrap().view.unwrap();
        assert_eq!(d.view(v).unwrap().crop.region, Some((Point::new(0.0, 0.0), Point::new(3000.0, 2500.0))));
        assert!(d.patch_callout(c, &serde_json::json!({ "max": { "x": 10.0, "y": 10.0 } })).is_err(), "too small");
        // and the other way: the view's crop dragged moves the callout's box
        d.patch_view(v, &serde_json::json!({ "crop": { "region": [{ "x": -500.0, "y": 0.0 }, { "x": 3000.0, "y": 2500.0 }] } })).unwrap();
        assert_eq!(d.callout(c).unwrap().min, Point::new(-500.0, 0.0));
        d.patch_callout(c, &serde_json::json!({ "pinned": true })).unwrap();
        assert!(d.patch_callout(c, &serde_json::json!({ "min": { "x": -100.0, "y": 0.0 } })).is_err(), "pinned");
    }

    #[test]
    fn a_section_callout_is_cropped_inside_the_section() {
        let (mut d, level, _) = house();
        let s = d.add_section(level, Point::new(3000.0, -2000.0), Point::new(3000.0, 2000.0), false).unwrap();
        let sv = d.section(s).unwrap().view.unwrap();
        let whole = d.elevation_frame(sv).unwrap();
        let c = d.add_callout(sv, Point::new(500.0, -300.0), Point::new(1400.0, 900.0)).unwrap();
        let cv = d.callout(c).unwrap().view.unwrap();
        let v = d.view(cv).unwrap();
        assert_eq!((v.view_kind, v.section), (ViewKind::Section, Some(s)));
        let f = d.elevation_frame(cv).unwrap();
        assert_eq!((f.left_mm, f.right_mm, f.z_min, f.z_max), (-500.0, 1400.0, -300.0, 900.0));
        assert_eq!((f.origin, f.look, f.depth_mm), (whole.origin, whole.look, whole.depth_mm));
        assert!(d.elevation_data(cv).is_ok());
        // the sheet places it by its frame
        let sheet = d.add_sheet("A101", "Details", None).unwrap();
        let vp = d.place_view(sheet, cv, [400.0, 300.0]).unwrap();
        let pv = d.placed_view(vp).unwrap();
        assert_eq!(pv.view_size, [900.0, 1200.0]);
        let (number, sheet_number, _) = d.callout_labels(d.callout(c).unwrap());
        assert_eq!((number.as_str(), sheet_number.as_str()), ("1", "A101"));
    }

    #[test]
    fn an_elevation_callout_is_cropped_inside_the_elevation() {
        let (mut d, _, _) = house();
        let ev = d.views().into_iter().find(|(_, v)| v.view_kind == ViewKind::Elevation).unwrap().0;
        let c = d.add_callout(ev, Point::new(-1000.0, 0.0), Point::new(1500.0, 2700.0)).unwrap();
        let cv = d.callout(c).unwrap().view.unwrap();
        let f = d.elevation_frame(cv).unwrap();
        assert_eq!((f.left_mm, f.right_mm, f.z_min, f.z_max), (1000.0, 1500.0, 0.0, 2700.0));
        assert!(d.elevation_data(cv).is_ok());
    }

    #[test]
    fn deleting_a_callout_view_or_its_parent_takes_the_callout_and_leaves_the_parent() {
        let (mut d, level, plan) = house();
        let s = d.add_section(level, Point::new(3000.0, -2000.0), Point::new(3000.0, 2000.0), false).unwrap();
        let sv = d.section(s).unwrap().view.unwrap();
        let c = d.add_callout(sv, Point::new(-500.0, -300.0), Point::new(400.0, 900.0)).unwrap();
        let cv = d.callout(c).unwrap().view.unwrap();
        // a callout of the callout, and a reference callout in the plan pointing at it
        let inner = d.add_callout(cv, Point::new(-200.0, 0.0), Point::new(200.0, 400.0)).unwrap();
        let r = d.add_reference_callout(plan, Point::new(0.0, 0.0), Point::new(500.0, 500.0), cv).unwrap();
        // deleting the callout's view deletes the callout, not the section it looks along
        d.delete_items(&[cv]).unwrap();
        assert!(d.callout(c).is_none() && d.view(cv).is_none());
        assert!(d.callout(inner).is_none() && d.callout(r).is_none());
        assert!(d.section(s).is_some() && d.view(sv).is_some());
        assert!(d.undo().is_some());
        assert!(d.callout(c).is_some() && d.callout(inner).is_some());
        // deleting the section takes its callouts
        d.delete_items(&[s]).unwrap();
        assert!(d.callouts().is_empty());
        assert!(d.undo().is_some());
        // an elevation callout's view going leaves the elevation where it was
        let ev = d.views().into_iter().find(|(_, v)| v.view_kind == ViewKind::Elevation && v.callout.is_none()).unwrap().0;
        let ec = d.add_callout(ev, Point::new(-1000.0, 0.0), Point::new(1500.0, 2700.0)).unwrap();
        d.delete_items(&[ec]).unwrap();
        assert!(d.view(ev).is_some());
    }

    #[test]
    fn reference_callouts_point_at_detail_views() {
        let (mut d, _, plan) = house();
        let drafting = d.add_drafting_view(Some("Eave detail"), 10).unwrap();
        assert!(d.add_reference_callout(plan, Point::new(0.0, 0.0), Point::new(500.0, 500.0), plan).is_err());
        let r = d.add_reference_callout(plan, Point::new(0.0, 0.0), Point::new(500.0, 500.0), drafting).unwrap();
        assert!(d.callout(r).unwrap().view.is_none());
        assert!(d.callout_targets(plan).iter().any(|(id, _)| *id == drafting));
        assert!(d.patch_callout(r, &serde_json::json!({ "reference": null })).is_err());
    }

    #[test]
    fn callout_scales_are_about_five_times_larger() {
        assert_eq!([100, 50, 200, 20, 10].map(callout_scale), [20, 10, 50, 5, 2]);
    }
}
