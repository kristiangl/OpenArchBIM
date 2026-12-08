//! Fascias and gutters: a profile run along roof eaves (Roof > Fascia, Roof > Gutter). Each is one element holding
//! the eaves it runs along, picked edge by edge; where two of its eaves meet at a corner the pieces are mitred.
//! The type holds the profile (a Profiles family type, or a plain rectangle) and the material.
//!
//! The profile's frame sits on the eave: x out from the roof, square to the eave in plan, y up, with its origin at
//! the top outer corner of the roof's edge. A fascia hangs down from there against the roof's edge; a gutter sits
//! out past it. The offsets move the profile out and up from there; the flips mirror it about its own axes.

use crate::doc::Document;
use crate::element::{Element, Id};
use crate::geom::Point;
use crate::wallsweep::{SweepKind, SweepPiece};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoofSweepKind {
    #[default]
    Fascia,
    Gutter,
}

impl RoofSweepKind {
    pub fn label(&self) -> &'static str {
        match self {
            RoofSweepKind::Fascia => "Fascia",
            RoofSweepKind::Gutter => "Gutter",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoofSweepType {
    pub name: String,
    #[serde(default)]
    pub kind: RoofSweepKind,
    /// A Profiles family type; none for a plain rectangle of `size_mm`.
    #[serde(default)]
    pub profile: Option<Id>,
    /// Out from the roof, for the plain rectangle.
    #[serde(default = "default_width")]
    pub width_mm: f64,
    /// Down from the top of the roof's edge, for the plain rectangle.
    #[serde(default = "default_depth")]
    pub depth_mm: f64,
    #[serde(default)]
    pub material: Option<String>,
    #[serde(default)]
    pub type_mark: String,
    #[serde(default)]
    pub description: String,
}

fn default_width() -> f64 {
    25.0
}

fn default_depth() -> f64 {
    200.0
}

/// One eave a fascia or gutter runs along: a roof and the sketch edge (counted over all of its loops).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoofEdgeRef {
    pub roof: Id,
    pub edge: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoofSweep {
    pub sweep_type: Id,
    pub edges: Vec<RoofEdgeRef>,
    /// Up from the roof's top outer edge (mm).
    #[serde(default)]
    pub vertical_offset_mm: f64,
    /// Out from the roof's edge (mm).
    #[serde(default)]
    pub horizontal_offset_mm: f64,
    #[serde(default)]
    pub flip_horizontal: bool,
    #[serde(default)]
    pub flip_vertical: bool,
    #[serde(default)]
    pub mark: String,
    #[serde(default)]
    pub comments: String,
    #[serde(default)]
    pub pinned: bool,
}

/// An eave in 3D: its two ends on the roof's top outer edge (mm) and the way out from the roof.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Eave {
    pub a: [f64; 3],
    pub b: [f64; 3],
    pub out: Point,
}

impl Document {
    pub fn roof_sweep_types(&self) -> Vec<(Id, &RoofSweepType)> {
        self.iter().filter_map(|(id, e)| if let Element::RoofSweepType(t) = e { Some((id, t)) } else { None }).collect()
    }

    pub fn roof_sweeps(&self) -> Vec<(Id, &RoofSweep)> {
        self.iter().filter_map(|(id, e)| if let Element::RoofSweep(s) = e { Some((id, s)) } else { None }).collect()
    }

    pub fn roof_sweep(&self, id: Id) -> Option<&RoofSweep> {
        match self.get(id) {
            Some(Element::RoofSweep(s)) => Some(s),
            _ => None,
        }
    }

    pub fn roof_sweep_type(&self, id: Id) -> Option<&RoofSweepType> {
        match self.get(id) {
            Some(Element::RoofSweepType(t)) => Some(t),
            _ => None,
        }
    }

    /// The eave along a roof's sketch edge: the low edge of the sloping plane that grows from it, or on a flat roof
    /// the edge itself at the roof's top. A gable edge on a sloping roof has no eave.
    pub fn roof_eave(&self, roof: Id, edge: usize) -> Option<Eave> {
        let Some(Element::Roof(r)) = self.get(roof) else { return None };
        let g = self.roof_geometry(r)?;
        if g.faces.is_empty() {
            // flat: the sketch edge, out to the right of the outline (counter-clockwise outlines, clockwise openings)
            let e = r.loops().iter().flatten().nth(edge)?;
            let (p, q) = (e.curve.start(), e.curve.end());
            let len = p.dist(&q);
            if len < 1.0 {
                return None;
            }
            let region = g.regions.iter().find(|rg| rg.outer.iter().chain(rg.holes.iter().flatten()).any(|v| v.dist(&p) < 1.0))?;
            let ccw = crate::geom::signed_area(&region.outer) > 0.0;
            let on_outer = region.outer.iter().any(|v| v.dist(&p) < 1.0);
            let (dx, dy) = ((q.x - p.x) / len, (q.y - p.y) / len);
            // the right of the edge's own direction, then turned round if the loop runs the other way
            let mut out = Point::new(dy, -dx);
            let mid = Point::new((p.x + q.x) / 2.0 + out.x, (p.y + q.y) / 2.0 + out.y);
            let inside = crate::curve::point_in_polygon(mid, &region.outer) && !region.holes.iter().any(|h| crate::curve::point_in_polygon(mid, h));
            if inside {
                out = Point::new(-out.x, -out.y);
            }
            let _ = (ccw, on_outer);
            let z = g.base_z;
            return Some(Eave { a: [p.x, p.y, z], b: [q.x, q.y, z], out });
        }
        let f = g.faces.iter().find(|f| !f.vertical && f.edge == edge)?;
        let zmin = f.poly.iter().map(|q| q[2]).fold(f64::INFINITY, f64::min);
        let m = f.poly.len();
        let side = f.ends.iter().copied().filter(|&i| (f.poly[i % m][2] - zmin).abs() < 1.0 && (f.poly[(i + 1) % m][2] - zmin).abs() < 1.0).max_by(|&i, &j| {
            let l = |k: usize| (f.poly[(k + 1) % m][0] - f.poly[k % m][0]).hypot(f.poly[(k + 1) % m][1] - f.poly[k % m][1]);
            l(i).total_cmp(&l(j))
        })?;
        let (a, b) = (f.poly[side % m], f.poly[(side + 1) % m]);
        Some(Eave { a, b, out: Point::new(f.outward[0], f.outward[1]) })
    }

    /// The profile of a fascia or gutter in its own frame (x out, y up), flipped and offset as the element asks.
    pub fn roof_sweep_profile(&self, s: &RoofSweep) -> Vec<Vec<Point>> {
        let Some(t) = self.roof_sweep_type(s.sweep_type) else { return vec![] };
        let rings = match t.profile.map(|p| self.profile_type_rings(p)) {
            Some(Ok(r)) => r,
            _ => {
                let (w, h) = (t.width_mm, t.depth_mm);
                // a fascia hangs down from the roof's edge; a gutter sits below its top, out past it
                vec![vec![Point::new(0.0, -h), Point::new(w, -h), Point::new(w, 0.0), Point::new(0.0, 0.0)]]
            }
        };
        rings
            .into_iter()
            .map(|r| {
                let mut r: Vec<Point> = r
                    .iter()
                    .map(|p| {
                        let x = if s.flip_horizontal { -p.x } else { p.x };
                        let y = if s.flip_vertical { -p.y } else { p.y };
                        Point::new(x + s.horizontal_offset_mm, y + s.vertical_offset_mm)
                    })
                    .collect();
                if crate::geom::signed_area(&r) < 0.0 {
                    r.reverse();
                }
                r
            })
            .filter(|r| r.len() >= 3)
            .collect()
    }

    /// A fascia or gutter as straight pieces, one an eave, mitred where two of its eaves meet.
    pub fn roof_sweep_pieces(&self, id: Id) -> Vec<SweepPiece> {
        let Some(s) = self.roof_sweep(id) else { return vec![] };
        let profile = self.roof_sweep_profile(s);
        if profile.is_empty() {
            return vec![];
        }
        let material = self.roof_sweep_type(s.sweep_type).and_then(|t| t.material.clone());
        let eaves: Vec<(usize, Eave)> = s.edges.iter().enumerate().filter_map(|(k, e)| self.roof_eave(e.roof, e.edge).map(|v| (k, v))).collect();
        let near = |p: [f64; 3], q: [f64; 3]| (p[0] - q[0]).hypot(p[1] - q[1]) < 1.0 && (p[2] - q[2]).abs() < 1.0;
        let mut out = vec![];
        for (k, ev) in &eaves {
            let (a, b) = (Point::new(ev.a[0], ev.a[1]), Point::new(ev.b[0], ev.b[1]));
            let len = a.dist(&b);
            if len < 1.0 {
                continue;
            }
            let dir = Point::new((b.x - a.x) / len, (b.y - a.y) / len);
            // along the eave the way that keeps `out` on the right-hand side, so pieces run the same way round
            let (a, b, dir, z0, z1) = if dir.x * ev.out.y - dir.y * ev.out.x < 0.0 { (a, b, dir, ev.a[2], ev.b[2]) } else { (b, a, Point::new(-dir.x, -dir.y), ev.b[2], ev.a[2]) };
            // the mitre at each end: along the bisector of this eave's and the neighbour's ways out
            let mitre = |at: [f64; 3]| -> Option<Point> {
                let other = eaves.iter().find(|(j, o)| j != k && (near(o.a, at) || near(o.b, at)))?;
                let m = Point::new(ev.out.x + other.1.out.x, ev.out.y + other.1.out.y);
                let l = m.x.hypot(m.y);
                (l > 1e-6).then(|| Point::new(m.x / l, m.y / l))
            };
            let start = if near(ev.a, [a.x, a.y, z0]) { ev.a } else { ev.b };
            let end = if near(ev.a, [b.x, b.y, z1]) { ev.a } else { ev.b };
            let (m0, m1) = (mitre(start), mitre(end));
            let zat = |s: f64| z0 + (z1 - z0) * (s / len);
            let mut rings = vec![];
            for r in &profile {
                let mut ra = vec![];
                let mut rb = vec![];
                for p in r {
                    // the corner's line along the eave, and where it meets each end's mitre line
                    let o = Point::new(a.x + ev.out.x * p.x, a.y + ev.out.y * p.x);
                    let s0 = m0.and_then(|m| crate::wallsweep::cross_at_pub(o, dir, a, Point::new(a.x + m.x, a.y + m.y))).unwrap_or(0.0);
                    let s1 = m1.and_then(|m| crate::wallsweep::cross_at_pub(o, dir, b, Point::new(b.x + m.x, b.y + m.y))).unwrap_or(len);
                    ra.push([o.x + dir.x * s0, o.y + dir.y * s0, zat(s0.clamp(0.0, len)) + p.y]);
                    rb.push([o.x + dir.x * s1, o.y + dir.y * s1, zat(s1.clamp(0.0, len)) + p.y]);
                }
                rings.push((ra, rb));
            }
            out.push(SweepPiece { wall: id, index: *k, kind: SweepKind::Sweep, material: material.clone(), rings, profile: profile.clone(), dir, out: ev.out });
        }
        out
    }

    /// A type of the kind, made the first time one is needed: 25 x 200 mm for a fascia, 125 x 100 mm for a gutter.
    pub fn ensure_roof_sweep_type(&mut self, kind: RoofSweepKind) -> Result<Id, String> {
        if let Some((id, _)) = self.roof_sweep_types().into_iter().find(|(_, t)| t.kind == kind) {
            return Ok(id);
        }
        let (name, size) = match kind {
            RoofSweepKind::Fascia => ("Fascia 25 x 200", [25.0, 200.0]),
            RoofSweepKind::Gutter => ("Gutter 125 x 100", [125.0, 100.0]),
        };
        let t = RoofSweepType { name: name.into(), kind, profile: None, width_mm: size[0], depth_mm: size[1], material: None, type_mark: String::new(), description: String::new() };
        let mut id = 0;
        self.transact(&format!("New {} type", kind.label()), |tx| {
            id = tx.add(Element::RoofSweepType(t));
            Ok(())
        })?;
        Ok(id)
    }

    /// Place a fascia or gutter along the eaves given. A gutter starts out past the fascia, if the roof has one
    /// along the first eave.
    pub fn add_roof_sweep(&mut self, kind: RoofSweepKind, edges: Vec<RoofEdgeRef>) -> Result<Id, String> {
        if edges.is_empty() {
            return Err("pick at least one roof edge".into());
        }
        for e in &edges {
            if self.roof_eave(e.roof, e.edge).is_none() {
                return Err("that roof edge has no eave (a gable or a curved edge)".into());
            }
        }
        let mut id = 0;
        self.grouped(&format!("Roof: {}", kind.label()), |d| {
            let sweep_type = d.ensure_roof_sweep_type(kind)?;
            let horizontal_offset_mm = match kind {
                RoofSweepKind::Gutter => d
                    .roof_sweeps()
                    .into_iter()
                    .filter(|(_, s)| d.roof_sweep_type(s.sweep_type).is_some_and(|t| t.kind == RoofSweepKind::Fascia) && s.edges.contains(&edges[0]))
                    .map(|(_, s)| {
                        let p = d.roof_sweep_profile(s);
                        p.iter().flatten().map(|q| q.x).fold(0.0, f64::max)
                    })
                    .fold(0.0, f64::max),
                RoofSweepKind::Fascia => 0.0,
            };
            let s = RoofSweep { sweep_type, edges: edges.clone(), vertical_offset_mm: 0.0, horizontal_offset_mm, flip_horizontal: false, flip_vertical: false, mark: String::new(), comments: String::new(), pinned: false };
            d.transact(&format!("Roof: {}", kind.label()), |tx| {
                id = tx.add(Element::RoofSweep(s));
                Ok(())
            })
        })?;
        Ok(id)
    }

    /// Add an eave to a fascia or gutter, or take it off if it is already there (Add/Remove Segments). The last
    /// eave cannot be taken off; delete the element instead.
    pub fn toggle_roof_sweep_edge(&mut self, id: Id, edge: RoofEdgeRef) -> Result<(), String> {
        let Some(mut s) = self.roof_sweep(id).cloned() else { return Err("not a fascia or gutter".into()) };
        if let Some(k) = s.edges.iter().position(|e| *e == edge) {
            if s.edges.len() == 1 {
                return Err("a fascia or gutter needs at least one edge; delete it instead".into());
            }
            s.edges.remove(k);
        } else {
            if self.roof_eave(edge.roof, edge.edge).is_none() {
                return Err("that roof edge has no eave".into());
            }
            s.edges.push(edge);
        }
        self.transact("Add/Remove Segments", |tx| tx.update(id, Element::RoofSweep(s)))
    }

    /// The roof edge nearest a plan point, within `tol` mm, that has an eave.
    pub fn roof_edge_at(&self, p: Point, tol: f64) -> Option<RoofEdgeRef> {
        let mut best: Option<(f64, RoofEdgeRef)> = None;
        for (rid, e) in self.iter() {
            let Element::Roof(r) = e else { continue };
            for (k, edge) in r.loops().iter().flatten().enumerate() {
                let Some(ev) = self.roof_eave(rid, k) else { continue };
                let _ = edge;
                let (a, b) = (Point::new(ev.a[0], ev.a[1]), Point::new(ev.b[0], ev.b[1]));
                let d = crate::geom::dist_to_segment(p, a, b);
                if d <= tol && best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, RoofEdgeRef { roof: rid, edge: k }));
                }
            }
        }
        best.map(|(_, e)| e)
    }

    /// The length of a fascia or gutter along its eaves (mm), for schedules.
    pub fn roof_sweep_length(&self, id: Id) -> f64 {
        self.roof_sweep(id).map_or(0.0, |s| s.edges.iter().filter_map(|e| self.roof_eave(e.roof, e.edge)).map(|ev| (ev.b[0] - ev.a[0]).hypot(ev.b[1] - ev.a[1])).sum())
    }

    pub fn patch_roof_sweep(&mut self, id: Id, patch: &serde_json::Value) -> Result<(), String> {
        let Some(s) = self.roof_sweep(id).cloned() else { return Err("not a fascia or gutter".into()) };
        let n: RoofSweep = crate::doc::apply_patch(&s, patch)?;
        if n == s {
            return Ok(());
        }
        if n.edges != s.edges || n.sweep_type != s.sweep_type {
            if self.roof_sweep_type(n.sweep_type).is_none() {
                return Err("unknown fascia or gutter type".into());
            }
            if n.edges.is_empty() {
                return Err("a fascia or gutter needs at least one edge".into());
            }
        }
        if ![n.vertical_offset_mm, n.horizontal_offset_mm].iter().all(|v| v.is_finite()) {
            return Err("offsets must be numbers".into());
        }
        self.transact("Modify fascia or gutter", |tx| tx.update(id, Element::RoofSweep(n)))
    }

    pub fn patch_roof_sweep_type(&mut self, id: Id, patch: &serde_json::Value) -> Result<(), String> {
        let Some(t) = self.roof_sweep_type(id).cloned() else { return Err("not a fascia or gutter type".into()) };
        let n: RoofSweepType = crate::doc::apply_patch(&t, patch)?;
        if n == t {
            return Ok(());
        }
        if n.name.trim().is_empty() {
            return Err("a type needs a name".into());
        }
        if n.kind != t.kind {
            return Err("a fascia type cannot become a gutter type, or the other way".into());
        }
        if n.profile.is_none() && !(n.width_mm >= 1.0 && n.depth_mm >= 1.0 && n.width_mm.is_finite() && n.depth_mm.is_finite()) {
            return Err("the profile must be at least 1 mm each way".into());
        }
        if let Some(p) = n.profile {
            self.profile_type_rings(p)?;
        }
        self.transact("Modify fascia or gutter type", |tx| tx.update(id, Element::RoofSweepType(n)))
    }

    pub fn duplicate_roof_sweep_type(&mut self, id: Id, name: &str) -> Result<Id, String> {
        let Some(t) = self.roof_sweep_type(id).cloned() else { return Err("not a fascia or gutter type".into()) };
        let name = name.trim();
        if name.is_empty() {
            return Err("a type needs a name".into());
        }
        if self.roof_sweep_types().iter().any(|(_, x)| x.name == name) {
            return Err(format!("a type named '{name}' already exists"));
        }
        let mut out = 0;
        self.transact("Duplicate type", |tx| {
            out = tx.add(Element::RoofSweepType(RoofSweepType { name: name.into(), ..t }));
            Ok(())
        })?;
        Ok(out)
    }

    /// Fascias and gutters lose the eaves of a roof that has gone (or an edge that no longer has an eave); one left
    /// with none goes too.
    pub(crate) fn prune_roof_sweeps(&mut self) -> Result<(), String> {
        let mut changes: Vec<(Id, Option<RoofSweep>)> = vec![];
        for (id, s) in self.roof_sweeps() {
            let keep: Vec<RoofEdgeRef> = s.edges.iter().copied().filter(|e| matches!(self.get(e.roof), Some(Element::Roof(_)))).collect();
            if keep.len() == s.edges.len() {
                continue;
            }
            changes.push((id, (!keep.is_empty()).then(|| RoofSweep { edges: keep, ..s.clone() })));
        }
        if changes.is_empty() {
            return Ok(());
        }
        self.transact("Delete fascias and gutters", |tx| {
            for (id, s) in changes {
                match s {
                    Some(s) => tx.update(id, Element::RoofSweep(s))?,
                    None => tx.remove(id)?,
                }
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roof::RoofEdge;

    /// A 10 x 6 m hip roof at 3 m, every edge sloping at 25 degrees.
    fn hip_roof() -> (Document, Id) {
        let mut d = Document::new_project();
        let level = d.levels()[0].0;
        let rt = d.roof_types()[0].0;
        let pts = [Point::new(0.0, 0.0), Point::new(10000.0, 0.0), Point::new(10000.0, 6000.0), Point::new(0.0, 6000.0)];
        let edges: Vec<RoofEdge> = (0..4)
            .map(|i| {
                let mut e = RoofEdge::new(crate::curve::Curve::line(pts[i], pts[(i + 1) % 4]));
                e.defines_slope = true;
                e.slope_deg = 25.0;
                e
            })
            .collect();
        let r = d.add_roof_sketch(rt, level, edges).unwrap();
        (d, r)
    }

    #[test]
    fn a_fascia_runs_along_the_eaves_and_mitres_at_the_corner() {
        let (mut d, r) = hip_roof();
        let f = d.add_roof_sweep(RoofSweepKind::Fascia, vec![RoofEdgeRef { roof: r, edge: 0 }, RoofEdgeRef { roof: r, edge: 1 }]).unwrap();
        let pieces = d.roof_sweep_pieces(f);
        assert_eq!(pieces.len(), 2);
        // the south eave: out is -y, the fascia hangs 200 mm below the eave and reaches 25 mm out
        let south = pieces.iter().find(|p| p.out.y < -0.9).unwrap();
        let (a, b) = &south.rings[0];
        let ys: Vec<f64> = a.iter().map(|q| q[1]).collect();
        assert!(ys.iter().all(|y| y.abs() < 1e-6 || (y + 25.0).abs() < 1e-6), "{ys:?}");
        let zs: Vec<f64> = a.iter().map(|q| q[2]).collect();
        let top = zs.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        assert!((top - zs.iter().cloned().fold(f64::INFINITY, f64::min) - 200.0).abs() < 1e-6);
        // at the south-east corner the outer corner of the profile reaches past the eave's end by its width (a mitre)
        let east_end = a.iter().chain(b.iter()).map(|q| q[0]).fold(f64::NEG_INFINITY, f64::max);
        assert!((east_end - 10025.0).abs() < 1e-6, "{east_end}");
        assert!((d.roof_sweep_length(f) - 16000.0).abs() < 1.0);
        assert!(!crate::wallsweep::sweep_mesh(south).is_empty());
    }

    #[test]
    fn a_gutter_sits_past_the_fascia_and_goes_with_its_roof() {
        let (mut d, r) = hip_roof();
        let e = RoofEdgeRef { roof: r, edge: 0 };
        d.add_roof_sweep(RoofSweepKind::Fascia, vec![e]).unwrap();
        let g = d.add_roof_sweep(RoofSweepKind::Gutter, vec![e]).unwrap();
        assert_eq!(d.roof_sweep(g).unwrap().horizontal_offset_mm, 25.0);
        // picking near the south eave in plan finds edge 0
        let found = d.roof_edge_at(Point::new(5000.0, -300.0), 500.0).unwrap();
        assert_eq!(found, e);
        // the edge picked again comes off; a new one goes on
        d.toggle_roof_sweep_edge(g, RoofEdgeRef { roof: r, edge: 2 }).unwrap();
        assert_eq!(d.roof_sweep(g).unwrap().edges.len(), 2);
        d.toggle_roof_sweep_edge(g, e).unwrap();
        assert_eq!(d.roof_sweep(g).unwrap().edges, vec![RoofEdgeRef { roof: r, edge: 2 }]);
        d.delete_items(&[r]).unwrap();
        assert!(d.roof_sweeps().is_empty());
        assert_eq!(d.roof_sweep_types().len(), 2, "the types stay");
    }

    #[test]
    fn sections_cut_a_fascia() {
        let (mut d, r) = hip_roof();
        let f = d.add_roof_sweep(RoofSweepKind::Fascia, vec![RoofEdgeRef { roof: r, edge: 0 }]).unwrap();
        let level = d.levels()[0].0;
        let s = d.add_section(level, Point::new(5000.0, -2000.0), Point::new(5000.0, 3000.0), false).unwrap();
        let sv = d.section(s).unwrap().view.unwrap();
        let data = d.elevation_data(sv).unwrap();
        assert!(data.items.iter().any(|i| i.id == f && i.cut), "the fascia is cut");
    }
}
