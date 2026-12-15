//! Join Geometry: two elements that overlap made to read as one where they meet. The element that cuts keeps its
//! whole shape and the other loses what lies inside it, so a section through a wall and the slab it stands on shows
//! one outline instead of a clash, and two pieces of the same material run together without a line between them.
//!
//! A join is its own element (so undo, files and deleting either element all look after it), naming the two
//! elements and which of them cuts. Switch Join Order swaps that; Unjoin Geometry deletes the join.

use crate::doc::Document;
use crate::element::{Element, Id};
use crate::geom::Point;
use crate::site::ElevItem;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeometryJoin {
    pub a: Id,
    pub b: Id,
    /// Which of the two keeps its shape where they overlap.
    pub cutter: Id,
}

impl GeometryJoin {
    pub fn other(&self, id: Id) -> Id {
        if id == self.a { self.b } else { self.a }
    }
    pub fn cut(&self) -> Id {
        self.other(self.cutter)
    }
    pub fn joins(&self, x: Id, y: Id) -> bool {
        (self.a == x && self.b == y) || (self.a == y && self.b == x)
    }
}

impl Document {
    pub fn geometry_joins(&self) -> Vec<(Id, &GeometryJoin)> {
        self.iter().filter_map(|(id, e)| if let Element::GeometryJoin(j) = e { Some((id, j)) } else { None }).collect()
    }

    /// The join between two elements, if they are joined.
    pub fn geometry_join_between(&self, x: Id, y: Id) -> Option<(Id, &GeometryJoin)> {
        self.geometry_joins().into_iter().find(|(_, j)| j.joins(x, y))
    }

    /// The joins an element is part of.
    pub fn geometry_joins_of(&self, id: Id) -> Vec<(Id, &GeometryJoin)> {
        self.geometry_joins().into_iter().filter(|(_, j)| j.a == id || j.b == id).collect()
    }

    /// Whether an element has solid geometry that Join Geometry can join: walls (not curtain walls), floors, roofs,
    /// ceilings, structural columns, beams, foundations and slab edges.
    pub fn can_join_geometry(&self, id: Id) -> bool {
        match self.get(id) {
            Some(Element::Wall(w)) => self.curtain_of(w).is_none(),
            Some(Element::Floor(_) | Element::Roof(_) | Element::Ceiling(_) | Element::Soffit(_) | Element::StructuralColumn(_) | Element::Beam(_) | Element::WallFoundation(_) | Element::IsolatedFooting(_) | Element::SlabEdge(_)) => true,
            _ => false,
        }
    }

    /// Join `first` to `second`. The first element picked cuts the second, as it does in other BIM tools; Switch
    /// Join Order changes that afterwards.
    pub fn join_geometry(&mut self, first: Id, second: Id) -> Result<Id, String> {
        if first == second {
            return Err("pick two different elements to join".into());
        }
        for id in [first, second] {
            if self.get(id).is_none() {
                return Err("no such element".into());
            }
            if !self.can_join_geometry(id) {
                return Err(format!("{} has no geometry that can be joined", self.get(id).map_or("the element", |e| e.kind())));
            }
        }
        self.refuse_pinned(&[first, second], "joined")?;
        if self.geometry_join_between(first, second).is_some() {
            return Err("these elements are already joined".into());
        }
        let j = GeometryJoin { a: first, b: second, cutter: first };
        let mut out = 0;
        self.transact("Join Geometry", |tx| {
            out = tx.add(Element::GeometryJoin(j));
            Ok(())
        })?;
        Ok(out)
    }

    pub fn unjoin_geometry(&mut self, x: Id, y: Id) -> Result<(), String> {
        let Some((jid, _)) = self.geometry_join_between(x, y) else { return Err("these elements are not joined".into()) };
        self.transact("Unjoin Geometry", |tx| tx.remove(jid))
    }

    /// Swap which of two joined elements cuts the other.
    pub fn switch_join_order(&mut self, x: Id, y: Id) -> Result<(), String> {
        let Some((jid, j)) = self.geometry_join_between(x, y) else { return Err("these elements are not joined".into()) };
        let n = GeometryJoin { cutter: j.cut(), ..j.clone() };
        self.transact("Switch Join Order", |tx| tx.update(jid, Element::GeometryJoin(n)))
    }

    /// Joins whose elements have gone go with them.
    pub(crate) fn prune_geometry_joins(&mut self) -> Result<(), String> {
        let gone: Vec<Id> = self.geometry_joins().into_iter().filter(|(_, j)| self.get(j.a).is_none() || self.get(j.b).is_none()).map(|(i, _)| i).collect();
        if gone.is_empty() {
            return Ok(());
        }
        self.transact("Unjoin Geometry", |tx| {
            for i in gone {
                tx.remove(i)?;
            }
            Ok(())
        })
    }

    /// Apply the joins to what a section plane cuts: each cut element loses the area its cutter covers there, and
    /// where the two are the same material they read as one piece, with no line between.
    pub(crate) fn apply_geometry_joins(&self, items: &mut [ElevItem]) {
        for (_, j) in self.geometry_joins() {
            let (cutter, cut) = (j.cutter, j.cut());
            let clip: Vec<Vec<Point>> = items.iter().filter(|i| i.cut && i.id == cutter).flat_map(|i| i.polys.iter().map(|p| ring(p))).collect();
            if clip.is_empty() {
                continue;
            }
            for k in 0..items.len() {
                if !(items[k].cut && items[k].id == cut) {
                    continue;
                }
                let shapes: Vec<crate::layers::Shape> = items[k]
                    .polys
                    .iter()
                    .map(|p| {
                        let outer = ring(p);
                        let mut s = vec![outer.clone()];
                        s.extend(items[k].holes.iter().map(|h| ring(h)).filter(|h| h.first().is_some_and(|q| crate::curve::point_in_polygon(*q, &outer))));
                        s
                    })
                    .collect();
                let left = crate::layers::subtract_shapes(&shapes, &clip);
                let it = &mut items[k];
                it.polys = left.iter().filter_map(|s| s.first()).map(|r| back(r)).collect();
                it.holes = left.iter().flat_map(|s| s.iter().skip(1)).map(|r| back(r)).collect();
            }
            // the same material on both sides of the seam: the cut piece is drawn into its cutter's outline
            for k in 0..items.len() {
                let Some(mat) = items[k].material.clone().filter(|_| items[k].cut && items[k].id == cut && !items[k].polys.is_empty()) else { continue };
                let Some(c) = items.iter().position(|i| i.cut && i.id == cutter && i.material.as_deref() == Some(&mat)) else { continue };
                let mut rings: Vec<Vec<Point>> = items[c].polys.iter().map(|p| ring(p)).collect();
                rings.extend(items[k].polys.iter().map(|p| ring(p)));
                let merged = crate::layers::union_rings(&rings);
                // only pieces that touch merge; apart, each keeps its own outline
                if merged.len() >= rings.len() {
                    continue;
                }
                let holes: Vec<Vec<[f64; 2]>> = items[c].holes.iter().chain(items[k].holes.iter()).cloned().collect();
                items[c].polys = merged.iter().filter_map(|s| s.first()).map(|r| back(r)).collect();
                items[c].holes = merged.iter().flat_map(|s| s.iter().skip(1)).map(|r| back(r)).chain(holes).collect();
                items[k].stroke = false;
            }
        }
    }
}

fn ring(p: &[[f64; 2]]) -> Vec<Point> {
    p.iter().map(|q| Point::new(q[0], q[1])).collect()
}

fn back(r: &[Point]) -> Vec<[f64; 2]> {
    r.iter().map(|p| [p.x, p.y]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A wall standing on a slab that runs under it, and a section across both.
    fn wall_on_slab() -> (Document, Id, Id, Id) {
        let mut d = Document::new_project();
        let level = d.levels()[0].0;
        let wt = d.wall_types()[0].0;
        let w = d.add_wall(wt, level, Point::new(0.0, 0.0), Point::new(6000.0, 0.0), 2700.0).unwrap();
        // down through the slab under it
        d.patch_wall(w, &serde_json::json!({ "base_offset_mm": -150.0 })).unwrap();
        let ft = d.floor_types()[0].0;
        let f = d.add_floor(ft, level, vec![Point::new(-2000.0, -2000.0), Point::new(8000.0, -2000.0), Point::new(8000.0, 2000.0), Point::new(-2000.0, 2000.0)]).unwrap();
        let s = d.add_section(level, Point::new(3000.0, -3000.0), Point::new(3000.0, 3000.0), false).unwrap();
        let sv = d.section(s).unwrap().view.unwrap();
        (d, w, f, sv)
    }

    fn cut_area(d: &Document, view: Id, id: Id) -> f64 {
        let data = d.elevation_data(view).unwrap();
        data.items
            .iter()
            .filter(|i| i.cut && i.id == id)
            .map(|i| i.polys.iter().map(|p| crate::geom::signed_area(&ring(p)).abs()).sum::<f64>() - i.holes.iter().map(|h| crate::geom::signed_area(&ring(h)).abs()).sum::<f64>())
            .sum()
    }

    #[test]
    fn the_first_picked_cuts_the_second_and_the_order_switches() {
        let (mut d, w, f, sv) = wall_on_slab();
        let (wall0, floor0) = (cut_area(&d, sv, w), cut_area(&d, sv, f));
        // the slab sits under the wall's base: they overlap by the slab's thickness under the wall
        d.join_geometry(f, w).unwrap();
        let (wall1, floor1) = (cut_area(&d, sv, w), cut_area(&d, sv, f));
        assert!((floor1 - floor0).abs() < 1.0, "the slab cuts, so it keeps its shape");
        let lost = wall0 - wall1;
        assert!(lost > 1000.0, "the wall loses its foot inside the slab: {lost}");
        d.switch_join_order(f, w).unwrap();
        let (wall2, floor2) = (cut_area(&d, sv, w), cut_area(&d, sv, f));
        assert!((wall2 - wall0).abs() < 1.0, "now the wall cuts and keeps its shape");
        assert!((floor0 - floor2 - lost).abs() < 1.0, "the slab loses what the wall lost before: {floor0} {floor2} {lost}");
        d.unjoin_geometry(w, f).unwrap();
        assert!((cut_area(&d, sv, w) - wall0).abs() < 1.0 && (cut_area(&d, sv, f) - floor0).abs() < 1.0);
        assert!(d.geometry_joins().is_empty());
    }

    #[test]
    fn joining_twice_or_joining_a_view_is_refused_and_deleting_unjoins() {
        let (mut d, w, f, sv) = wall_on_slab();
        d.join_geometry(w, f).unwrap();
        assert!(d.join_geometry(f, w).is_err());
        assert!(d.join_geometry(w, sv).is_err());
        assert!(d.join_geometry(w, w).is_err());
        d.delete_items(&[f]).unwrap();
        assert!(d.geometry_joins().is_empty());
        d.undo();
        assert_eq!(d.geometry_joins().len(), 1);
    }
}
