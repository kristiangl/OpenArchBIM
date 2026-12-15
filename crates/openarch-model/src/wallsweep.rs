//! Wall sweeps and reveals that belong to a wall type (Edit Structure > Sweeps and Reveals): a profile run along one
//! face of every wall of the type at a height measured from its base or its top. A sweep adds to the wall (a skirting,
//! a cornice, a render band, a brick sill course, a capping); a reveal cuts into it (a render joint, a shadow line).
//!
//! The profile is a Profiles family type, or a plain rectangle of `size_mm` when none is chosen. It is drawn in its own
//! frame: x out from the wall face (into the wall for a reveal), y up from the sweep's height, the origin on the face.
//! Flip turns it upside down.
//!
//! A sweep runs the length of its face as the joined wall outline has it, so where two walls of the same type meet at
//! a corner the sweeps meet on the mitre. Doors and windows cut it where it is cuttable, so a skirting stops at a door.
//! It is drawn in 3D, cut in sections and seen in elevations. A reveal takes its groove out of the wall's layers
//! between its heights, so plans cut through it, sections and 3D show it.
//!
//! Sweeps on curved walls, and sweeps placed on single walls (Wall: Sweep in the Architecture tab), are still to come;
//! the definition here is what they will place.

use serde::{Deserialize, Serialize};

use crate::doc::Document;
use crate::element::{Element, Id, Wall};
use crate::geom::Point;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SweepKind {
    #[default]
    Sweep,
    Reveal,
}

/// What the sweep's distance is measured from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SweepFrom {
    #[default]
    Base,
    Top,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SweepSide {
    #[default]
    Exterior,
    Interior,
}

/// One sweep or reveal of a wall type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WallSweepDef {
    #[serde(default)]
    pub kind: SweepKind,
    /// A type of a Profiles family. `None` draws a rectangle of `size_mm`.
    #[serde(default)]
    pub profile: Option<Id>,
    /// The rectangle used when there is no profile: how far it stands out from the face (how deep a reveal cuts in),
    /// and how tall it is.
    #[serde(default = "default_size")]
    pub size_mm: [f64; 2],
    /// A sweep's material. `None` takes the material of the wall's layer on that face. A reveal has none.
    #[serde(default)]
    pub material: Option<String>,
    /// From the wall's base or top to the profile's origin.
    #[serde(default)]
    pub distance_mm: f64,
    #[serde(default)]
    pub from: SweepFrom,
    #[serde(default)]
    pub side: SweepSide,
    /// Moves the profile out from the face (negative into the wall).
    #[serde(default)]
    pub offset_mm: f64,
    /// Upside down.
    #[serde(default)]
    pub flip: bool,
    /// How far it stops short of the wall's ends.
    #[serde(default)]
    pub setback_mm: f64,
    /// A sweep cuts the wall where it overlaps it (a sweep let into the face). Kept for that cut.
    #[serde(default)]
    pub cuts_wall: bool,
    /// Doors and windows cut it.
    #[serde(default = "yes")]
    pub cuttable: bool,
}

fn default_size() -> [f64; 2] {
    [20.0, 100.0]
}

fn yes() -> bool {
    true
}

impl Default for WallSweepDef {
    fn default() -> Self {
        WallSweepDef { kind: SweepKind::Sweep, profile: None, size_mm: default_size(), material: None, distance_mm: 0.0, from: SweepFrom::Base, side: SweepSide::Exterior, offset_mm: 0.0, flip: false, setback_mm: 0.0, cuts_wall: false, cuttable: true }
    }
}

impl WallSweepDef {
    pub fn check(&self) -> Result<(), String> {
        let nums = [self.size_mm[0], self.size_mm[1], self.distance_mm, self.offset_mm, self.setback_mm];
        if !nums.iter().all(|v| v.is_finite()) {
            return Err("a sweep's sizes and distances must be numbers".into());
        }
        if self.profile.is_none() && (self.size_mm[0] < 1.0 || self.size_mm[1] < 1.0) {
            return Err("a sweep or reveal is at least 1 mm each way".into());
        }
        if self.setback_mm < 0.0 {
            return Err("a sweep's setback cannot be negative".into());
        }
        Ok(())
    }
}

/// One straight stretch of a sweep or reveal, between the wall's ends or the openings that cut it.
#[derive(Debug, Clone, PartialEq)]
pub struct SweepPiece {
    pub wall: Id,
    /// Which of the type's sweeps it is.
    pub index: usize,
    pub kind: SweepKind,
    pub material: Option<String>,
    /// Each ring of the profile: its corners where the piece starts and where it ends (x, y, z mm).
    pub rings: Vec<(Vec<[f64; 3]>, Vec<[f64; 3]>)>,
    /// The rings in the profile's own frame, for the end caps.
    pub profile: Vec<Vec<Point>>,
    /// Along the wall, and out from the face.
    pub dir: Point,
    pub out: Point,
}

pub(crate) fn cross_at_pub(p: Point, d: Point, a: Point, b: Point) -> Option<f64> {
    cross_at(p, d, a, b)
}

/// Where the line `p + d t` crosses the line through `a` and `b`, as `t`; `None` when they run parallel.
fn cross_at(p: Point, d: Point, a: Point, b: Point) -> Option<f64> {
    let e = Point::new(b.x - a.x, b.y - a.y);
    let den = d.x * e.y - d.y * e.x;
    if den.abs() < 1e-9 {
        return None;
    }
    Some(((a.x - p.x) * e.y - (a.y - p.y) * e.x) / den)
}

impl Document {
    /// The closed plan lines of a Profiles family type, solved with its type's values, in the profile's frame.
    pub fn profile_type_rings(&self, type_id: Id) -> Result<Vec<Vec<Point>>, String> {
        use crate::family::ParamValue;
        use openarch_params::{EvalError, Value};
        let t = self.family_type(type_id).ok_or("unknown profile type")?;
        let fam = self.family(t.family).ok_or("the profile type has no family")?;
        if fam.category != crate::family::FamilyCategory::Profiles {
            return Err(format!("{} is not a profile", fam.name));
        }
        let mut env = |name: &str| -> Result<Value, EvalError> {
            match self.type_param(t, name) {
                Some(ParamValue::Number(x)) => Ok(Value::Num(x)),
                Some(ParamValue::Bool(b)) => Ok(Value::Bool(b)),
                Some(ParamValue::Text(s)) => Ok(Value::Text(s)),
                None => Err(EvalError::UnknownName(name.to_string())),
            }
        };
        let solved = self.solve_family_body(&fam.name, &fam.body, &mut env, &mut vec![])?;
        let rings: Vec<Vec<Point>> = solved.syms.iter().filter(|s| s.view == crate::famgeom::SymView::Plan && s.closed && s.vis.present && s.points.len() >= 3).map(|s| s.points.clone()).collect();
        if rings.is_empty() {
            return Err(format!("the profile '{}' has no closed lines in plan", fam.name));
        }
        Ok(rings)
    }

    /// A sweep's profile in its own frame (x out from the face, y up), flipped when it is.
    pub fn sweep_profile(&self, def: &WallSweepDef) -> Vec<Vec<Point>> {
        let rings = match def.profile.map(|p| self.profile_type_rings(p)) {
            Some(Ok(r)) => r,
            _ => {
                let [w, h] = def.size_mm;
                vec![vec![Point::new(0.0, 0.0), Point::new(w, 0.0), Point::new(w, h), Point::new(0.0, h)]]
            }
        };
        rings
            .into_iter()
            .map(|r| {
                let mut r: Vec<Point> = if def.flip { r.iter().map(|p| Point::new(p.x, -p.y)).collect() } else { r };
                if crate::geom::signed_area(&r) < 0.0 {
                    r.reverse();
                }
                r
            })
            .filter(|r| r.len() >= 3)
            .collect()
    }

    /// The sweeps and reveals of a wall's type.
    pub fn wall_sweep_defs(&self, w: &Wall) -> Vec<WallSweepDef> {
        if self.curtain_of(w).is_some() {
            return vec![];
        }
        self.wall_type(w.wall_type).map(|t| t.sweeps.clone()).unwrap_or_default()
    }

    /// A face of a straight wall as its joined outline has it, and the outline's start and end edges (the mitres at
    /// its corners). Returns the face's start, the direction out from it and along the wall, and the outline's two end edges.
    fn sweep_face(&self, w: &Wall, outline: &[Point; 4], side: SweepSide) -> Option<(Point, Point, Point, (Point, Point), (Point, Point))> {
        let len = w.start.dist(&w.end);
        if len < 1e-6 {
            return None;
        }
        let dir = Point::new((w.end.x - w.start.x) / len, (w.end.y - w.start.y) / len);
        let left = Point::new(-dir.y, dir.x);
        // the exterior is on the left unless the wall is flipped
        let ext_left = !w.flipped;
        let on_left = (side == SweepSide::Exterior) == ext_left;
        let o = outline;
        let (p0, out) = if on_left { (o[3], left) } else { (o[0], Point::new(-left.x, -left.y)) };
        Some((p0, out, dir, (o[0], o[3]), (o[1], o[2])))
    }

    /// Every stretch of every sweep (and reveal) of a wall, as solids in the model.
    pub fn wall_sweep_pieces(&self, id: Id, outline: Option<&[Point; 4]>) -> Vec<SweepPiece> {
        let Some(Element::Wall(w)) = self.get(id) else { return vec![] };
        if w.curve.is_some() {
            return vec![];
        }
        let defs = self.wall_sweep_defs(w);
        if defs.is_empty() {
            return vec![];
        }
        let own;
        let outline = match outline {
            Some(o) => o,
            None => match self.wall_outlines().remove(&id) {
                Some(o) => {
                    own = o;
                    &own
                }
                None => return vec![],
            },
        };
        let (z0, z1) = self.wall_extent(w);
        let openings = self.wall_openings(id);
        let mut out = vec![];
        for (index, def) in defs.iter().enumerate() {
            let Some((p0, out_dir, dir, e0, e1)) = self.sweep_face(w, outline, def.side) else { continue };
            let profile = self.sweep_profile(def);
            if profile.is_empty() {
                continue;
            }
            let at = match def.from {
                SweepFrom::Base => z0 + def.distance_mm,
                SweepFrom::Top => z1 - def.distance_mm,
            };
            // a reveal's profile goes into the wall
            let sgn = if def.kind == SweepKind::Reveal { -1.0 } else { 1.0 };
            let (ylo, yhi) = profile.iter().flatten().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p.y), b.max(p.y)));
            // where each profile corner's line along the wall meets the outline's ends
            let line = |x: f64| Point::new(p0.x + out_dir.x * sgn * (x + def.offset_mm), p0.y + out_dir.y * sgn * (x + def.offset_mm));
            let ends = |x: f64| {
                let p = line(x);
                let s0 = cross_at(p, dir, e0.0, e0.1).unwrap_or(0.0);
                let s1 = cross_at(p, dir, e1.0, e1.1).unwrap_or(w.start.dist(&w.end));
                (s0 + def.setback_mm, s1 - def.setback_mm)
            };
            // the face's own measure along the wall starts at p0; openings are measured from the wall's start
            let k0 = (p0.x - w.start.x) * dir.x + (p0.y - w.start.y) * dir.y;
            let mut cuts: Vec<(f64, f64)> = if def.cuttable {
                openings.iter().filter(|o| o.z0 < at + yhi - 1e-6 && o.z1 > at + ylo + 1e-6).map(|o| (o.u0 - k0, o.u1 - k0)).collect()
            } else {
                vec![]
            };
            cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
            // stretches between the cuts: None at an end means the mitred wall end
            let mut spans: Vec<(Option<f64>, Option<f64>)> = vec![];
            let mut from: Option<f64> = None;
            for (a, b) in cuts {
                spans.push((from, Some(a)));
                from = Some(b);
            }
            spans.push((from, None));
            let material = match def.kind {
                SweepKind::Reveal => None,
                SweepKind::Sweep => def.material.clone().or_else(|| self.face_material(w, def.side)),
            };
            for (s_a, s_b) in spans {
                let pt = |x: f64, y: f64, s: f64| {
                    let p = line(x);
                    [p.x + dir.x * s, p.y + dir.y * s, at + y]
                };
                let mut rings = vec![];
                let mut ok = true;
                for r in &profile {
                    let mut a = vec![];
                    let mut b = vec![];
                    for p in r {
                        let (m0, m1) = ends(p.x);
                        let (sa, sb) = (s_a.map_or(m0, |s| s.max(m0)), s_b.map_or(m1, |s| s.min(m1)));
                        if sb - sa < 1.0 {
                            ok = false;
                        }
                        a.push(pt(p.x, p.y, sa));
                        b.push(pt(p.x, p.y, sb));
                    }
                    rings.push((a, b));
                }
                if ok {
                    out.push(SweepPiece { wall: id, index, kind: def.kind, material: material.clone(), rings, profile: profile.clone(), dir, out: Point::new(out_dir.x * sgn, out_dir.y * sgn) });
                }
            }
        }
        out
    }

    /// The material of the wall's outermost layer on a face.
    fn face_material(&self, w: &Wall, side: SweepSide) -> Option<String> {
        let t = self.wall_type(w.wall_type)?;
        let l = match side {
            SweepSide::Exterior => t.layers.first(),
            SweepSide::Interior => t.layers.last(),
        };
        l.map(|l| l.material.clone()).filter(|m| !m.is_empty())
    }

    /// A reveal's groove in plan, as a strip along the face from the face in to its depth, for the heights it spans:
    /// (z0, z1, strip). The wall's layers lose the strip between those heights.
    pub(crate) fn wall_reveal_strips(&self, id: Id, w: &Wall) -> Vec<(f64, f64, Vec<Point>)> {
        let defs = self.wall_sweep_defs(w);
        if w.curve.is_some() || !defs.iter().any(|d| d.kind == SweepKind::Reveal) {
            return vec![];
        }
        let Some(outline) = self.wall_outlines().remove(&id) else { return vec![] };
        let (z0, z1) = self.wall_extent(w);
        let mut out = vec![];
        for def in defs.iter().filter(|d| d.kind == SweepKind::Reveal) {
            let Some((p0, out_dir, dir, _, _)) = self.sweep_face(w, &outline, def.side) else { continue };
            let profile = self.sweep_profile(def);
            let (mut xlo, mut xhi, mut ylo, mut yhi) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
            for p in profile.iter().flatten() {
                (xlo, xhi, ylo, yhi) = (xlo.min(p.x), xhi.max(p.x), ylo.min(p.y), yhi.max(p.y));
            }
            if !(xhi > xlo && yhi > ylo) {
                continue;
            }
            let at = match def.from {
                SweepFrom::Base => z0 + def.distance_mm,
                SweepFrom::Top => z1 - def.distance_mm,
            };
            let len = w.start.dist(&w.end) + 1e5;
            // from just outside the face to the reveal's depth into the wall, well past both ends
            let (d0, d1) = (-(xlo + def.offset_mm).min(0.0) - 1.0, xhi + def.offset_mm);
            let q = |s: f64, d: f64| Point::new(p0.x + dir.x * s - out_dir.x * d, p0.y + dir.y * s - out_dir.y * d);
            out.push((at + ylo, at + yhi, vec![q(-len, d0.min(-1.0)), q(len, d0.min(-1.0)), q(len, d1), q(-len, d1)]));
        }
        out
    }

    /// Elevations and sections: each sweep as seen, or for a section's `cut` plane, what the plane cuts. `u` is across
    /// the view and `d` depth into it.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sweep_view_items(&self, id: Id, pieces: &[SweepPiece], u: &dyn Fn(Point) -> f64, d: &dyn Fn(Point) -> f64, near: f64, far: f64, cut: Option<f64>) -> Vec<crate::site::ElevItem> {
        self.sweep_view_items_as(id, pieces, u, d, near, far, cut, "Walls", "Wall Sweeps")
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sweep_view_items_as(&self, id: Id, pieces: &[SweepPiece], u: &dyn Fn(Point) -> f64, d: &dyn Fn(Point) -> f64, near: f64, far: f64, cut: Option<f64>, category: &'static str, subcat: &str) -> Vec<crate::site::ElevItem> {
        use crate::site::ElevItem;
        let mut out = vec![];
        let fill = |m: &Option<String>| m.as_deref().and_then(|m| self.material(m)).map_or([200, 200, 200], |m| m.graphics.shading_color);
        let dd = |p: [f64; 3]| d(Point::new(p[0], p[1]));
        let uu = |p: [f64; 3]| u(Point::new(p[0], p[1]));
        // a reveal seen across the wall: its top and bottom edges along the face
        if cut.is_none() {
            for pc in pieces.iter().filter(|p| p.kind == SweepKind::Reveal) {
                let all: Vec<[f64; 3]> = pc.rings.iter().flat_map(|(a, b)| a.iter().chain(b.iter()).copied()).collect();
                let (dmin, dmax) = all.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(dd(*p)), hi.max(dd(*p))));
                if all.is_empty() || dmax < near || dmin > far {
                    continue;
                }
                let (u0, u1) = all.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(uu(*p)), hi.max(uu(*p))));
                let (z0, z1) = all.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p[2]), hi.max(p[2])));
                if u1 - u0 < 1.0 {
                    continue;
                }
                let lines = vec![[[u0, z0], [u1, z0]], [[u0, z1], [u1, z1]]];
                out.push(ElevItem { id, category, depth: dmin - 0.5, lines, stroke: true, sub: Some(subcat.into()), ..Default::default() });
            }
        }
        for pc in pieces.iter().filter(|p| p.kind == SweepKind::Sweep) {
            if let Some(plane) = cut {
                // where the plane crosses each corner's line: the profile as the plane cuts it
                let mut polys = vec![];
                for (a, b) in &pc.rings {
                    let mut poly = vec![];
                    for (p, q) in a.iter().zip(b) {
                        let (da, db) = (dd(*p), dd(*q));
                        if (da - plane) * (db - plane) > 0.0 || (db - da).abs() < 1e-9 {
                            break;
                        }
                        let t = (plane - da) / (db - da);
                        let x = [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t, p[2] + (q[2] - p[2]) * t];
                        poly.push([uu(x), x[2]]);
                    }
                    if poly.len() == a.len() && poly.len() >= 3 {
                        polys.push(poly);
                    }
                }
                if !polys.is_empty() {
                    out.push(ElevItem { id, category, depth: -1.0 + 0.0045, polys, fill: fill(&pc.material), cut: true, material: pc.material.clone(), sub: Some(subcat.into()), ..Default::default() });
                }
                continue;
            }
            // as seen: what lies between the near and far planes
            let all: Vec<[f64; 3]> = pc.rings.iter().flat_map(|(a, b)| a.iter().chain(b.iter()).copied()).collect();
            let (dmin, dmax) = all.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(dd(*p)), hi.max(dd(*p))));
            if dmax < near || dmin > far {
                continue;
            }
            let along = (pc.dir.x * (u(Point::new(1.0, 0.0)) - u(Point::new(0.0, 0.0))) + pc.dir.y * (u(Point::new(0.0, 1.0)) - u(Point::new(0.0, 0.0)))).abs();
            let mut polys: Vec<Vec<[f64; 2]>> = vec![];
            let mut lines: Vec<[[f64; 2]; 2]> = vec![];
            if along < 0.3 {
                // seen end on: the profile at its nearer end
                for (a, b) in &pc.rings {
                    let near_end = if a.iter().map(|p| dd(*p)).sum::<f64>() <= b.iter().map(|p| dd(*p)).sum::<f64>() { a } else { b };
                    polys.push(near_end.iter().map(|p| [uu(*p), p[2]]).collect());
                }
            } else {
                // seen along: its outline, with a line along each corner of the profile that faces the view
                let pts: Vec<[f64; 2]> = all.iter().map(|p| [uu(*p), p[2]]).collect();
                polys.push(crate::site::convex_hull_2d(pts));
                for (a, b) in &pc.rings {
                    for (p, q) in a.iter().zip(b) {
                        lines.push([[uu(*p), p[2]], [uu(*q), q[2]]]);
                    }
                }
            }
            out.push(ElevItem { id, category, depth: dmin - 0.5, polys, lines, fill: fill(&pc.material), stroke: true, material: pc.material.clone(), sub: Some(subcat.into()), ..Default::default() });
        }
        out
    }
}

/// A sweep piece as triangles for the 3D view (see mesh.rs).
/// Where a plan's cut plane at height `z` passes through a sweep: one quad along the piece for each stretch of the
/// profile the plane crosses.
pub fn sweep_plan_cut(pc: &SweepPiece, z: f64) -> Vec<Vec<Point>> {
    let mut out = vec![];
    if pc.kind != SweepKind::Sweep {
        return out;
    }
    for (a, b) in &pc.rings {
        let n = a.len();
        let mut hits: Vec<(f64, Point, Point)> = vec![];
        for i in 0..n {
            let j = (i + 1) % n;
            let (z0, z1) = (a[i][2], a[j][2]);
            if (z0 - z).signum() == (z1 - z).signum() || (z1 - z0).abs() < 1e-9 {
                continue;
            }
            let t = (z - z0) / (z1 - z0);
            let at = |r: &Vec<[f64; 3]>| Point::new(r[i][0] + (r[j][0] - r[i][0]) * t, r[i][1] + (r[j][1] - r[i][1]) * t);
            let (pa, pb) = (at(a), at(b));
            hits.push((pa.x * pc.out.x + pa.y * pc.out.y, pa, pb));
        }
        hits.sort_by(|x, y| x.0.total_cmp(&y.0));
        for pair in hits.chunks_exact(2) {
            let quad = vec![pair[0].1, pair[1].1, pair[1].2, pair[0].2];
            if crate::geom::signed_area(&quad).abs() > 1.0 {
                out.push(quad);
            }
        }
    }
    out
}

pub fn sweep_mesh(pc: &SweepPiece) -> Vec<f32> {
    let mut out = vec![];
    let back = [-pc.dir.x, -pc.dir.y, 0.0];
    let fwd = [pc.dir.x, pc.dir.y, 0.0];
    for ((a, b), prof) in pc.rings.iter().zip(&pc.profile) {
        let n = a.len();
        // the sides: each edge of the profile run along the piece, facing out of the profile
        let cx = prof.iter().map(|p| p.x).sum::<f64>() / n as f64;
        let cy = prof.iter().map(|p| p.y).sum::<f64>() / n as f64;
        for i in 0..n {
            let j = (i + 1) % n;
            let (pi, pj) = (prof[i], prof[j]);
            // the edge's outward normal in the profile's frame, then in the model
            let (ex, ey) = (pj.x - pi.x, pj.y - pi.y);
            let mut nx = ey;
            let mut ny = -ex;
            let (mx, my) = ((pi.x + pj.x) / 2.0 - cx, (pi.y + pj.y) / 2.0 - cy);
            if nx * mx + ny * my < 0.0 {
                nx = -nx;
                ny = -ny;
            }
            let l = nx.hypot(ny).max(1e-12);
            let nm = [pc.out.x * nx / l, pc.out.y * nx / l, ny / l];
            crate::mesh::tri_facing_pub(&mut out, a[i], a[j], b[j], nm);
            crate::mesh::tri_facing_pub(&mut out, a[i], b[j], b[i], nm);
        }
        // the ends
        if let Some(tris) = crate::geom::triangulate(prof) {
            for t in tris {
                crate::mesh::tri_facing_pub(&mut out, a[t[0]], a[t[1]], a[t[2]], back);
                crate::mesh::tri_facing_pub(&mut out, b[t[0]], b[t[1]], b[t[2]], fwd);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 6 m wall along +x of a 200 mm generic type with a 100 mm skirting inside and a reveal outside.
    fn wall_with_sweeps() -> (Document, Id, Id) {
        let mut d = Document::new_project();
        let level = d.levels()[0].0;
        let wt = d.wall_types()[0].0;
        let mut t = d.wall_type(wt).unwrap().clone();
        t.sweeps = vec![
            WallSweepDef { side: SweepSide::Interior, size_mm: [18.0, 90.0], ..WallSweepDef::default() },
            WallSweepDef { kind: SweepKind::Reveal, side: SweepSide::Exterior, size_mm: [10.0, 20.0], distance_mm: 1200.0, ..WallSweepDef::default() },
        ];
        d.transact("t", |tx| tx.update(wt, Element::WallType(t))).unwrap();
        let w = d.add_wall(wt, level, Point::new(0.0, 0.0), Point::new(6000.0, 0.0), 2700.0).unwrap();
        (d, w, wt)
    }

    #[test]
    fn a_skirting_runs_along_the_interior_face_at_the_base() {
        let (d, w, wt) = wall_with_sweeps();
        let pieces: Vec<SweepPiece> = d.wall_sweep_pieces(w, None).into_iter().filter(|p| p.kind == SweepKind::Sweep).collect();
        assert_eq!(pieces.len(), 1);
        let p = &pieces[0];
        let (a, b) = &p.rings[0];
        // the exterior is on the left (+y), so the interior face is at y = -half the thickness, the skirting below it
        let half = d.wall_type(wt).unwrap().thickness_mm() / 2.0;
        let ys: Vec<f64> = a.iter().map(|q| q[1]).collect();
        assert!(ys.iter().all(|y| (*y + half).abs() < 1e-6 || (*y + half + 18.0).abs() < 1e-6), "{ys:?}");
        let zs: Vec<f64> = a.iter().map(|q| q[2]).collect();
        assert!(zs.iter().all(|z| z.abs() < 1e-6 || (*z - 90.0).abs() < 1e-6));
        assert!((b[0][0] - a[0][0] - 6000.0).abs() < 1.0);
        assert!(!sweep_mesh(p).is_empty());
    }

    #[test]
    fn a_door_stops_the_skirting() {
        let (mut d, w, _) = wall_with_sweeps();
        let door = d.family_types().into_iter().find(|(_, t)| d.family(t.family).is_some_and(|f| f.category == crate::family::FamilyCategory::Doors)).unwrap().0;
        d.place_on_wall(door, w, Point::new(3000.0, 0.0)).unwrap();
        let n = d.wall_sweep_pieces(w, None).into_iter().filter(|p| p.kind == SweepKind::Sweep).count();
        assert_eq!(n, 2, "the skirting is cut in two by the door");
    }

    #[test]
    fn sections_cut_the_sweep_and_elevations_see_it() {
        let (mut d, w, _) = wall_with_sweeps();
        let level = d.levels()[0].0;
        let s = d.add_section(level, Point::new(3000.0, -2000.0), Point::new(3000.0, 2000.0), false).unwrap();
        let sv = d.section(s).unwrap().view.unwrap();
        let data = d.elevation_data(sv).unwrap();
        let cut: Vec<_> = data.items.iter().filter(|i| i.id == w && i.cut && i.sub.as_deref() == Some("Wall Sweeps")).collect();
        assert_eq!(cut.len(), 1, "the skirting is cut");
        let poly = &cut[0].polys[0];
        let (zlo, zhi) = poly.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p[1]), b.max(p[1])));
        assert!((zlo - 0.0).abs() < 1e-6 && (zhi - 90.0).abs() < 1e-6);
        // the reveal notches the wall's cut layers
        let notched = data.items.iter().filter(|i| i.id == w && i.cut && i.category == "Walls" && i.holes.iter().any(|h| h.iter().all(|p| p[1] >= 1200.0 - 1e-6 && p[1] <= 1220.0 + 1e-6))).count();
        assert!(notched >= 1, "the reveal is notched out of the cut wall");
    }

    #[test]
    fn a_reveal_cuts_the_wall_layers_between_its_heights() {
        let (d, w, _) = wall_with_sweeps();
        let Some(Element::Wall(wall)) = d.get(w) else { panic!() };
        let strips = d.wall_reveal_strips(w, wall);
        assert_eq!(strips.len(), 1);
        assert_eq!((strips[0].0, strips[0].1), (1200.0, 1220.0));
        let wl = d.wall_layer_geometry().remove(&w).unwrap();
        let area = |z: f64| d.wall_plan_layers(w, &wl, Some(z)).iter().flat_map(|l| l.shapes.iter()).filter_map(|s| s.first()).map(|r| crate::geom::signed_area(r).abs()).sum::<f64>();
        let (plain, groove) = (area(1000.0), area(1210.0));
        assert!((plain - groove - 6000.0 * 10.0).abs() < 1.0, "{plain} {groove}");
    }

    #[test]
    fn a_plan_cut_through_a_sweep_shows_it_along_the_wall() {
        let (d, w, _) = wall_with_sweeps();
        let Some(Element::Wall(_)) = d.get(w) else { panic!() };
        let pieces = d.wall_sweep_pieces(w, d.wall_outlines().get(&w));
        // the skirting stops at 90 mm, so a cut at 1200 mm misses it and one at 45 mm passes through it
        assert!(pieces.iter().all(|p| sweep_plan_cut(p, 1200.0).is_empty()));
        let cut: Vec<_> = pieces.iter().flat_map(|p| sweep_plan_cut(p, 45.0)).collect();
        assert!(!cut.is_empty());
        let area: f64 = cut.iter().map(|q| crate::geom::signed_area(q).abs()).sum();
        assert!(area > 1000.0, "{area}");
    }

    #[test]
    fn wall_types_without_sweeps_load_as_before() {
        let t: crate::element::WallType = serde_json::from_str(r#"{"name":"W","layers":[]}"#).unwrap();
        assert!(t.sweeps.is_empty());
    }
}
