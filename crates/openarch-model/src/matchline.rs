//! Matchlines and view references (View > Matchline, View > View Reference). A matchline marks where a large plan
//! splits across sheets: a run of lines in plan with a bottom and a top, shown in every plan whose level its height
//! takes in (so in the primary plan and each of its dependents alike). A view reference is an annotation beside it
//! that names the view carrying on past the line: the target's detail number and sheet number, once the target is
//! on a sheet, or its name.
//!
//! The matchline keeps its lines as points in plan (the sketch Revit edits), and its height as levels and offsets,
//! as the Properties palette edits them. The view reference keeps its host view, its target and its place in plan.

use serde::{Deserialize, Serialize};

use crate::element::Element;
use crate::geom::Point;
use crate::{Document, Id};

fn default_top() -> f64 {
    3000.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Matchline {
    /// The lines, as a run of points in plan (model mm); two points or more.
    pub points: Vec<Point>,
    /// The bottom and top: a level and an offset from it (none for the lowest or highest level).
    #[serde(default)]
    pub bottom_level: Option<Id>,
    #[serde(default)]
    pub bottom_offset_mm: f64,
    #[serde(default)]
    pub top_level: Option<Id>,
    #[serde(default = "default_top")]
    pub top_offset_mm: f64,
    #[serde(default)]
    pub pinned: bool,
}

/// What a view reference reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewRefLabel {
    /// Detail number over sheet number ("1/A102"), as a callout head does.
    #[default]
    Numbers,
    /// The target view's name.
    Name,
    /// Both: the numbers, then the name.
    NumbersAndName,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewReference {
    /// The view it is drawn in.
    pub view: Id,
    /// The view it names; none once that view is deleted (it then reads "-").
    #[serde(default)]
    pub target: Option<Id>,
    /// Where it sits, in plan (model mm).
    pub at: Point,
    #[serde(default)]
    pub rotation_deg: f64,
    #[serde(default)]
    pub label: ViewRefLabel,
    #[serde(default)]
    pub pinned: bool,
}

impl Document {
    pub fn matchlines(&self) -> Vec<(Id, &Matchline)> {
        self.iter().filter_map(|(i, e)| if let Element::Matchline(m) = e { Some((i, m)) } else { None }).collect()
    }

    pub fn matchline(&self, id: Id) -> Option<&Matchline> {
        match self.get(id)? { Element::Matchline(m) => Some(m), _ => None }
    }

    pub fn view_reference(&self, id: Id) -> Option<&ViewReference> {
        match self.get(id)? { Element::ViewReference(r) => Some(r), _ => None }
    }

    /// The view references drawn in a view.
    pub fn view_references_in(&self, view: Id) -> Vec<(Id, &ViewReference)> {
        self.iter().filter_map(|(i, e)| match e { Element::ViewReference(r) if r.view == view => Some((i, r)), _ => None }).collect()
    }

    /// The heights a matchline runs between.
    pub fn matchline_extent(&self, m: &Matchline) -> (f64, f64) {
        let levels = self.levels();
        let lowest = levels.iter().map(|(_, l)| l.elevation_mm).fold(f64::INFINITY, f64::min);
        let highest = levels.iter().map(|(_, l)| l.elevation_mm).fold(f64::NEG_INFINITY, f64::max);
        let z0 = m.bottom_level.and_then(|l| self.level(l)).map_or(lowest, |l| l.elevation_mm) + m.bottom_offset_mm;
        let z1 = m.top_level.and_then(|l| self.level(l)).map_or(highest, |l| l.elevation_mm) + m.top_offset_mm;
        (z0, z1)
    }

    /// Draw a matchline through the points picked in plan, over every level.
    pub fn add_matchline(&mut self, points: Vec<Point>) -> Result<Id, String> {
        let m = Matchline { points, bottom_level: None, bottom_offset_mm: -1000.0, top_level: None, top_offset_mm: default_top(), pinned: false };
        check_matchline(&m)?;
        self.transact("Create matchline", |tx| Ok(tx.add(Element::Matchline(m))))
    }

    pub fn patch_matchline(&mut self, id: Id, patch: &serde_json::Value) -> Result<(), String> {
        let old = self.matchline(id).cloned().ok_or("not a matchline")?;
        let m: Matchline = crate::doc::apply_patch(&old, patch)?;
        if m == old {
            return Ok(());
        }
        check_matchline(&m)?;
        if old.pinned && m.pinned && m.points != old.points {
            return Err("The matchline is pinned; unpin it first.".into());
        }
        self.transact("Matchline", |tx| tx.update(id, Element::Matchline(m)))
    }

    /// The matchlines a plan view shows: those whose height range takes in the view's level.
    pub fn matchlines_in_view(&self, view: Id) -> Vec<Id> {
        let Some(z) = self.view(view).and_then(|v| v.level).and_then(|l| self.level(l)).map(|l| l.elevation_mm) else { return vec![] };
        self.matchlines().into_iter().filter(|(_, m)| { let (a, t) = self.matchline_extent(m); a <= z + 1e-6 && z <= t + 1e-6 }).map(|(id, _)| id).collect()
    }

    /// Place a view reference in a view, naming `target`.
    pub fn add_view_reference(&mut self, view: Id, target: Id, at: Point) -> Result<Id, String> {
        if self.view(view).is_none() {
            return Err("A view reference goes in a view.".into());
        }
        if self.view(target).is_none() {
            return Err("A view reference names a view.".into());
        }
        let r = ViewReference { view, target: Some(target), at, rotation_deg: 0.0, label: ViewRefLabel::Numbers, pinned: false };
        self.transact("Create view reference", |tx| Ok(tx.add(Element::ViewReference(r))))
    }

    pub fn patch_view_reference(&mut self, id: Id, patch: &serde_json::Value) -> Result<(), String> {
        let old = self.view_reference(id).cloned().ok_or("not a view reference")?;
        let r: ViewReference = crate::doc::apply_patch(&old, patch)?;
        if r == old {
            return Ok(());
        }
        if r.view != old.view {
            return Err("A view reference stays in its view.".into());
        }
        if let Some(t) = r.target {
            if self.view(t).is_none() {
                return Err("A view reference names a view.".into());
            }
        }
        if old.pinned && r.pinned && (r.at != old.at || r.rotation_deg != old.rotation_deg) {
            return Err("The view reference is pinned; unpin it first.".into());
        }
        self.transact("View reference", |tx| tx.update(id, Element::ViewReference(r)))
    }

    /// The lines a view reference reads: (detail number, sheet number, view name). A target not on a sheet reads
    /// "-" for both numbers; a deleted target reads "-" and no name.
    pub fn view_reference_labels(&self, r: &ViewReference) -> (String, String, String) {
        let Some(t) = r.target.filter(|t| self.view(*t).is_some()) else { return ("-".into(), "-".into(), String::new()) };
        let name = self.view(t).map(|v| v.name.clone()).unwrap_or_default();
        let placed = self.sheet_of_view(t);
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

fn check_matchline(m: &Matchline) -> Result<(), String> {
    if m.points.len() < 2 || m.points.iter().any(|p| !p.x.is_finite() || !p.y.is_finite()) {
        return Err("A matchline needs at least two points.".into());
    }
    if m.points.windows(2).any(|w| (w[0].x - w[1].x).hypot(w[0].y - w[1].y) < 1.0) {
        return Err("A matchline's lines need some length.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::ViewKind;

    #[test]
    fn a_matchline_shows_in_the_plans_its_height_takes_in_and_a_reference_names_its_view() {
        let mut d = Document::new_project();
        let plans: Vec<Id> = d.views().into_iter().filter(|(_, v)| v.view_kind == ViewKind::FloorPlan).map(|(id, _)| id).collect();
        let plan = plans[0];
        let m = d.add_matchline(vec![Point::new(5000.0, -1000.0), Point::new(5000.0, 9000.0)]).unwrap();
        assert!(d.add_matchline(vec![Point::new(0.0, 0.0)]).is_err());
        assert!(d.matchlines_in_view(plan).contains(&m));
        // a matchline kept to below the lowest level leaves the plans
        d.patch_matchline(m, &serde_json::json!({ "top_offset_mm": -500.0, "top_level": d.levels()[0].0 })).unwrap();
        let lowest = d.levels().iter().map(|(_, l)| l.elevation_mm).fold(f64::INFINITY, f64::min);
        if d.view(plan).and_then(|v| v.level).and_then(|l| d.level(l)).map(|l| l.elevation_mm) == Some(lowest) {
            assert!(!d.matchlines_in_view(plan).contains(&m));
        }
        // moving it moves its points
        d.transform_elements(&[m], crate::edit::Xform::Move { dx: 1000.0, dy: 0.0 }, Default::default()).unwrap();
        assert!((d.matchline(m).unwrap().points[0].x - 6000.0).abs() < 1e-6);

        // a reference to a view not on a sheet reads dashes and the name; on a sheet, its numbers
        let other = d.duplicate_view_as(plan, crate::dependent::DuplicateMode::Dependent).unwrap();
        let r = d.add_view_reference(plan, other, Point::new(5500.0, 4000.0)).unwrap();
        let (n, s, name) = d.view_reference_labels(d.view_reference(r).unwrap());
        assert_eq!((n.as_str(), s.as_str()), ("-", "-"));
        assert_eq!(name, d.view(other).unwrap().name);
        let sheet = d.add_sheet("A102", "Plan Part B", None).unwrap();
        d.place_view(sheet, other, [200.0, 150.0]).unwrap();
        let (n, s, _) = d.view_reference_labels(d.view_reference(r).unwrap());
        assert_eq!(n, "1");
        assert_eq!(s, "A102");
        // deleting the target leaves the reference reading dashes; deleting its view takes it
        d.delete_items(&[other]).unwrap();
        assert_eq!(d.view_reference_labels(d.view_reference(r).unwrap()).0, "-");
        d.delete_items(&[m]).unwrap();
        assert!(d.matchline(m).is_none());
    }
}
