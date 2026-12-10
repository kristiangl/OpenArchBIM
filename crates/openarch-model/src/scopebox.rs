//! Scope boxes (View > Scope Box): a named box in plan, with a bottom and a top, that plan views take their crop
//! region from. Several dependent views of one plan can each have a scope box, so a large building splits across
//! sheets the same way on every level. Moving a scope box moves the crop of every view that uses it.
//!
//! The box is stored as its plan rectangle in its own frame (a centre, half sizes and a turn) and its height range
//! from levels, as the Properties palette edits them. A plan view crops square to the plan, so a turned box crops
//! to the rectangle round it.

use serde::{Deserialize, Serialize};

use crate::element::Element;
use crate::geom::Point;
use crate::{Document, Id};

fn default_top() -> f64 {
    3000.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScopeBox {
    pub name: String,
    pub centre: Point,
    /// Half the width (along the turned x axis) and half the depth, mm.
    pub half: [f64; 2],
    #[serde(default)]
    pub rotation_deg: f64,
    /// The bottom and top of the box: a level and an offset from it (none for the lowest or highest level).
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

impl ScopeBox {
    /// The four corners in plan, counter-clockwise.
    pub fn corners(&self) -> [Point; 4] {
        let (c, s) = (self.rotation_deg.to_radians().cos(), self.rotation_deg.to_radians().sin());
        let at = |u: f64, v: f64| Point::new(self.centre.x + u * c - v * s, self.centre.y + u * s + v * c);
        let [w, h] = self.half;
        [at(-w, -h), at(w, -h), at(w, h), at(-w, h)]
    }

    /// The box square to the plan that holds it (what a plan view crops to).
    pub fn bounds(&self) -> (Point, Point) {
        let cs = self.corners();
        let (mut lo, mut hi) = (cs[0], cs[0]);
        for p in &cs[1..] {
            lo = Point::new(lo.x.min(p.x), lo.y.min(p.y));
            hi = Point::new(hi.x.max(p.x), hi.y.max(p.y));
        }
        (lo, hi)
    }
}

impl Document {
    pub fn scope_boxes(&self) -> Vec<(Id, &ScopeBox)> {
        self.iter().filter_map(|(i, e)| if let Element::ScopeBox(b) = e { Some((i, b)) } else { None }).collect()
    }

    pub fn scope_box(&self, id: Id) -> Option<&ScopeBox> {
        match self.get(id)? { Element::ScopeBox(b) => Some(b), _ => None }
    }

    /// The heights a scope box runs between.
    pub fn scope_box_extent(&self, b: &ScopeBox) -> (f64, f64) {
        let levels = self.levels();
        let lowest = levels.iter().map(|(_, l)| l.elevation_mm).fold(f64::INFINITY, f64::min);
        let highest = levels.iter().map(|(_, l)| l.elevation_mm).fold(f64::NEG_INFINITY, f64::max);
        let z0 = b.bottom_level.and_then(|l| self.level(l)).map_or(lowest, |l| l.elevation_mm) + b.bottom_offset_mm;
        let z1 = b.top_level.and_then(|l| self.level(l)).map_or(highest, |l| l.elevation_mm) + b.top_offset_mm;
        (z0, z1)
    }

    /// Draw a scope box from two opposite corners in plan ("Scope Box 1" and on), over every level.
    pub fn add_scope_box(&mut self, a: Point, b: Point) -> Result<Id, String> {
        if (a.x - b.x).abs() < 100.0 || (a.y - b.y).abs() < 100.0 {
            return Err("A scope box needs some width and depth.".into());
        }
        let mut n = 1;
        let name = loop {
            let c = format!("Scope Box {n}");
            if !self.scope_boxes().iter().any(|(_, s)| s.name == c) {
                break c;
            }
            n += 1;
        };
        let sb = ScopeBox {
            name,
            centre: Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0),
            half: [(a.x - b.x).abs() / 2.0, (a.y - b.y).abs() / 2.0],
            rotation_deg: 0.0,
            bottom_level: None,
            bottom_offset_mm: -1000.0,
            top_level: None,
            top_offset_mm: default_top(),
            pinned: false,
        };
        self.transact("Create scope box", |tx| Ok(tx.add(Element::ScopeBox(sb))))
    }

    pub fn patch_scope_box(&mut self, id: Id, patch: &serde_json::Value) -> Result<(), String> {
        let old = self.scope_box(id).cloned().ok_or("not a scope box")?;
        let b: ScopeBox = crate::doc::apply_patch(&old, patch)?;
        if b == old {
            return Ok(());
        }
        if b.name.trim().is_empty() {
            return Err("A scope box needs a name.".into());
        }
        if self.scope_boxes().iter().any(|(o, s)| *o != id && s.name == b.name) {
            return Err(format!("A scope box named {} already exists.", b.name));
        }
        if !(b.half[0] >= 50.0 && b.half[1] >= 50.0) {
            return Err("A scope box needs some width and depth.".into());
        }
        if old.pinned && b.pinned && (b.centre != old.centre || b.half != old.half || b.rotation_deg != old.rotation_deg) {
            return Err("The scope box is pinned; unpin it first.".into());
        }
        self.transact("Scope box", |tx| tx.update(id, Element::ScopeBox(b)))
    }

    /// The crop region a view shows: its scope box's, when it has one, else its own.
    pub fn view_crop_region(&self, view: Id) -> Option<(Point, Point)> {
        let v = self.view(view)?;
        match v.scope_box.and_then(|b| self.scope_box(b)) {
            Some(b) => Some(b.bounds()),
            None => v.crop.region,
        }
    }

    /// The scope boxes a plan view shows: those whose height range takes in the view's level.
    pub fn scope_boxes_in_view(&self, view: Id) -> Vec<Id> {
        let Some(z) = self.view(view).and_then(|v| v.level).and_then(|l| self.level(l)).map(|l| l.elevation_mm) else { return vec![] };
        self.scope_boxes().into_iter().filter(|(_, b)| { let (a, t) = self.scope_box_extent(b); a <= z + 1e-6 && z <= t + 1e-6 }).map(|(id, _)| id).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_on_a_scope_box_crops_to_it_and_follows_it() {
        let mut d = Document::new_project();
        let plan = d.views().into_iter().find(|(_, v)| v.view_kind == crate::view::ViewKind::FloorPlan).map(|(id, _)| id).unwrap();
        let sb = d.add_scope_box(Point::new(0.0, 0.0), Point::new(8000.0, 6000.0)).unwrap();
        assert_eq!(d.scope_box(sb).unwrap().name, "Scope Box 1");
        assert!(d.scope_boxes_in_view(plan).contains(&sb));
        d.patch_view(plan, &serde_json::json!({ "scope_box": sb, "crop": { "enabled": true } })).unwrap();
        let (lo, hi) = d.view_crop_region(plan).unwrap();
        assert!((lo.x - 0.0).abs() < 1e-6 && (hi.y - 6000.0).abs() < 1e-6);
        // moving the box moves the crop
        d.transform_elements(&[sb], crate::edit::Xform::Move { dx: 1000.0, dy: 0.0 }, Default::default()).unwrap();
        assert!((d.view_crop_region(plan).unwrap().0.x - 1000.0).abs() < 1e-6);
        // a turned box crops to the rectangle round it
        d.patch_scope_box(sb, &serde_json::json!({ "rotation_deg": 90.0 })).unwrap();
        let (lo, hi) = d.view_crop_region(plan).unwrap();
        assert!(((hi.x - lo.x) - 6000.0).abs() < 1e-6 && ((hi.y - lo.y) - 8000.0).abs() < 1e-6);
        // deleting the box leaves the view on its own crop
        d.delete_items(&[sb]).unwrap();
        assert!(d.view(plan).unwrap().scope_box.is_none());
    }
}
