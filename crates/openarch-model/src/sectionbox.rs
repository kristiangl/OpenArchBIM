//! A 3D view's section box: a box, turned about the vertical, outside which the model is not drawn. Where the box
//! cuts through an element the cut face is closed over, so a wall cut by the box reads as solid.
//!
//! The box is kept on the view with its extents even while it is off, so turning it back on brings back the same
//! box. Its extents are in the box's own frame: `min` and `max` are corners in world millimetres of the box before it
//! is turned by `rotation_deg` about the vertical through its centre.

use crate::doc::Document;
use crate::element::Id;
use crate::geom::Point;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A point in mm, by name so each coordinate can be edited on its own.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct Xyz {
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default)]
    pub z: f64,
}

impl Xyz {
    pub fn arr(&self) -> [f64; 3] {
        [self.x, self.y, self.z]
    }
}

impl From<[f64; 3]> for Xyz {
    fn from(a: [f64; 3]) -> Self {
        Xyz { x: a[0], y: a[1], z: a[2] }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SectionBox {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub min: Xyz,
    #[serde(default)]
    pub max: Xyz,
    #[serde(default)]
    pub rotation_deg: f64,
}

impl SectionBox {
    /// Never turned on: nothing to keep in the file.
    pub fn is_unset(&self) -> bool {
        *self == SectionBox::default()
    }

    pub fn has_extent(&self) -> bool {
        let (lo, hi) = (self.min.arr(), self.max.arr());
        (0..3).all(|i| hi[i].is_finite() && lo[i].is_finite() && hi[i] - lo[i] >= 1.0)
    }

    /// The box's centre (mm) and half sizes (mm) in its own frame.
    pub fn frame(&self) -> ([f64; 3], [f64; 3]) {
        let (lo, hi) = (self.min.arr(), self.max.arr());
        let c = [0, 1, 2].map(|i| (lo[i] + hi[i]) / 2.0);
        let h = [0, 1, 2].map(|i| (hi[i] - lo[i]) / 2.0);
        (c, h)
    }

    /// The eight corners in world mm: the bottom four counter-clockwise, then the top four above them.
    pub fn corners(&self) -> [[f64; 3]; 8] {
        let (c, h) = self.frame();
        let (s, co) = self.rotation_deg.to_radians().sin_cos();
        let at = |x: f64, y: f64, z: f64| [c[0] + x * co - y * s, c[1] + x * s + y * co, c[2] + z];
        let (x, y, z) = (h[0], h[1], h[2]);
        [at(-x, -y, -z), at(x, -y, -z), at(x, y, -z), at(-x, y, -z), at(-x, -y, z), at(x, -y, z), at(x, y, z), at(-x, y, z)]
    }

    pub fn check(&self) -> Result<(), String> {
        let nums = self.min.arr().into_iter().chain(self.max.arr()).chain(std::iter::once(self.rotation_deg));
        if !nums.into_iter().all(|v| v.is_finite()) {
            return Err("the section box's extents must be numbers".into());
        }
        if self.enabled && !self.has_extent() {
            return Err("the section box must be at least 1 mm each way".into());
        }
        Ok(())
    }
}

impl Document {
    /// A box round the whole model, a little larger than it: what a section box starts as.
    pub fn section_box_around_model(&self) -> SectionBox {
        let (a, b) = self.model_bounds().unwrap_or((Point::new(-5000.0, -5000.0), Point::new(5000.0, 5000.0)));
        let (z0, z1) = self.model_z_extent();
        let (z0, z1) = if z1 > z0 { (z0, z1) } else { (0.0, 3000.0) };
        let m = 500.0;
        SectionBox { enabled: true, min: [a.x - m, a.y - m, z0 - m].into(), max: [b.x + m, b.y + m, z1 + m].into(), rotation_deg: 0.0 }
    }

    /// Selection Box: a box round the elements given, as tight as their plan extents and heights allow.
    pub fn section_box_around(&self, ids: &[Id]) -> Option<SectionBox> {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for &id in ids {
            let Some((a, b, z0, z1)) = self.element_box(id) else { continue };
            for (i, (l, h)) in [(a.x, b.x), (a.y, b.y), (z0, z1)].into_iter().enumerate() {
                lo[i] = lo[i].min(l);
                hi[i] = hi[i].max(h);
            }
        }
        if !lo.iter().chain(hi.iter()).all(|v| v.is_finite()) {
            return None;
        }
        let m = 300.0;
        Some(SectionBox { enabled: true, min: lo.map(|v| v - m).into(), max: hi.map(|v| v + m).into(), rotation_deg: 0.0 })
    }

    /// An element's extent in plan and height (mm), where the model knows it.
    pub fn element_box(&self, id: Id) -> Option<(Point, Point, f64, f64)> {
        use crate::element::Element;
        let e = self.get(id)?;
        let plan: Vec<Point> = match e {
            Element::Wall(w) => self.wall_polygons().remove(&id).unwrap_or_else(|| vec![w.start, w.end]),
            Element::Floor(f) => f.loops.iter().flat_map(|l| crate::curve::loop_polygon(l, 50.0)).collect(),
            Element::Ceiling(c) => c.loops.iter().flat_map(|l| crate::curve::loop_polygon(l, 50.0)).collect(),
            Element::Soffit(s) => s.loops.iter().flat_map(|l| crate::curve::loop_polygon(l, 50.0)).collect(),
            Element::Roof(r) => self.roof_geometry(r).map(|g| g.regions.iter().flat_map(|g| g.outer.clone()).collect()).unwrap_or_default(),
            Element::FamilyInstance(_) => {
                let f = self.instance_frame(id)?;
                let c = Point::new(f.origin.x + f.dir.x * f.x_off, f.origin.y + f.dir.y * f.x_off);
                let r = f.width.max(f.wall_left + f.wall_right).max(100.0);
                vec![Point::new(c.x - r, c.y - r), Point::new(c.x + r, c.y + r)]
            }
            _ => return None,
        };
        if plan.is_empty() {
            return None;
        }
        let (mut a, mut b) = (plan[0], plan[0]);
        for p in &plan {
            a = Point::new(a.x.min(p.x), a.y.min(p.y));
            b = Point::new(b.x.max(p.x), b.y.max(p.y));
        }
        let (z0, z1) = match e {
            Element::Wall(w) => self.wall_extent(w),
            Element::FamilyInstance(_) => {
                let f = self.instance_frame(id)?;
                (f.z0, f.z1)
            }
            Element::Roof(r) => self.roof_geometry(r).map_or_else(|| self.model_z_extent(), |g| (g.base_z, g.top_z)),
            _ => self.model_z_extent(),
        };
        Some((a, b, z0, z1))
    }
}

/// Clip a mesh (x, y, z, nx, ny, nz per vertex, metres, three vertices a triangle, as the 3D view takes it) to the
/// box, and close over each cut face of a solid. A mesh that is not closed is clipped without caps where its cut
/// edges do not meet up.
pub fn clip_mesh(verts: &[f32], b: &SectionBox) -> Vec<f32> {
    let (c, h) = b.frame();
    let c = c.map(|v| v / 1000.0);
    let h = h.map(|v| v / 1000.0);
    let (s, co) = b.rotation_deg.to_radians().sin_cos();
    // world to the box's frame (centre at the origin) and back
    let local = |p: [f64; 3]| {
        let (x, y) = (p[0] - c[0], p[1] - c[1]);
        [x * co + y * s, -x * s + y * co, p[2] - c[2]]
    };
    let world = |q: [f64; 3]| [c[0] + q[0] * co - q[1] * s, c[1] + q[0] * s + q[1] * co, c[2] + q[2]];
    let world_dir = |n: [f64; 3]| [n[0] * co - n[1] * s, n[0] * s + n[1] * co, n[2]];

    let mut out: Vec<f32> = Vec::with_capacity(verts.len());
    let push = |out: &mut Vec<f32>, p: [f64; 3], n: [f64; 3]| out.extend_from_slice(&[p[0] as f32, p[1] as f32, p[2] as f32, n[0] as f32, n[1] as f32, n[2] as f32]);
    // the six faces: axis and side
    let planes: [(usize, f64); 6] = [(0, -1.0), (0, 1.0), (1, -1.0), (1, 1.0), (2, -1.0), (2, 1.0)];
    // how far outside a face a point lies (positive outside)
    let past = |q: &[f64; 3], (i, sg): (usize, f64)| sg * q[i] - h[i];
    let mut segments: Vec<Vec<([f64; 2], [f64; 2])>> = vec![vec![]; 6];
    for t in verts.chunks_exact(18) {
        let p = [0, 1, 2].map(|k| [t[k * 6] as f64, t[k * 6 + 1] as f64, t[k * 6 + 2] as f64]);
        let n = [t[3] as f64, t[4] as f64, t[5] as f64];
        let q = p.map(local);
        // where each face's plane crosses the triangle: an edge of the cap there
        for (f, &pl) in planes.iter().enumerate() {
            let d = q.map(|x| past(&x, pl));
            let mut pts = vec![];
            for k in 0..3 {
                let (a, bb) = (k, (k + 1) % 3);
                if (d[a] > 0.0) != (d[bb] > 0.0) {
                    let u = d[a] / (d[a] - d[bb]);
                    let x = [0, 1, 2].map(|i| q[a][i] + (q[bb][i] - q[a][i]) * u);
                    let (j, k2) = others(pl.0);
                    pts.push([x[j], x[k2]]);
                }
            }
            if pts.len() == 2 {
                segments[f].push((pts[0], pts[1]));
            }
        }
        // the triangle itself, cut back to the box
        let mut poly: Vec<([f64; 3], [f64; 3])> = (0..3).map(|k| (q[k], p[k])).collect();
        for &pl in &planes {
            if poly.is_empty() {
                break;
            }
            let mut next = vec![];
            for k in 0..poly.len() {
                let (a, bb) = (&poly[k], &poly[(k + 1) % poly.len()]);
                let (da, db) = (past(&a.0, pl), past(&bb.0, pl));
                if da <= 0.0 {
                    next.push(*a);
                }
                if (da > 0.0) != (db > 0.0) {
                    let u = da / (da - db);
                    let lerp = |x: [f64; 3], y: [f64; 3]| [0, 1, 2].map(|i| x[i] + (y[i] - x[i]) * u);
                    next.push((lerp(a.0, bb.0), lerp(a.1, bb.1)));
                }
            }
            poly = next;
        }
        for k in 1..poly.len().saturating_sub(1) {
            push(&mut out, poly[0].1, n);
            push(&mut out, poly[k].1, n);
            push(&mut out, poly[k + 1].1, n);
        }
    }
    // the caps: the closed loops of each face's cut edges, within the face
    for (f, &(i, sg)) in planes.iter().enumerate() {
        let loops = chain(&segments[f]);
        if loops.is_empty() {
            continue;
        }
        let (j, k) = others(i);
        let rect = vec![Point::new(-h[j], -h[k]), Point::new(h[j], -h[k]), Point::new(h[j], h[k]), Point::new(-h[j], h[k])];
        let shapes: Vec<crate::layers::Shape> = loops.into_iter().map(|l| vec![l]).collect();
        let inside = crate::layers::intersect_shapes(&shapes, &[vec![rect]]);
        let mut nl = [0.0; 3];
        nl[i] = sg;
        let nw = world_dir(nl);
        for s in inside {
            let region = crate::geom::Region { outer: s[0].clone(), holes: s[1..].to_vec() };
            let Some((pts, tris)) = crate::geom::triangulate_region(&region) else { continue };
            let at = |p: Point| {
                let mut q = [0.0; 3];
                q[i] = sg * h[i];
                q[j] = p.x;
                q[k] = p.y;
                world(q)
            };
            for tri in tris {
                let (a, bb, cc) = (at(pts[tri[0]]), at(pts[tri[1]]), at(pts[tri[2]]));
                // wound to face out of the box
                let e1 = [bb[0] - a[0], bb[1] - a[1], bb[2] - a[2]];
                let e2 = [cc[0] - a[0], cc[1] - a[1], cc[2] - a[2]];
                let cr = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
                let (bb, cc) = if cr[0] * nw[0] + cr[1] * nw[1] + cr[2] * nw[2] >= 0.0 { (bb, cc) } else { (cc, bb) };
                push(&mut out, a, nw);
                push(&mut out, bb, nw);
                push(&mut out, cc, nw);
            }
        }
    }
    out
}

/// The two axes across a face square to axis `i`.
fn others(i: usize) -> (usize, usize) {
    match i {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    }
}

/// Join segments end to end into closed loops; whatever does not close is dropped.
fn chain(segs: &[([f64; 2], [f64; 2])]) -> Vec<Vec<Point>> {
    let key = |p: [f64; 2]| ((p[0] * 1e5).round() as i64, (p[1] * 1e5).round() as i64);
    let mut at: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (n, (a, b)) in segs.iter().enumerate() {
        if key(*a) == key(*b) {
            continue;
        }
        at.entry(key(*a)).or_default().push(n);
        at.entry(key(*b)).or_default().push(n);
    }
    let mut used = vec![false; segs.len()];
    let mut loops = vec![];
    for start in 0..segs.len() {
        if used[start] || key(segs[start].0) == key(segs[start].1) {
            continue;
        }
        used[start] = true;
        let first = key(segs[start].0);
        let mut ring = vec![segs[start].0];
        let mut cur = segs[start].1;
        let mut closed = false;
        for _ in 0..segs.len() {
            if key(cur) == first {
                closed = true;
                break;
            }
            ring.push(cur);
            let Some(&n) = at.get(&key(cur)).and_then(|v| v.iter().find(|&&n| !used[n])) else { break };
            used[n] = true;
            cur = if key(segs[n].0) == key(cur) { segs[n].1 } else { segs[n].0 };
        }
        if closed && ring.len() >= 3 {
            loops.push(ring.into_iter().map(|p| Point::new(p[0], p[1])).collect());
        }
    }
    loops
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A closed box from (0,0,0) to (2,2,2) m, as triangles.
    fn cube() -> Vec<f32> {
        let ring = vec![Point::new(0.0, 0.0), Point::new(2000.0, 0.0), Point::new(2000.0, 2000.0), Point::new(0.0, 2000.0)];
        crate::mesh::solid_mesh(&ring, 0.0, 2000.0)
    }

    fn bounds(v: &[f32]) -> ([f32; 3], [f32; 3]) {
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for p in v.chunks_exact(6) {
            for i in 0..3 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
        }
        (lo, hi)
    }

    /// The area of the triangles facing along `n`.
    fn area_facing(v: &[f32], n: [f32; 3]) -> f64 {
        v.chunks_exact(18)
            .filter(|t| (t[3] - n[0]).abs() < 1e-4 && (t[4] - n[1]).abs() < 1e-4 && (t[5] - n[2]).abs() < 1e-4)
            .map(|t| {
                let p = |k: usize| [t[k * 6] as f64, t[k * 6 + 1] as f64, t[k * 6 + 2] as f64];
                let (a, b, c) = (p(0), p(1), p(2));
                let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
                let cr = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
                (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt() / 2.0
            })
            .sum()
    }

    #[test]
    fn a_box_through_a_solid_cuts_it_and_closes_the_cut() {
        let b = SectionBox { enabled: true, min: [-1000.0, -1000.0, -1000.0].into(), max: [1000.0, 3000.0, 1500.0].into(), rotation_deg: 0.0 };
        let v = clip_mesh(&cube(), &b);
        let (lo, hi) = bounds(&v);
        assert!((hi[0] - 1.0).abs() < 1e-5 && (hi[2] - 1.5).abs() < 1e-5 && lo[0].abs() < 1e-5, "{lo:?} {hi:?}");
        // the cut at x = 1 m is closed by a 1 x 1.5 m face looking along +x, and the top at 1.5 m by a 1 x 2 m one
        assert!((area_facing(&v, [1.0, 0.0, 0.0]) - 1.5 * 2.0).abs() < 1e-3, "{}", area_facing(&v, [1.0, 0.0, 0.0]));
        assert!((area_facing(&v, [0.0, 0.0, 1.0]) - 1.0 * 2.0).abs() < 1e-3);
    }

    #[test]
    fn a_turned_box_cuts_on_its_own_axes_and_a_box_round_everything_changes_nothing() {
        let all = SectionBox { enabled: true, min: [-5000.0; 3].into(), max: [5000.0; 3].into(), rotation_deg: 30.0 };
        assert_eq!(clip_mesh(&cube(), &all).len(), cube().len());
        // turned 45 degrees about (1, 1): the corner at (2, 2) is cut off square to the diagonal
        let half = 2f64.sqrt() * 1000.0 * 0.5;
        let b = SectionBox { enabled: true, min: [1000.0 - half, 1000.0 - 5000.0, -1000.0].into(), max: [1000.0 + half, 1000.0 + 5000.0, 5000.0].into(), rotation_deg: 45.0 };
        let v = clip_mesh(&cube(), &b);
        // across the diagonal from (1, 1) the box reaches half a diagonal each way: x + y up to 3 m
        let reach = v.chunks_exact(6).map(|p| p[0] + p[1]).fold(f32::NEG_INFINITY, f32::max);
        assert!((reach - 3.0).abs() < 1e-4, "{reach}");
        let s = std::f32::consts::FRAC_1_SQRT_2;
        assert!(area_facing(&v, [s, s, 0.0]) > 1.0, "the cut face along the diagonal is closed");
    }

    #[test]
    fn views_open_with_no_section_box_and_keep_it_while_it_is_off() {
        let v: crate::view::View = serde_json::from_value(serde_json::to_value(crate::view::View::floor_plan("A", 1)).unwrap()).unwrap();
        assert!(v.section_box.is_unset());
        let b = SectionBox { enabled: false, min: [0.0; 3].into(), max: [1000.0; 3].into(), rotation_deg: 0.0 };
        assert!(!b.is_unset() && b.check().is_ok());
        assert!(SectionBox { enabled: true, ..SectionBox::default() }.check().is_err());
    }
}
