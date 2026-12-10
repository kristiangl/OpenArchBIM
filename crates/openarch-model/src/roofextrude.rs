//! Roofs by extrusion (Architecture > Roof > Roof by Extrusion): an open profile sketched in an elevation or section,
//! run square to its work plane from Extrusion Start to Extrusion End. The profile is the roof's top surface; the
//! type's layers hang below it, measured square to each plane as a footprint roof's do.
//!
//! The profile's `x` runs along the work plane's horizontal axis (`right`) from `origin`, and its `y` is height above
//! the roof's reference level plus its offset, so moving the level moves the roof. The plane is stored whole (a point
//! and both directions) so a mirror keeps the geometry it maps, and so a work plane picked from a reference plane or
//! a face can be stored the same way.

use serde::{Deserialize, Serialize};

use crate::curve::Curve;
use crate::doc::Document;
use crate::element::Element;
use crate::geom::{Point, Region};
use crate::roof::{Roof, RoofFace, RoofGeometry, RoofShape};
use crate::Id;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoofExtrusion {
    /// A point on the work plane, in plan.
    pub origin: Point,
    /// The plane's horizontal axis in plan (unit length): the profile's `x` runs along it.
    pub right: [f64; 2],
    /// The direction the extrusion runs (unit length, square to the plane in plan).
    pub normal: [f64; 2],
    /// An open chain of curves: `x` along `right`, `y` height above the reference level plus offset.
    pub profile: Vec<Curve>,
    /// Extrusion Start and Extrusion End: distances along `normal` from the plane.
    #[serde(default)]
    pub start_mm: f64,
    #[serde(default)]
    pub end_mm: f64,
    /// The view or reference plane the profile was sketched on (Work Plane), if any.
    #[serde(default)]
    pub work_plane: Option<Id>,
}

impl RoofExtrusion {
    /// A plan point on the plane at `u` along it and `d` out from it.
    pub fn at(&self, u: f64, d: f64) -> Point {
        Point::new(self.origin.x + self.right[0] * u + self.normal[0] * d, self.origin.y + self.right[1] * u + self.normal[1] * d)
    }

    /// The profile as one run of points from one end to the other, or an error saying what is wrong with it.
    pub fn chain(&self) -> Result<Vec<Point>, String> {
        profile_chain(&self.profile)
    }
}

/// The curves of an open profile joined end to end into one polyline (arcs and splines as short lines).
pub fn profile_chain(curves: &[Curve]) -> Result<Vec<Point>, String> {
    if curves.is_empty() {
        return Err("Sketch the roof's profile first.".into());
    }
    const TOL: f64 = 1.0;
    let near = |a: Point, b: Point| a.dist(&b) < TOL;
    let ends: Vec<(Point, Point)> = curves.iter().map(|c| (c.start(), c.end())).collect();
    // the chain starts at an end point that no other curve shares
    let count = |p: Point| ends.iter().map(|(a, b)| near(*a, p) as usize + near(*b, p) as usize).sum::<usize>();
    let first = (0..curves.len()).flat_map(|i| [(i, false), (i, true)]).find(|&(i, rev)| count(if rev { ends[i].1 } else { ends[i].0 }) == 1);
    let Some((i0, rev0)) = first else {
        return Err("A roof by extrusion takes an open profile: one line or chain of lines, not a closed loop.".into());
    };
    let mut used = vec![false; curves.len()];
    let mut pts: Vec<Point> = vec![];
    let (mut i, mut rev) = (i0, rev0);
    loop {
        used[i] = true;
        let mut seg = curves[i].tessellate(50.0);
        if rev {
            seg.reverse();
        }
        if pts.is_empty() {
            pts.extend(seg);
        } else {
            pts.extend(seg.into_iter().skip(1));
        }
        let tail = *pts.last().unwrap();
        match (0..curves.len()).filter(|&k| !used[k]).find_map(|k| if near(ends[k].0, tail) { Some((k, false)) } else if near(ends[k].1, tail) { Some((k, true)) } else { None }) {
            Some((k, r)) => {
                i = k;
                rev = r;
            }
            None => break,
        }
    }
    if used.iter().any(|u| !u) {
        return Err("The profile has to be one connected chain of lines.".into());
    }
    if pts.windows(2).all(|w| (w[1].x - w[0].x).abs() < 1e-6) {
        return Err("The profile needs some horizontal run.".into());
    }
    Ok(pts)
}

/// The surface of an extruded roof: one plane per run of the profile (vertical runs have none), plumb cut at the
/// two ends of the extrusion and at both ends of the profile.
pub(crate) fn extrusion_geometry(x: &RoofExtrusion, z0: f64) -> Option<RoofGeometry> {
    let pts = x.chain().ok()?;
    let (d0, d1) = (x.start_mm.min(x.end_mm), x.start_mm.max(x.end_mm));
    if d1 - d0 < 1.0 {
        return None;
    }
    let mut g = RoofGeometry { base_z: f64::INFINITY, top_z: f64::NEG_INFINITY, ..RoofGeometry::default() };
    let n = pts.len();
    for p in &pts {
        g.base_z = g.base_z.min(z0 + p.y);
        g.top_z = g.top_z.max(z0 + p.y);
    }
    let corner = |u: f64, d: f64, z: f64| {
        let q = x.at(u, d);
        [q.x, q.y, z0 + z]
    };
    for i in 0..n - 1 {
        let (a, b) = (pts[i], pts[i + 1]);
        let du = b.x - a.x;
        if du.abs() < 1e-6 {
            continue;
        }
        let rise = (b.y - a.y) / du;
        // downhill in plan: along the plane's axis when the profile falls as it runs along it
        let sign = if rise > 0.0 { -1.0 } else { 1.0 };
        let mut poly = vec![corner(a.x, d0, a.y), corner(b.x, d0, b.y), corner(b.x, d1, b.y), corner(a.x, d1, a.y)];
        let mut ends = vec![0, 2];
        if i + 2 == n {
            ends.push(1);
        }
        if i == 0 {
            ends.push(3);
        }
        // keep the polygon counter-clockwise in plan, renumbering the sides it ends on
        let plan: Vec<Point> = poly.iter().map(|q| Point::new(q[0], q[1])).collect();
        if crate::geom::signed_area(&plan) < 0.0 {
            poly.reverse();
            // side k (from corner k to k + 1) becomes side 2 - k (mod 4) once the corners run the other way
            ends = ends.into_iter().map(|k| (6 - k) % 4).collect();
        }
        g.faces.push(RoofFace {
            poly,
            vertical: false,
            slope_deg: rise.abs().atan().to_degrees(),
            edge: i,
            outward: [x.right[0] * sign, x.right[1] * sign],
            ends,
        });
        if i > 0 {
            g.ridges.push([x.at(a.x, d0), x.at(a.x, d1)]);
        }
    }
    if g.faces.is_empty() {
        return None;
    }
    let (u0, u1) = pts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p.x), hi.max(p.x)));
    let mut outer = vec![x.at(u0, d0), x.at(u1, d0), x.at(u1, d1), x.at(u0, d1)];
    if crate::geom::signed_area(&outer) < 0.0 {
        outer.reverse();
    }
    g.regions.push(Region { outer, holes: vec![] });
    Some(g)
}

impl Document {
    /// Make a roof by extrusion from a profile sketched in an elevation or section (`curves` in the view's terms: `x`
    /// across the view, `y` height). The work plane is the view's; the extrusion runs into the view over the model's
    /// depth unless `start_mm`/`end_mm` are given.
    pub fn add_roof_extrusion(&mut self, roof_type: Id, level: Id, offset_mm: f64, view: Id, curves: &[Curve], extent: Option<(f64, f64)>) -> Result<Id, String> {
        if self.roof_type(roof_type).is_none() {
            return Err("unknown roof type".into());
        }
        let z0 = self.level(level).ok_or("unknown level")?.elevation_mm + offset_mm;
        let f = self.elevation_frame(view).ok_or("Sketch a roof by extrusion in an elevation or section view.")?;
        let origin = Point::new(f.origin[0], f.origin[1]);
        let (start, end) = match extent {
            Some(e) => e,
            None => {
                // over the depth of the walls the view looks at, with a 300 barge overhang past their centre lines
                let along = |p: Point| (p.x - origin.x) * f.look[0] + (p.y - origin.y) * f.look[1];
                match self.model_bounds() {
                    Some((lo, hi)) => {
                        let ds = [Point::new(lo.x, lo.y), Point::new(hi.x, lo.y), Point::new(hi.x, hi.y), Point::new(lo.x, hi.y)].map(along);
                        let (a, b) = ds.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), d| (lo.min(*d), hi.max(*d)));
                        if b - a > 100.0 { (a - 300.0, b + 300.0) } else { (0.0, 6000.0) }
                    }
                    None => (0.0, 6000.0),
                }
            }
        };
        let profile: Vec<Curve> = curves.iter().map(|c| c.transform(crate::edit::Xform::Move { dx: 0.0, dy: -z0 })).collect();
        let x = RoofExtrusion { origin, right: f.right, normal: f.look, profile, start_mm: start, end_mm: end, work_plane: Some(view) };
        x.chain()?;
        let mut r = Roof::new(roof_type, level, vec![]);
        r.base_offset_mm = offset_mm;
        r.shape = RoofShape::Extrusion(x);
        r.room_bounding = true;
        if self.roof_geometry(&r).is_none() {
            return Err("The profile could not be turned into a roof.".into());
        }
        self.transact("Create roof by extrusion", |tx| Ok(tx.add(Element::Roof(r))))
    }

    /// Edit Profile on a roof by extrusion: the profile in the terms of a view parallel to its plane (`x` across the
    /// view, `y` height).
    pub fn roof_extrusion_sketch(&self, id: Id, view: Id) -> Result<Vec<Curve>, String> {
        let r = self.roof(id).ok_or("not a roof")?;
        let RoofShape::Extrusion(x) = &r.shape else { return Err("not a roof by extrusion".into()) };
        let (shift, s, z0) = self.extrusion_view(r, x, view)?;
        Ok(x.profile.iter().map(|c| to_view(c, shift, s, z0)).collect())
    }

    /// Finish Edit Profile: the new profile, in the terms of the view it was sketched in.
    pub fn set_roof_extrusion_sketch(&mut self, id: Id, view: Id, curves: &[Curve]) -> Result<(), String> {
        self.refuse_pinned(&[id], "edited")?;
        let mut r = self.roof(id).cloned().ok_or("not a roof")?;
        let RoofShape::Extrusion(x) = &r.shape else { return Err("not a roof by extrusion".into()) };
        let (shift, s, z0) = self.extrusion_view(&r, x, view)?;
        let mut nx = x.clone();
        nx.profile = curves.iter().map(|c| from_view(c, shift, s, z0)).collect();
        nx.chain()?;
        r.shape = RoofShape::Extrusion(nx);
        if self.roof_geometry(&r).is_none() {
            return Err("The profile could not be turned into a roof.".into());
        }
        self.transact("Edit roof profile", |tx| tx.update(id, Element::Roof(r)))
    }

    /// How a view parallel to an extrusion's plane maps to the profile: the offset along the view of the plane's
    /// origin, whether the view looks the same way (1) or from behind (-1), and the profile's zero height.
    fn extrusion_view(&self, r: &Roof, x: &RoofExtrusion, view: Id) -> Result<(f64, f64, f64), String> {
        let f = self.elevation_frame(view).ok_or("Edit Profile works in an elevation or section view.")?;
        let s = x.right[0] * f.right[0] + x.right[1] * f.right[1];
        if s.abs() < 0.999 {
            return Err("Open an elevation or section parallel to the roof's profile to edit it.".into());
        }
        let shift = (x.origin.x - f.origin[0]) * f.right[0] + (x.origin.y - f.origin[1]) * f.right[1];
        let z0 = self.level(r.level).map_or(0.0, |l| l.elevation_mm) + r.base_offset_mm;
        Ok((shift, s.signum(), z0))
    }
}

/// A profile curve (`x` along the plane, `y` above the reference) in a view's terms.
fn to_view(c: &Curve, shift: f64, s: f64, z0: f64) -> Curve {
    use crate::edit::Xform;
    let c = if s < 0.0 { c.transform(Xform::Mirror { ax: 0.0, ay: 0.0, bx: 0.0, by: 1.0 }) } else { c.clone() };
    c.transform(Xform::Move { dx: shift, dy: z0 })
}

fn from_view(c: &Curve, shift: f64, s: f64, z0: f64) -> Curve {
    use crate::edit::Xform;
    let c = c.transform(Xform::Move { dx: -shift, dy: -z0 });
    if s < 0.0 { c.transform(Xform::Mirror { ax: 0.0, ay: 0.0, bx: 0.0, by: 1.0 }) } else { c }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gable_profile_extrudes_into_two_planes_over_the_building() {
        let mut d = Document::new_project();
        let (lv, wt) = (d.levels()[0].0, d.wall_types()[0].0);
        let c = [Point::new(0.0, 0.0), Point::new(8000.0, 0.0), Point::new(8000.0, 6000.0), Point::new(0.0, 6000.0)];
        for i in 0..4 {
            d.add_wall(wt, lv, c[i], c[(i + 1) % 4], 2700.0).unwrap();
        }
        // the south elevation looks north, across x
        let south = d.views().into_iter().find(|(_, v)| v.name == "South").map(|(id, _)| id).unwrap();
        let f = d.elevation_frame(south).unwrap();
        let u = |x: f64| (x - f.origin[0]) * f.right[0];
        let (a, b, top) = (Point::new(u(-500.0), 2700.0), Point::new(u(4000.0), 4500.0), Point::new(u(8500.0), 2700.0));
        let rt = d.roof_types()[0].0;
        let id = d.add_roof_extrusion(rt, lv, 0.0, south, &[Curve::line(a, b), Curve::line(b, top)], None).unwrap();
        let r = d.roof(id).unwrap().clone();
        let g = d.roof_geometry(&r).unwrap();
        assert_eq!(g.faces.len(), 2);
        assert!((g.top_z - 4500.0).abs() < 1e-6 && (g.base_z - 2700.0).abs() < 1e-6);
        assert_eq!(g.ridges.len(), 1);
        // it covers the building front to back
        let ys: Vec<f64> = g.regions[0].outer.iter().map(|p| p.y).collect();
        assert!(ys.iter().cloned().fold(f64::INFINITY, f64::min) <= 0.0 + 1.0 && ys.iter().cloned().fold(f64::NEG_INFINITY, f64::max) >= 6000.0 - 1.0, "{ys:?}");
        assert!(crate::mesh::roof_mesh(&d, &r).is_some());
        // the profile round-trips through the view it was drawn in
        let sk = d.roof_extrusion_sketch(id, south).unwrap();
        assert!((sk[0].start().x - a.x).abs() < 1e-6 && (sk[0].start().y - a.y).abs() < 1e-6);
        let lower = [Curve::line(a, Point::new(b.x, 4000.0)), Curve::line(Point::new(b.x, 4000.0), top)];
        d.set_roof_extrusion_sketch(id, south, &lower).unwrap();
        let g = d.roof_geometry(d.roof(id).unwrap()).unwrap();
        assert!((g.top_z - 4000.0).abs() < 1e-6);
        // the level carries it
        d.patch_roof(id, &serde_json::json!({ "base_offset_mm": 300.0 })).unwrap();
        assert!((d.roof_geometry(d.roof(id).unwrap()).unwrap().top_z - 4300.0).abs() < 1e-6);
        // a closed profile is refused
        let sq = [Point::new(0.0, 3000.0), Point::new(1000.0, 3000.0), Point::new(1000.0, 4000.0)];
        let closed: Vec<Curve> = (0..3).map(|i| Curve::line(sq[i], sq[(i + 1) % 3])).collect();
        assert!(d.add_roof_extrusion(rt, lv, 0.0, south, &closed, None).is_err());
        // moving it moves its plane
        d.transform_elements(&[id], crate::edit::Xform::Move { dx: 1000.0, dy: 0.0 }, Default::default()).unwrap();
        let RoofShape::Extrusion(x) = &d.roof(id).unwrap().shape else { panic!() };
        assert!((x.origin.x - f.origin[0] - 1000.0).abs() < 1e-6);
    }
}
