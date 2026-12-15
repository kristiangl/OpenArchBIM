//! Shaft openings (Architecture > Opening > Shaft): a sketched boundary run from a base level to a top constraint,
//! cutting every floor and ceiling it passes through. The sketch can also hold symbolic lines (the usual cross),
//! drawn in plan views where the shaft is.
//!
//! The cut is kept on the hosts: each floor and ceiling stores the shaft rings that cross it (`openings`), worked out
//! again in the same undo step whenever a shaft, a floor, a ceiling or a level changes (`shaft_plan`). Everything
//! that reads a floor's polygons then sees the hole.

use serde::{Deserialize, Serialize};

use crate::curve::Curve;
use crate::doc::{Change, Document};
use crate::element::{Element, Id, IfcParams};
use crate::geom::Point;

fn default_height() -> f64 {
    3000.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shaft {
    pub base_level: Id,
    #[serde(default)]
    pub base_offset_mm: f64,
    /// Top Constraint: a level, or none for Unconnected (then `height_mm` is the height).
    #[serde(default)]
    pub top_level: Option<Id>,
    #[serde(default)]
    pub top_offset_mm: f64,
    #[serde(default = "default_height")]
    pub height_mm: f64,
    /// Closed loops of curves: the outline of the opening.
    pub loops: Vec<Vec<Curve>>,
    /// Symbolic lines drawn with the boundary, shown in plans.
    #[serde(default)]
    pub symbolic: Vec<Curve>,
    #[serde(default)]
    pub phase_created: Option<Id>,
    #[serde(default)]
    pub phase_demolished: Option<Id>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub comments: String,
    #[serde(default)]
    pub mark: String,
    #[serde(default)]
    pub ifc: IfcParams,
}

impl Shaft {
    pub fn new(base_level: Id, loops: Vec<Vec<Curve>>) -> Shaft {
        Shaft {
            base_level,
            base_offset_mm: 0.0,
            top_level: None,
            top_offset_mm: 0.0,
            height_mm: default_height(),
            loops,
            symbolic: vec![],
            phase_created: None,
            phase_demolished: None,
            pinned: false,
            comments: String::new(),
            mark: String::new(),
            ifc: IfcParams { guid: crate::element::new_ifc_guid(), ..Default::default() },
        }
    }

    pub fn polygons(&self, tol: f64) -> Vec<Vec<Point>> {
        self.loops.iter().map(|l| crate::curve::loop_polygon(l, tol)).collect()
    }
}

/// Polygons of `a` with the polygons of `b` taken out (both by the even-odd rule), as rings by the even-odd rule.
pub fn subtract(a: &[Vec<Point>], b: &[Vec<Point>]) -> Vec<Vec<Point>> {
    crate::shape::difference(a, b)
}

impl Document {
    pub fn shafts(&self) -> Vec<(Id, &Shaft)> {
        self.iter().filter_map(|(i, e)| if let Element::Shaft(s) = e { Some((i, s)) } else { None }).collect()
    }

    pub fn shaft(&self, id: Id) -> Option<&Shaft> {
        match self.get(id)? { Element::Shaft(s) => Some(s), _ => None }
    }

    /// The heights a shaft runs between (from the internal origin).
    pub fn shaft_extent(&self, s: &Shaft) -> Option<(f64, f64)> {
        let z0 = self.level(s.base_level)?.elevation_mm + s.base_offset_mm;
        let z1 = match s.top_level.and_then(|t| self.level(t)) {
            Some(l) => l.elevation_mm + s.top_offset_mm,
            None => z0 + s.height_mm,
        };
        Some((z0, z1))
    }

    fn check_shaft(&self, s: &Shaft) -> Result<(), String> {
        let (z0, z1) = self.shaft_extent(s).ok_or("unknown level")?;
        if z1 - z0 < 1.0 {
            return Err("The shaft's top has to be above its base.".into());
        }
        if s.loops.is_empty() {
            return Err("Sketch the shaft's boundary as a closed loop.".into());
        }
        Ok(())
    }

    /// Finish Edit Mode on a new shaft: `curves` make the boundary's closed loops; `symbolic` are its symbolic lines.
    pub fn add_shaft_sketch(&mut self, level: Id, curves: Vec<Curve>, symbolic: Vec<Curve>, top_level: Option<Id>) -> Result<Id, String> {
        let loops = crate::curve::sketch_loops(&curves).map_err(|e| e.message)?;
        let mut s = Shaft::new(level, loops);
        s.symbolic = symbolic;
        s.top_level = top_level;
        self.check_shaft(&s)?;
        self.transact("Create shaft", |tx| Ok(tx.add(Element::Shaft(s))))
    }

    pub fn set_shaft_sketch(&mut self, id: Id, curves: Vec<Curve>, symbolic: Vec<Curve>) -> Result<(), String> {
        self.refuse_pinned(&[id], "edited")?;
        let mut s = self.shaft(id).cloned().ok_or("not a shaft")?;
        s.loops = crate::curve::sketch_loops(&curves).map_err(|e| e.message)?;
        s.symbolic = symbolic;
        self.check_shaft(&s)?;
        self.transact("Edit shaft boundary", |tx| tx.update(id, Element::Shaft(s)))
    }

    pub fn patch_shaft(&mut self, id: Id, patch: &serde_json::Value) -> Result<(), String> {
        let old = self.shaft(id).cloned().ok_or("not a shaft")?;
        let mut patch = patch.clone();
        if let Some(o) = patch.as_object_mut() {
            o.remove("loops");
            o.remove("symbolic");
        }
        let s: Shaft = crate::doc::apply_patch(&old, &patch)?;
        if s == old {
            return Ok(());
        }
        self.check_shaft(&s)?;
        self.transact("Shaft properties", |tx| tx.update(id, Element::Shaft(s)))
    }

    /// The shaft rings that cut a slab whose top is at `top` and bottom at `bottom`: a shaft based at the slab's top
    /// cuts it (one from a level opens that level's floor), one that stops at its underside does not.
    fn shaft_rings_between(&self, shafts: &[(Shaft, f64, f64)], bottom: f64, top: f64) -> Vec<Vec<Point>> {
        shafts.iter().filter(|(_, z0, z1)| *z0 <= top + 1e-6 && *z1 > bottom + 1e-6).flat_map(|(s, _, _)| s.polygons(20.0)).filter(|r| r.len() >= 3).collect()
    }

    /// The openings each floor and ceiling should carry from the shafts through it, as changes for the ones that are
    /// out of date. Run after every transaction that touches a shaft, floor, ceiling, their types or a level.
    pub(crate) fn shaft_plan(&self, changes: &[Change]) -> Vec<Change> {
        let touches = changes.iter().any(|c| {
            matches!(
                c.after.as_ref().or(c.before.as_ref()),
                Some(Element::Shaft(_) | Element::Floor(_) | Element::Ceiling(_) | Element::FloorType(_) | Element::CeilingType(_) | Element::Level(_))
            )
        });
        if !touches {
            return vec![];
        }
        let shafts: Vec<(Shaft, f64, f64)> = self.shafts().into_iter().filter_map(|(_, s)| self.shaft_extent(s).map(|(a, b)| (s.clone(), a, b))).collect();
        let mut out = vec![];
        for (id, e) in self.iter() {
            match e {
                Element::Floor(f) => {
                    let Some(top) = self.level(f.level).map(|l| l.elevation_mm + f.offset_mm) else { continue };
                    let thick = self.floor_type(f.floor_type).map_or(0.0, |t| t.layers.iter().map(|l| l.thickness_mm).sum::<f64>()).max(1.0);
                    let want = self.shaft_rings_between(&shafts, top - thick, top);
                    if want != f.openings {
                        let mut n = f.clone();
                        n.openings = want;
                        out.push(Change { id, before: Some(e.clone()), after: Some(Element::Floor(n)) });
                    }
                }
                Element::Ceiling(c) => {
                    let Some(under) = self.level(c.level).map(|l| l.elevation_mm + c.offset_mm) else { continue };
                    let thick = self.ceiling_thickness(c).max(1.0);
                    let want = self.shaft_rings_between(&shafts, under, under + thick);
                    if want != c.openings {
                        let mut n = c.clone();
                        n.openings = want;
                        out.push(Change { id, before: Some(e.clone()), after: Some(Element::Ceiling(n)) });
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// The sketch Edit Boundary reopens: the boundary's curves and the symbolic lines.
    pub fn shaft_sketch_curves(&self, id: Id) -> Option<(Vec<Curve>, Vec<Curve>)> {
        let s = self.shaft(id)?;
        Some((s.loops.concat(), s.symbolic.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Curve> {
        let p = [Point::new(x0, y0), Point::new(x1, y0), Point::new(x1, y1), Point::new(x0, y1)];
        (0..4).map(|i| Curve::line(p[i], p[(i + 1) % 4])).collect()
    }

    fn fl(d: &Document, id: Id) -> crate::element::Floor {
        match d.get(id) { Some(Element::Floor(f)) => f.clone(), _ => panic!("not a floor") }
    }

    #[test]
    fn a_shaft_cuts_the_floors_it_passes_through_and_lets_go_when_deleted() {
        let mut d = Document::new_project();
        let levels = d.levels();
        let (ground, l1) = (levels[0].0, levels[1].0);
        let ft = d.floor_types()[0].0;
        let low = d.add_floor_sketch(ft, ground, rect(0.0, 0.0, 10000.0, 8000.0), None, None).unwrap();
        let high = d.add_floor_sketch(ft, l1, rect(0.0, 0.0, 10000.0, 8000.0), None, None).unwrap();
        let full = fl(&d, high).area_mm2();
        // a shaft from Ground up 2000 cuts the ground floor slab only
        let id = d.add_shaft_sketch(ground, rect(2000.0, 2000.0, 4000.0, 5000.0), vec![], None).unwrap();
        d.patch_shaft(id, &serde_json::json!({ "base_offset_mm": -500.0, "height_mm": 2000.0 })).unwrap();
        assert!((fl(&d, low).area_mm2() - (full - 6e6)).abs() < 1.0);
        assert!((fl(&d, high).area_mm2() - full).abs() < 1.0);
        // up to Level 1 (plus a little) cuts both
        d.patch_shaft(id, &serde_json::json!({ "top_level": l1, "top_offset_mm": 100.0 })).unwrap();
        assert!((fl(&d, high).area_mm2() - (full - 6e6)).abs() < 1.0);
        // a shaft over the edge takes only what it overlaps
        let edge = d.add_shaft_sketch(ground, rect(9000.0, 7000.0, 11000.0, 9000.0), vec![], Some(l1)).unwrap();
        assert!((fl(&d, high).area_mm2() - (full - 7e6)).abs() < 1.0);
        d.undo().unwrap();
        assert!(d.shaft(edge).is_none());
        assert!((fl(&d, high).area_mm2() - (full - 6e6)).abs() < 1.0, "undo puts the floor back as well");
        // moving the shaft moves the hole; deleting it closes the hole
        d.transform_elements(&[id], crate::edit::Xform::Move { dx: 1000.0, dy: 0.0 }, Default::default()).unwrap();
        assert!(fl(&d, high).openings[0].iter().any(|p| (p.x - 5000.0).abs() < 1e-6));
        d.delete_items(&[id]).unwrap();
        assert!(fl(&d, high).openings.is_empty());
        assert!((fl(&d, high).area_mm2() - full).abs() < 1.0);
    }
}
