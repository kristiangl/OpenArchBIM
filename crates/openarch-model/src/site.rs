//! Where the project sits and how it is looked at from the side: the project base point and
//! survey point, level datums and display elevations, elevation markers and elevation views
//! (Manage > Location, Level, View > Elevation).
//!
//! Heights are stored from the internal origin. What the person sees for a level is measured from
//! the datum the level names (`ElevationBase`): the project base point or the survey point, as in
//! a standard level type. Moving the base point up therefore changes every level's displayed elevation
//! and no geometry.

use serde::{Deserialize, Serialize};

use crate::doc::{apply_patch, Document};
use crate::element::*;
use crate::family::FamilyCategory;
use crate::geom::Point;
use crate::view::*;

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct P3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// The base point, survey point and shared site origin of a project. One per project; its presence
/// also marks that the default Site plan and elevations have been made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectLocation {
    /// Project Base Point, in internal coordinates (mm). The default is the internal origin.
    #[serde(default)]
    pub base: P3,
    /// Angle between project north and true north, degrees (counter-clockwise positive).
    #[serde(default)]
    pub angle_true_north_deg: f64,
    #[serde(default)]
    pub base_pinned: bool,
    /// Survey Point, in internal coordinates.
    #[serde(default)]
    pub survey: P3,
    /// A clipped survey point travels with the shared site origin.
    #[serde(default = "yes_")]
    pub survey_clipped: bool,
    #[serde(default)]
    pub survey_pinned: bool,
    /// Shared Site Origin, in internal coordinates: the zero of shared coordinates.
    #[serde(default)]
    pub shared_origin: P3,
    #[serde(default)]
    pub site_name: String,
    #[serde(default)]
    pub latitude_deg: Option<f64>,
    #[serde(default)]
    pub longitude_deg: Option<f64>,
    /// Hours from UTC (Perth +8); none: the nearest hour to the longitude's solar time (sun.rs).
    #[serde(default)]
    pub time_zone_hours: Option<f64>,
    /// When clocks go forward an hour (sun.rs).
    #[serde(default)]
    pub daylight_saving: crate::sun::DstRule,
}

fn yes_() -> bool {
    true
}

impl Default for ProjectLocation {
    fn default() -> Self {
        ProjectLocation {
            base: P3::default(),
            angle_true_north_deg: 0.0,
            base_pinned: false,
            survey: P3::default(),
            survey_clipped: true,
            survey_pinned: false,
            shared_origin: P3::default(),
            site_name: String::new(),
            latitude_deg: None,
            longitude_deg: None,
            time_zone_hours: None,
            daylight_saving: crate::sun::DstRule::None,
        }
    }
}

/// Which of the two points an edit is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SitePoint {
    Base,
    Survey,
}

/// The direction each pointer of an elevation marker looks, in degrees from east when the marker
/// is not rotated: slot 0 looks south (the North elevation, seen from the north), 1 north (South),
/// 2 west (East), 3 east (West).
pub const SLOT_LOOK_DEG: [f64; 4] = [270.0, 90.0, 180.0, 0.0];
pub const SLOT_NAMES: [&str; 4] = ["North", "South", "East", "West"];

/// An elevation marker in plan: where it stands, how it is turned, and the views of its four
/// pointers. Each view it makes stores its own crop and depth.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ElevationMarker {
    /// The level whose plan it was placed in.
    pub level: Id,
    pub position: Point,
    #[serde(default)]
    pub rotation_deg: f64,
    #[serde(default)]
    pub slots: [Option<Id>; 4],
    #[serde(default)]
    pub pinned: bool,
    /// The annotation family it is drawn with. `None` uses the first elevation marker family.
    #[serde(default)]
    pub family: Option<Id>,
}

impl ElevationMarker {
    /// Unit vector the view in `slot` looks along.
    pub fn look(&self, slot: usize) -> Point {
        let a = (self.rotation_deg + SLOT_LOOK_DEG[slot % 4]).to_radians();
        Point::new(a.cos(), a.sin())
    }

    /// Unit vector pointing to the right on screen of the view in `slot`.
    pub fn right(&self, slot: usize) -> Point {
        let d = self.look(slot);
        Point::new(d.y, -d.x)
    }

    /// The name views of this marker get when it is not a default one ("Elevation 1 - a").
    pub fn view_letter(slot: usize) -> char {
        (b'a' + slot as u8) as char
    }
}

/// The frame of an elevation view: where it looks from, which way, and how far it reaches.
#[derive(Debug, Clone, Serialize)]
pub struct ElevFrame {
    pub origin: [f64; 2],
    pub look: [f64; 2],
    pub right: [f64; 2],
    pub left_mm: f64,
    pub right_mm: f64,
    pub depth_mm: f64,
    pub z_min: f64,
    pub z_max: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct LevelLine {
    pub id: Id,
    pub name: String,
    /// From the internal origin.
    pub z: f64,
    /// What the person sees (from the level's datum).
    pub elev: f64,
    pub bubbles: [bool; 2],
    /// Each end's elbow: the head's height above the line on paper, mm.
    pub head_offsets: [Option<f64>; 2],
    pub pinned: bool,
    pub story: bool,
    /// Where the line starts and ends across the view (mm along the view's right axis), when the
    /// level has its own extent; otherwise the view's width.
    pub u0: f64,
    pub u1: f64,
    pub custom_extent: bool,
    /// Which end of the stored extent (0 or 1) is at the left of this view.
    pub end_left: usize,
    /// The ends locked to each stored end of the extent (the alignment pin).
    pub locks: crate::datum::EndLocks,
    /// The head drawn at each end that shows one, with its labels worked out.
    pub head: Option<crate::annotation::DrawnHead>,
    /// The line as its level type says: width on paper (mm), colour, and pattern name ("Solid" for none).
    pub line_width_mm: f64,
    pub line_color: [u8; 3],
    pub line_pattern: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ElevItem {
    pub id: Id,
    pub category: &'static str,
    /// Distance in front of which nothing else is nearer: the painter's order.
    pub depth: f64,
    pub polys: Vec<Vec<[f64; 2]>>,
    pub lines: Vec<[[f64; 2]; 2]>,
    pub fill: [u8; 3],
    /// Whether the outline is drawn. A wall seen end on at a corner is filled only, so the corner
    /// reads as one continuous face.
    #[serde(default = "yes_stroke")]
    pub stroke: bool,
    /// Cut by a section plane: drawn over everything else, with the material's cut pattern.
    pub cut: bool,
    /// The material: its cut pattern fills a cut item, its surface pattern (brick courses) a face seen in projection.
    pub material: Option<String>,
    /// Openings in a cut item (doors and windows the plane passes through).
    pub holes: Vec<Vec<[f64; 2]>>,
    /// How strongly it is drawn: 1 in full, less as depth cueing fades it toward the background.
    pub fade: f64,
    /// The part of a curtain wall it is (a panel or mullion), by its part id; `id` is the wall.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<Id>,
    /// The subcategory a family's piece or line is drawn in (a door's Elevation Swing, dashed), for its style.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sub: Option<String>,
    /// How a model surface pattern lies on the face, as 3D views and the material's texture lay it: from the
    /// pattern's own frame (s along the face from the project origin, t up it) to the view, u = a s + c t + e and
    /// z = b s + d t + f, as [a, b, c, d, e, f]. None for a face the pattern lies square to the view on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pattern_map: Option<[f64; 6]>,
}

impl Default for ElevItem {
    fn default() -> Self {
        ElevItem { id: 0, category: "", depth: 0.0, polys: vec![], lines: vec![], fill: [200, 200, 200], stroke: true, cut: false, material: None, holes: vec![], fade: 1.0, part: None, sub: None, pattern_map: None }
    }
}

/// Depth cueing as a view asks for it (Show Depth): where the fade starts and ends, as fractions of the view depth
/// from the cut plane (or the elevation's own plane), and how faint things get at the end (Fade Limit).
#[derive(Debug, Clone, Copy)]
struct Cue {
    start: f64,
    end: f64,
    limit: f64,
    /// The depth the fractions measure, from the plane the view starts at.
    depth: f64,
}

impl Cue {
    /// How strongly to draw something `z` beyond the front plane, when the view reaches `span` beyond it.
    fn fade(&self, z: f64, span: f64) -> f64 {
        let f = if span > 1e-9 { z / span } else { 0.0 };
        let t = if self.end - self.start > 1e-9 { ((f - self.start) / (self.end - self.start)).clamp(0.0, 1.0) } else if f >= self.start { 1.0 } else { 0.0 };
        1.0 - t * (1.0 - self.limit)
    }
}

/// A jogged section draws each run from its own plane, so an element seen from two runs comes in two pieces that
/// meet where the line jogs. The same rectangle at the same depth either side of a jog is put back together, so
/// only the fold line marks the jog.
fn merge_at_seams(items: Vec<ElevItem>, seams: &[f64]) -> Vec<ElevItem> {
    if seams.is_empty() {
        return items;
    }
    // [u0, u1, z0, z1] of an item that is one upright rectangle
    let rect = |it: &ElevItem| -> Option<[f64; 4]> {
        if it.cut || it.polys.len() != 1 || !it.lines.is_empty() || !it.holes.is_empty() || it.polys[0].len() != 4 {
            return None;
        }
        let p = &it.polys[0];
        let (u0, u1) = (p.iter().map(|q| q[0]).fold(f64::INFINITY, f64::min), p.iter().map(|q| q[0]).fold(f64::NEG_INFINITY, f64::max));
        let (z0, z1) = (p.iter().map(|q| q[1]).fold(f64::INFINITY, f64::min), p.iter().map(|q| q[1]).fold(f64::NEG_INFINITY, f64::max));
        let corner = |q: &[f64; 2]| ((q[0] - u0).abs() < 1e-6 || (q[0] - u1).abs() < 1e-6) && ((q[1] - z0).abs() < 1e-6 || (q[1] - z1).abs() < 1e-6);
        p.iter().all(corner).then_some([u0, u1, z0, z1])
    };
    let mut items = items;
    let mut keep = vec![true; items.len()];
    let mut groups: std::collections::BTreeMap<(Id, Option<Id>, u64, u64, u64), Vec<(usize, [f64; 4])>> = Default::default();
    for (k, it) in items.iter().enumerate() {
        if let Some(r) = rect(it) {
            groups.entry((it.id, it.part, it.depth.to_bits(), r[2].to_bits(), r[3].to_bits())).or_default().push((k, r));
        }
    }
    for mut g in groups.into_values() {
        g.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
        let (mut cur, mut cr) = g[0];
        for &(n, nr) in &g[1..] {
            let (a, b) = (&items[cur], &items[n]);
            let alike = a.fill == b.fill && a.stroke == b.stroke && a.category == b.category && (a.fade - b.fade).abs() < 1e-6;
            if alike && (cr[1] - nr[0]).abs() < 1e-6 && seams.iter().any(|s| (s - nr[0]).abs() < 1e-6) {
                cr[1] = nr[1];
                items[cur].polys = vec![vec![[cr[0], cr[2]], [cr[1], cr[2]], [cr[1], cr[3]], [cr[0], cr[3]]]];
                keep[n] = false;
            } else {
                (cur, cr) = (n, nr);
            }
        }
    }
    items.into_iter().zip(keep).filter_map(|(it, k)| k.then_some(it)).collect()
}

#[allow(dead_code)]
fn yes_stroke() -> bool {
    true
}

/// Convex hull of 2D points (monotone chain), counter-clockwise.
pub fn convex_hull_2d(mut pts: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    pts.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal).then(a[1].partial_cmp(&b[1]).unwrap_or(std::cmp::Ordering::Equal)));
    pts.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9);
    if pts.len() < 3 {
        return pts;
    }
    let cross = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let mut h: Vec<[f64; 2]> = Vec::new();
    for &p in &pts {
        while h.len() >= 2 && cross(h[h.len() - 2], h[h.len() - 1], p) <= 0.0 {
            h.pop();
        }
        h.push(p);
    }
    let lower = h.len() + 1;
    for &p in pts.iter().rev().skip(1) {
        while h.len() >= lower && cross(h[h.len() - 2], h[h.len() - 1], p) <= 0.0 {
            h.pop();
        }
        h.push(p);
    }
    h.pop();
    h
}

/// A line in an elevation that a temporary dimension can measure from or to: a wall face, the edge of an
/// opening, a sill, a floor edge. It names the line on its element (`key`), so a dimension pinned to it
/// follows the element when it moves.
#[derive(Debug, Clone, Serialize)]
pub struct ElevRef {
    pub id: Id,
    /// Stable name of the line on its element ("w:-45" a wall boundary 45 mm right of its location line, "o:410" an
    /// opening edge, "top", "bottom", "sill", "head", "end:min").
    pub key: String,
    /// What it is called: Face, Core face, Core centre, Centreline, Wall end, Opening edge, Centre, Reveal, Frame edge,
    /// Top, Bottom, Sill, Head, Edge.
    pub label: String,
    /// A line at one place along the view (u), up and down; otherwise one at a height (z).
    pub vertical: bool,
    pub pos: f64,
    /// How far it runs: heights for a vertical line, places across the view for a horizontal one.
    pub lo: f64,
    pub hi: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ElevationData {
    pub view_id: Id,
    pub name: String,
    pub frame: ElevFrame,
    /// The view scale denominator (1:100 is 100): annotation is drawn at its paper size at this scale.
    pub scale: f64,
    pub levels: Vec<LevelLine>,
    pub grids: Vec<GridLine>,
    pub items: Vec<ElevItem>,
    /// Reference lines for temporary dimensions.
    pub refs: Vec<ElevRef>,
    /// How the view is drawn (from its settings or its template).
    pub visual_style: VisualStyle,
    /// Where a jogged section's line jogs (across the view, mm): the view draws a fold line there.
    pub folds: Vec<f64>,
    /// The curtain walls seen, with their grids.
    pub curtains: Vec<CurtainFace>,
}

/// A curtain wall seen in an elevation or section: how its length maps onto the view and its grid lines, for picking
/// the lines and for the Curtain Grid tool.
#[derive(Debug, Clone, Serialize)]
pub struct CurtainFace {
    pub wall: Id,
    /// Along the wall from its start, and the view's `u` there, at each point of its path.
    pub stops: Vec<[f64; 2]>,
    pub z0: f64,
    pub z1: f64,
    pub lines: Vec<CurtainGridLine>,
    /// Its mullions, each a run over segments `s0..s1` of its line, with the crossings at its ends and along it.
    pub mullions: Vec<CurtainMullion>,
}

/// A run of mullion in the view, by its part id, and where other mullions meet it: the ends (where it stops or turns
/// the corner) and the crossings it runs through.
#[derive(Debug, Clone, Serialize)]
pub struct CurtainMullion {
    pub id: Id,
    /// The segment past its last (its first is in its id).
    pub s1: usize,
    pub joins: Vec<CurtainJoin>,
}

/// Where a vertical and a horizontal mullion meet: U line `k`, V line `j`, the point in the view, and whether the
/// mullion it belongs to runs through there.
#[derive(Debug, Clone, Serialize)]
pub struct CurtainJoin {
    pub k: usize,
    pub j: usize,
    pub at: [f64; 2],
    pub through: bool,
}

/// One grid line of a curtain wall in the view, its edges included, with its segments.
#[derive(Debug, Clone, Serialize)]
pub struct CurtainGridLine {
    /// Its part id.
    pub id: Id,
    pub vertical: bool,
    pub k: usize,
    /// Along the wall (a vertical line) or up it from its base.
    pub at: f64,
    /// Laid out by the type, which pins it.
    pub typed: bool,
    pub edge: bool,
    pub segs: Vec<CurtainSeg>,
}

/// A segment of a curtain grid line in the view's frame (`[u, z]` ends), and whether it is there or taken out.
#[derive(Debug, Clone, Serialize)]
pub struct CurtainSeg {
    pub a: [f64; 2],
    pub b: [f64; 2],
    pub on: bool,
}

/// A grid seen end on in an elevation: a vertical line with its head at the top.
#[derive(Debug, Clone, Serialize)]
pub struct GridLine {
    pub id: Id,
    pub name: String,
    pub u: f64,
    pub z0: f64,
    pub z1: f64,
    pub head: bool,
    /// The head's diameter on paper (the grid type's Head Diameter), mm.
    pub head_dia_mm: f64,
    pub pinned: bool,
    /// This view's elbow: the head's offset to the right of the line's top, paper mm.
    pub head_offset: Option<f64>,
}

impl Document {
    pub fn project_location(&self) -> Option<(Id, &ProjectLocation)> {
        self.iter().find_map(|(id, e)| if let Element::ProjectLocation(l) = e { Some((id, l)) } else { None })
    }

    pub fn elevation_markers(&self) -> Vec<(Id, &ElevationMarker)> {
        self.iter().filter_map(|(id, e)| if let Element::ElevationMarker(m) = e { Some((id, m)) } else { None }).collect()
    }

    pub fn elevation_marker(&self, id: Id) -> Option<&ElevationMarker> {
        match self.get(id) {
            Some(Element::ElevationMarker(m)) => Some(m),
            _ => None,
        }
    }

    // ---- level datum ----------------------------------------------------------------

    /// Height of the datum a level's elevation is read from, from the internal origin.
    pub fn level_datum_z(&self, l: &Level) -> f64 {
        let Some((_, loc)) = self.project_location() else { return 0.0 };
        match l.elevation_base {
            ElevationBase::ProjectBasePoint => loc.base.z,
            ElevationBase::SurveyPoint => loc.shared_origin.z,
        }
    }

    /// The elevation shown for a level.
    pub fn level_display_elevation(&self, l: &Level) -> f64 {
        l.elevation_mm - self.level_datum_z(l)
    }

    // ---- levels ---------------------------------------------------------------------

    fn level_name_taken(&self, name: &str, except: Option<Id>) -> bool {
        self.levels().iter().any(|(id, l)| l.name == name && Some(*id) != except)
    }

    /// Add a level at `display_elevation` (as shown, from the base point) and by
    /// default, a floor plan for it.
    pub fn add_level(&mut self, name: Option<&str>, display_elevation: f64, make_plan: bool) -> Result<Id, String> {
        if !display_elevation.is_finite() {
            return Err("the elevation must be a number".into());
        }
        let mut l = Level::new("", 0.0);
        let datum = self.level_datum_z(&l);
        l.elevation_mm = display_elevation + datum;
        let name = match name.map(str::trim).filter(|n| !n.is_empty()) {
            Some(n) => n.to_string(),
            None => {
                let mut k = self.levels().len() + 1;
                while self.level_name_taken(&format!("Level {k}"), None) {
                    k += 1;
                }
                format!("Level {k}")
            }
        };
        if self.level_name_taken(&name, None) {
            return Err(format!("a level named '{name}' already exists"));
        }
        l.name = name.clone();
        if let Some((tid, t)) = self.level_types().into_iter().next() {
            l.level_type = Some(tid);
            l.bubbles = t.end_default;
        }
        self.transact("Create level", |tx| {
            let id = tx.add(Element::Level(l));
            if make_plan {
                let mut v = View::floor_plan(&name, id);
                v.view_type = tx.doc_ref().view_types().into_iter().find(|(_, t)| t.view_kind == ViewKind::FloorPlan).map(|(t, _)| t);
                tx.add(Element::View(v));
            }
            Ok(id)
        })
    }

    /// Copy a level `dz` up or down (elevation views): the copy takes the next free name and the source's type,
    /// heads, extent and story settings, without a plan view (made when wanted, as with a new level).
    pub fn copy_level(&mut self, id: Id, dz: f64) -> Result<Id, String> {
        let src = self.level(id).cloned().ok_or("not a level")?;
        let shown = src.elevation_mm - self.level_datum_z(&src);
        self.grouped("Copy", |d| {
            let new = d.add_level(None, shown + dz, false)?;
            let mut l = d.level(new).cloned().ok_or("not a level")?;
            l.level_type = src.level_type;
            l.bubbles = src.bubbles;
            l.extent = src.extent;
            l.building_story = src.building_story;
            l.structural = src.structural;
            l.elevation_base = src.elevation_base;
            l.elevation_mm = src.elevation_mm + dz;
            d.transact("Copy", |tx| tx.update(new, Element::Level(l)))?;
            Ok(new)
        })
    }

    /// Everything that stands on or hangs from a level: walls (base or top), floors, openings.
    pub fn level_users(&self, level: Id) -> Vec<Id> {
        let mut out = vec![];
        for (id, e) in self.iter() {
            let uses = match e {
                Element::Wall(w) => w.base_level == level || w.top_level == Some(level),
                Element::Floor(f) => f.level == level,
                Element::Roof(r) => r.level == level || r.cutoff_level == Some(level),
                Element::FamilyInstance(i) => i.level == level,
                Element::ElevationMarker(m) => m.level == level,
                Element::Section(s) => s.level == level,
                Element::Room(r) => r.level==level || r.upper_level==Some(level),
                Element::RoomSeparation(s) => s.level==level,
                Element::ModelLine(l) => l.level == level,
                Element::IsolatedFooting(f) => f.level == level,
                Element::ModelText(t) => t.level == level,
                Element::Stair(s) => s.base_level == level || s.top_level == Some(level) || s.multistory_top == Some(level),
                Element::Railing(r) => r.level == level,
                Element::Ramp(r) => r.base_level == level || r.top_level == Some(level),
                _ => false,
            };
            if uses {
                out.push(id);
            }
        }
        out
    }

    /// Change a level's properties with a JSON patch. `display_elevation_mm` is the elevation as
    /// shown (from the level's datum); the rest are the stored fields. Plans named after the level
    /// are renamed with it. One undo step; refused if a door or window would no longer fit.
    pub fn patch_level(&mut self, id: Id, patch: &serde_json::Value) -> Result<(), String> {
        let Some(old) = self.level(id).cloned() else { return Err("not a level".into()) };
        let mut patch = patch.clone();
        let display = patch.as_object_mut().and_then(|o| o.remove("display_elevation_mm"));
        if let Some(o) = patch.as_object_mut() {
            o.remove("end_locks"); // locks change only through lock_datum_ends and unlock_datum_ends
        }
        let mut new: Level = apply_patch(&old, &patch)?;
        if !new.computation_height_mm.is_finite()||new.computation_height_mm<0.0{return Err("Computation height must be a non-negative distance.".into());}
        if let Some(v) = display.and_then(|v| v.as_f64()) {
            if !v.is_finite() {
                return Err("the elevation must be a number".into());
            }
            new.elevation_mm = v + self.level_datum_z(&new);
        } else if new.elevation_base != old.elevation_base {
            // switching the datum keeps the level where it is
        }
        if new == old {
            return Ok(());
        }
        if old.pinned && new.pinned && (new.elevation_mm != old.elevation_mm || new.name != old.name || new.extent != old.extent) {
            return Err("the level is pinned; unpin it first".into());
        }
        if new.level_type.is_some_and(|t| self.level_type(t).is_none()) {
            return Err("unknown level type".into());
        }
        if new.name.trim().is_empty() {
            return Err("a level needs a name".into());
        }
        if self.level_name_taken(&new.name, Some(id)) {
            return Err(format!("a level named '{}' already exists", new.name));
        }
        let plans: Vec<(Id, View)> = self
            .views()
            .into_iter()
            .filter(|(_, v)| matches!(v.view_kind, ViewKind::FloorPlan | ViewKind::CeilingPlan) && v.level == Some(id) && v.name == old.name)
            .map(|(i, v)| (i, v.clone()))
            .collect();
        let moved = (new.elevation_mm - old.elevation_mm).abs() > 1e-9;
        self.transact("Change level", |tx| {
            tx.update(id, Element::Level(new.clone()))?;
            if new.name != old.name {
                for (vid, v) in plans {
                    tx.update(vid, Element::View(View { name: new.name.clone(), ..v }))?;
                }
            }
            if moved {
                let doc = tx.doc_ref();
                for (iid, i) in doc.instances() {
                    doc.fits(i, Some(iid)).map_err(|e| format!("a door or window would not fit: {e}"))?;
                }
                // a stair or ramp between levels cannot end at or below where it starts
                for (_, e) in doc.iter() {
                    let (what, heights, uses) = match e {
                        Element::Stair(s) => ("stair", doc.stair_heights(s), s.base_level == id || s.top_level == Some(id)),
                        Element::Ramp(r) => ("ramp", doc.ramp_heights(r), r.base_level == id || r.top_level == Some(id)),
                        _ => continue,
                    };
                    if let (true, Some((base, top))) = (uses, heights) {
                        if top - base < 1.0 {
                            return Err(format!("That would put the top of a {what} at or below its base. Move or change the {what} first."));
                        }
                    }
                }
            }
            Ok(())
        })
    }

    /// Delete a level and its plans. Refused while anything stands on it or hangs from it.
    pub fn delete_level(&mut self, id: Id) -> Result<(), String> {
        let Some(l) = self.level(id).cloned() else { return Err("not a level".into()) };
        if l.pinned {
            return Err(format!("level '{}' is pinned; unpin it first", l.name));
        }
        if self.levels().len() <= 1 {
            return Err("a project needs at least one level".into());
        }
        let users = self.level_users(id);
        if !users.is_empty() {
            return Err(format!("{} element{} use level '{}'; move or delete them first", users.len(), if users.len() == 1 { "" } else { "s" }, l.name));
        }
        let plans: Vec<Id> = self.views().into_iter().filter(|(_, v)| v.level == Some(id)).map(|(i, _)| i).collect();
        self.transact("Delete level", |tx| {
            for p in plans {
                tx.remove(p)?;
            }
            tx.remove(id)
        })
    }

    // ---- project base point and survey point ------------------------------------------

    /// Move the base point or the survey point to `to` (internal coordinates). A clipped survey
    /// point takes the shared site origin with it. Pinned points refuse.
    pub fn move_site_point(&mut self, which: SitePoint, to: P3) -> Result<(), String> {
        let Some((id, loc)) = self.project_location().map(|(i, l)| (i, l.clone())) else { return Err("the project has no location".into()) };
        let mut n = loc.clone();
        match which {
            SitePoint::Base => {
                if loc.base_pinned {
                    return Err("the project base point is pinned; unpin it first".into());
                }
                n.base = to;
            }
            SitePoint::Survey => {
                if loc.survey_pinned {
                    return Err("the survey point is pinned; unpin it first".into());
                }
                n.survey = to;
                if loc.survey_clipped {
                    n.shared_origin = to;
                }
            }
        }
        if n == loc {
            return Ok(());
        }
        self.transact(if which == SitePoint::Base { "Move project base point" } else { "Move survey point" }, |tx| tx.update(id, Element::ProjectLocation(n)))
    }

    /// Patch the project location (angle to true north, pins, clip, site name, position).
    pub fn patch_project_location(&mut self, patch: &serde_json::Value) -> Result<(), String> {
        let Some((id, loc)) = self.project_location().map(|(i, l)| (i, l.clone())) else { return Err("the project has no location".into()) };
        let n: ProjectLocation = apply_patch(&loc, patch)?;
        if n == loc {
            return Ok(());
        }
        check_place(&n)?;
        self.transact("Change project location", |tx| tx.update(id, Element::ProjectLocation(n)))
    }

    /// The same patch as the properties palette sends it. `base_shared_x/y/z` are the shared
    /// coordinates the base point should read: the base point stays put and the shared site origin
    /// moves (a clipped survey point goes with it). `survey_shared_x/y/z` move an unclipped survey
    /// point. Everything else is a plain field patch.
    pub fn patch_project_location_ui(&mut self, patch: &serde_json::Value) -> Result<(), String> {
        let Some(obj) = patch.as_object() else { return Err("the patch must be an object".into()) };
        let Some((id, loc)) = self.project_location().map(|(i, l)| (i, l.clone())) else { return Err("the project has no location".into()) };
        let mut n = loc.clone();
        let mut plain = serde_json::Map::new();
        for (k, v) in obj {
            let num = || v.as_f64().ok_or_else(|| format!("{k} must be a number"));
            match k.as_str() {
                "base_shared_x" | "base_shared_y" | "base_shared_z" => {
                    if loc.base_pinned {
                        return Err("the project base point is pinned; unpin it first".into());
                    }
                    let t = num()?;
                    match k.as_str() {
                        "base_shared_x" => n.shared_origin.x = n.base.x - t,
                        "base_shared_y" => n.shared_origin.y = n.base.y - t,
                        _ => n.shared_origin.z = n.base.z - t,
                    }
                }
                "survey_shared_x" | "survey_shared_y" | "survey_shared_z" => {
                    if loc.survey_clipped {
                        return Err("a clipped survey point cannot be moved; unclip it first".into());
                    }
                    if loc.survey_pinned {
                        return Err("the survey point is pinned; unpin it first".into());
                    }
                    let t = num()?;
                    match k.as_str() {
                        "survey_shared_x" => n.survey.x = n.shared_origin.x + t,
                        "survey_shared_y" => n.survey.y = n.shared_origin.y + t,
                        _ => n.survey.z = n.shared_origin.z + t,
                    }
                }
                _ => {
                    plain.insert(k.clone(), v.clone());
                }
            }
        }
        if !plain.is_empty() {
            n = apply_patch(&n, &serde_json::Value::Object(plain))?;
        }
        // Clipping a survey point snaps the shared origin to it.
        if n.survey_clipped && !loc.survey_clipped {
            n.shared_origin = n.survey;
        }
        if n == loc {
            return Ok(());
        }
        check_place(&n)?;
        self.transact("Change project location", |tx| tx.update(id, Element::ProjectLocation(n)))
    }

    /// Shared coordinates of a point: east, north and elevation from the shared site origin.
    pub fn shared_coordinates(&self, p: P3) -> P3 {
        let o = self.project_location().map_or(P3::default(), |(_, l)| l.shared_origin);
        P3 { x: p.x - o.x, y: p.y - o.y, z: p.z - o.z }
    }

    // ---- defaults -------------------------------------------------------------------

    /// Make the project location, the Site plan and the four default elevations if the project has
    /// no location yet (new projects, and projects saved before these existed). The markers stand
    /// round whatever is already modelled.
    pub fn ensure_site_defaults(&mut self) {
        if self.project_location().is_some() {
            return;
        }
        let Some(level) = self.levels().first().map(|(id, _)| *id) else { return };
        let b = self.model_bounds();
        let (cx, cy, hx, hy) = match b {
            Some((lo, hi)) => ((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0, (hi.x - lo.x) / 2.0, (hi.y - lo.y) / 2.0),
            None => (0.0, 0.0, 6000.0, 6000.0),
        };
        let margin = 5000.0;
        let spots = [Point::new(cx, cy + hy + margin), Point::new(cx, cy - hy - margin), Point::new(cx + hx + margin, cy), Point::new(cx - hx - margin, cy)];
        let _ = self.transact("Project defaults", |tx| {
            tx.add(Element::ProjectLocation(ProjectLocation::default()));
            let mut site = View::floor_plan("Site", level);
            site.settings.scale = 500;
            site.settings.detail_level = DetailLevel::Coarse;
            site.settings.orientation = Orientation::TrueNorth;
            site.show_site_points();
            tx.add(Element::View(site));
            for (slot, pos) in spots.into_iter().enumerate() {
                let marker = tx.add(Element::ElevationMarker(ElevationMarker { level, position: pos, rotation_deg: 0.0, slots: [None; 4], pinned: false, family: None }));
                let view = tx.add(Element::View(View::elevation(SLOT_NAMES[slot], marker, slot as u8)));
                let mut m = ElevationMarker { level, position: pos, rotation_deg: 0.0, slots: [None; 4], pinned: false, family: None };
                m.slots[slot] = Some(view);
                tx.update(marker, Element::ElevationMarker(m))?;
            }
            Ok(())
        });
        self.clear_history();
    }

    /// Projects saved before the visual style was drawn: elevation and 3D views take Hidden Line (standard linework). Run once,
    /// when a project of an older format opens, so a style chosen afterwards is kept.
    /// Projects saved before format 3 gave every new plan a pale wash over floors. Where a plan or a template still
    /// has exactly that override it goes, so floors show their own surface pattern (or none).
    pub fn clear_old_floor_wash(&mut self) {
        let wash = View::old_floor_wash();
        let views: Vec<(Id, View)> = self.views().into_iter().filter(|(_, v)| v.settings.overrides.model.get("Floors") == Some(&wash)).map(|(id, v)| (id, v.clone())).collect();
        let templates: Vec<(Id, crate::view::ViewTemplate)> = self.view_templates().into_iter().filter(|(_, t)| t.settings.overrides.model.get("Floors") == Some(&wash)).map(|(id, t)| (id, t.clone())).collect();
        if views.is_empty() && templates.is_empty() {
            return;
        }
        let _ = self.transact("Clear the floor wash in plans", |tx| {
            for (id, mut v) in views {
                v.settings.overrides.model.remove("Floors");
                tx.update(id, Element::View(v))?;
            }
            for (id, mut t) in templates {
                t.settings.overrides.model.remove("Floors");
                tx.update(id, Element::ViewTemplate(t))?;
            }
            Ok(())
        });
    }

    pub fn use_hidden_line_in_elevations_and_3d(&mut self) {
        let todo: Vec<(Id, View)> = self
            .views()
            .into_iter()
            .filter(|(_, v)| matches!(v.view_kind, ViewKind::Elevation | ViewKind::ThreeD) && v.settings.visual_style != VisualStyle::HiddenLine)
            .map(|(id, v)| (id, v.clone()))
            .collect();
        if todo.is_empty() {
            return;
        }
        let _ = self.transact("Hidden Line in elevations and 3D", |tx| {
            for (id, mut v) in todo {
                v.settings.visual_style = VisualStyle::HiddenLine;
                tx.update(id, Element::View(v))?;
            }
            Ok(())
        });
        self.clear_history();
    }

    /// Projects saved before the base and survey points had categories: every view gets an explicit setting for
    /// each, hidden except in the Site plan. A view that already has a setting is left alone, so this runs once.
    pub fn ensure_site_point_overrides(&mut self) {
        let todo: Vec<(Id, View)> = self
            .views()
            .into_iter()
            .filter(|(_, v)| SITE_POINT_CATEGORIES.iter().any(|c| !v.settings.overrides.model.contains_key(*c)))
            .map(|(id, v)| (id, v.clone()))
            .collect();
        if todo.is_empty() {
            return;
        }
        let _ = self.transact("Site point visibility", |tx| {
            for (id, mut v) in todo {
                let site = v.name == "Site" && v.view_kind == ViewKind::FloorPlan;
                for cat in SITE_POINT_CATEGORIES {
                    if !v.settings.overrides.model.contains_key(cat) {
                        v.settings.overrides.model.insert(cat.into(), CategoryOverride { visible: site, ..CategoryOverride::default() });
                    }
                }
                tx.update(id, Element::View(v))?;
            }
            Ok(())
        });
        self.clear_history();
    }

    /// The box round the walls and floors of the model, if there are any.
    pub fn model_bounds(&self) -> Option<(Point, Point)> {
        let mut pts: Vec<Point> = vec![];
        for (_, e) in self.iter() {
            match e {
                Element::Wall(w) => pts.extend(w.path().pts.iter().copied()),
                Element::Floor(f) => {
                    for l in f.loops() {
                        pts.extend(crate::curve::loop_polygon(&l, 50.0));
                    }
                }
                Element::Roof(r) => {
                    for l in r.loops() {
                        let curves: Vec<crate::curve::Curve> = l.iter().map(|e| e.curve.clone()).collect();
                        pts.extend(crate::curve::loop_polygon(&curves, 50.0));
                    }
                }
                _ => {}
            }
        }
        if pts.is_empty() {
            return None;
        }
        let lo = Point::new(pts.iter().map(|p| p.x).fold(f64::INFINITY, f64::min), pts.iter().map(|p| p.y).fold(f64::INFINITY, f64::min));
        let hi = Point::new(pts.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max), pts.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max));
        Some((lo, hi))
    }

    // ---- elevation markers and views -------------------------------------------------------

    fn marker_number(&self) -> usize {
        // names like "Elevation 3 - a" count up from the markers that are not the defaults
        let mut k = 1;
        loop {
            let probe = format!("Elevation {k} - a");
            if !self.views().iter().any(|(_, v)| v.name.starts_with(&format!("Elevation {k} - "))) && !self.views().iter().any(|(_, v)| v.name == probe) {
                return k;
            }
            k += 1;
        }
    }

    /// Place an elevation marker in the plan of `level` with views for the pointers in `slots`.
    pub fn add_elevation_marker(&mut self, level: Id, position: Point, rotation_deg: f64, slots: [bool; 4]) -> Result<Id, String> {
        if self.level(level).is_none() {
            return Err("unknown level".into());
        }
        if !slots.iter().any(|s| *s) {
            return Err("an elevation marker needs at least one view".into());
        }
        let k = self.marker_number();
        self.transact("Create elevation marker", |tx| {
            let marker = tx.add(Element::ElevationMarker(ElevationMarker { level, position, rotation_deg, slots: [None; 4], pinned: false, family: None }));
            let mut m = ElevationMarker { level, position, rotation_deg, slots: [None; 4], pinned: false, family: None };
            for (slot, on) in slots.iter().enumerate() {
                if *on {
                    let name = format!("Elevation {k} - {}", ElevationMarker::view_letter(slot));
                    m.slots[slot] = Some(tx.add(Element::View(View::elevation(&name, marker, slot as u8))));
                }
            }
            tx.update(marker, Element::ElevationMarker(m))?;
            Ok(marker)
        })
    }

    /// Turn the pointer `slot` of a marker on (making its view) or off (deleting the view). A
    /// marker whose last view goes is removed with it.
    pub fn set_marker_slot(&mut self, marker: Id, slot: usize, on: bool) -> Result<(), String> {
        let Some(m) = self.elevation_marker(marker).cloned() else { return Err("not an elevation marker".into()) };
        if slot > 3 {
            return Err("a marker has four pointers".into());
        }
        if m.slots[slot].is_some() == on {
            return Ok(());
        }
        if m.pinned {
            return Err("the marker is pinned; unpin it first".into());
        }
        let existing_name = m.slots.iter().flatten().filter_map(|v| self.view(*v)).map(|v| v.name.clone()).next();
        let base = existing_name.as_deref().and_then(|n| n.rsplit_once(" - ").map(|(a, _)| a.to_string()));
        let default_names = SLOT_NAMES.contains(&existing_name.as_deref().unwrap_or(""));
        let k = self.marker_number();
        self.transact("Change elevation marker", |tx| {
            let mut nm = m.clone();
            if on {
                let name = if default_names && m.rotation_deg == 0.0 { SLOT_NAMES[slot].to_string() } else { format!("{} - {}", base.clone().unwrap_or(format!("Elevation {k}")), ElevationMarker::view_letter(slot)) };
                let name = {
                    let taken = |n: &str| tx.doc_ref().views().iter().any(|(_, v)| v.name == n);
                    let mut k = 1;
                    let mut cand = name.clone();
                    while taken(&cand) {
                        k += 1;
                        cand = format!("{name} ({k})");
                    }
                    cand
                };
                let mut view = View::elevation(&name, marker, slot as u8);
                view.view_type = m.slots.iter().flatten().find_map(|id| tx.doc_ref().view(*id)).and_then(|v| tx.doc_ref().view_type_of(v));
                nm.slots[slot] = Some(tx.add(Element::View(view)));
                tx.update(marker, Element::ElevationMarker(nm))?;
            } else {
                let view = m.slots[slot].unwrap();
                nm.slots[slot] = None;
                for i in tx.doc_ref().view_details(view) {
                    tx.remove(i)?;
                }
                tx.remove(view)?;
                if nm.slots.iter().all(|s| s.is_none()) {
                    tx.remove(marker)?;
                } else {
                    tx.update(marker, Element::ElevationMarker(nm))?;
                }
            }
            Ok(())
        })
    }

    /// Delete a marker with all its views.
    pub fn delete_marker(&mut self, marker: Id) -> Result<(), String> {
        let Some(m) = self.elevation_marker(marker).cloned() else { return Err("not an elevation marker".into()) };
        if m.pinned {
            return Err("the marker is pinned; unpin it first".into());
        }
        self.transact("Delete elevation marker", |tx| {
            for v in m.slots.iter().flatten() {
                tx.remove(*v)?;
            }
            tx.remove(marker)
        })
    }

    /// Delete anything the Delete command can be given: levels, markers and elevation views as well
    /// as the elements `delete` knows. One undo step.
    pub fn delete_items(&mut self, ids: &[Id]) -> Result<(), String> {
        // a member of a stacked wall goes with the whole stack
        let mut whole = self.with_whole_stacks(ids);
        // a primary view's dependents go with it
        let deps: Vec<Id> = whole.iter().flat_map(|&v| self.dependents_of(v)).filter(|d| !whole.contains(d)).collect();
        whole.extend(deps);
        let ids = &whole[..];
        self.refuse_pinned(ids, "deleted")?;
        self.grouped("Delete", |d| {
            let mut rest = vec![];
            let groups: Vec<Id> = ids.iter().copied().filter(|i| d.group_instance(*i).is_some()).collect();
            if !groups.is_empty() {
                d.delete_groups(&groups)?;
            }
            for &id in ids {
                match d.get(id).cloned() {
                    Some(Element::Level(_)) => d.delete_level(id)?,
                    // views and grids on a scope box keep their place on their own crop and extents
                    Some(Element::ScopeBox(_)) => {
                        let views: Vec<(Id, crate::view::View)> = d.views().into_iter().filter(|(_, v)| v.scope_box == Some(id)).map(|(i, v)| (i, v.clone())).collect();
                        let grids: Vec<(Id, crate::grid::Grid)> = d.iter().filter_map(|(i, e)| match e { Element::Grid(g) if g.scope_box == Some(id) => Some((i, g.clone())), _ => None }).collect();
                        let crop = d.scope_box(id).map(|b| b.bounds());
                        d.transact("Delete", |tx| {
                            for (vid, mut v) in views {
                                v.scope_box = None;
                                if crop.is_some() { v.crop.region = crop; }
                                tx.update(vid, Element::View(v))?;
                            }
                            for (gid, mut g) in grids {
                                g.scope_box = None;
                                tx.update(gid, Element::Grid(g))?;
                            }
                            tx.remove(id)
                        })?
                    }
                    // a callout's view goes with its callout; the section or elevation it looks along stays
                    Some(Element::Callout(_)) => {
                        if d.callout(id).is_some() {
                            d.delete_callout(id)?
                        }
                    }
                    Some(Element::View(v)) if v.callout.is_some() => {
                        if let Some(c) = v.callout.filter(|c| d.callout(*c).is_some()) {
                            d.delete_callout(c)?
                        }
                    }
                    Some(Element::ElevationMarker(_)) => {
                        if d.elevation_marker(id).is_some() {
                            d.delete_marker(id)?
                        }
                    }
                    Some(Element::View(v)) if v.elevation.is_some() => {
                        let def = v.elevation.unwrap();
                        // the marker may already be gone with an earlier id in the same delete
                        if d.elevation_marker(def.marker).is_some() {
                            d.set_marker_slot(def.marker, def.slot as usize, false)?;
                        }
                    }
                    Some(Element::Section(_)) => d.delete_section(id)?,
                    Some(Element::View(v)) if v.section.is_some() => {
                        let sid = v.section.unwrap();
                        if d.section(sid).is_some() {
                            d.delete_section(sid)?;
                        }
                    }
                    // the stack lets go of its members, which are then deleted as walls (with what they host)
                    Some(Element::StackedWall(_)) => {
                        d.release_stack(id)?;
                    }
                    Some(Element::ProjectLocation(_)) => return Err("the project location cannot be deleted".into()),
                    Some(Element::GroupInstance(_)) => {}
                    // a member of a group deleted on its own is excluded from that instance
                    None if groups.is_empty() => rest.push(id),
                    None => {}
                    _ => rest.push(id),
                }
            }
            if !rest.is_empty() {
                d.delete(&rest)?;
            }
            // callouts drawn in a view that has gone go too
            d.prune_callouts()?;
            // joins to an element that has gone go too
            d.prune_geometry_joins()?;
            // fascias and gutters lose the eaves of a roof that has gone
            d.prune_roof_sweeps()?;
            // a group whose members have all gone (a detail group's view deleted) goes too
            d.prune_empty_groups()
        })
    }

    /// Move or turn an elevation marker. Its views follow, since they look from where it stands.
    pub fn set_marker_pose(&mut self, marker: Id, position: Point, rotation_deg: f64) -> Result<(), String> {
        let Some(m) = self.elevation_marker(marker).cloned() else { return Err("not an elevation marker".into()) };
        if m.pinned {
            return Err("the marker is pinned; unpin it first".into());
        }
        let n = ElevationMarker { position, rotation_deg: rotation_deg.rem_euclid(360.0), ..m.clone() };
        if n == m {
            return Ok(());
        }
        self.transact("Move elevation marker", |tx| tx.update(marker, Element::ElevationMarker(n)))
    }

    // ---- elevation drawing -----------------------------------------------------------------

    /// The lowest and highest heights of the levels, walls and roofs (mm): what elevations and sections fit their height to.
    pub fn model_z_extent(&self) -> (f64, f64) {
        let (mut z0, mut z1) = (f64::INFINITY, f64::NEG_INFINITY);
        for (_, lv) in self.levels() {
            z0 = z0.min(lv.elevation_mm);
            z1 = z1.max(lv.elevation_mm);
        }
        for (_, e) in self.iter() {
            if let Element::Wall(w) = e {
                let (a, t) = self.wall_extent(w);
                z0 = z0.min(a);
                z1 = z1.max(t);
            }
            if let Element::Roof(r) = e {
                if let Some(g) = self.roof_geometry(r) {
                    z1 = z1.max(g.top_z);
                }
            }
        }
        if !z0.is_finite() {
            return (0.0, 3000.0);
        }
        (z0, z1)
    }

    /// Frame of an elevation view, with auto-fitted crop and depth filled in.
    pub fn elevation_frame(&self, view: Id) -> Option<ElevFrame> {
        let v = self.view(view)?;
        if v.section.is_some() {
            return self.section_frame(view);
        }
        let def = v.elevation.as_ref()?;
        let m = self.elevation_marker(def.marker)?;
        let (look, right) = (m.look(def.slot as usize), m.right(def.slot as usize));
        let along = |p: Point, d: Point| (p.x - m.position.x) * d.x + (p.y - m.position.y) * d.y;
        let b = self.model_bounds();
        let corners = |lo: Point, hi: Point| [Point::new(lo.x, lo.y), Point::new(hi.x, lo.y), Point::new(hi.x, hi.y), Point::new(lo.x, hi.y)];
        let fit = || match b {
            Some((lo, hi)) => {
                let us: Vec<f64> = corners(lo, hi).iter().map(|p| along(*p, right)).collect();
                (-(us.iter().cloned().fold(f64::INFINITY, f64::min)) + 2000.0, us.iter().cloned().fold(f64::NEG_INFINITY, f64::max) + 2000.0)
            }
            None => (10000.0, 10000.0),
        };
        // uncropped, the view takes in the whole model
        let (mut l, mut r) = if v.crop.enabled { def.crop.unwrap_or_else(fit) } else { fit() };
        // `l` is how far it reaches to the left of the marker, `r` to the right
        l = l.max(1000.0);
        r = r.max(1000.0);
        let depth = def.far_clip_mm.unwrap_or_else(|| match b {
            Some((lo, hi)) => (corners(lo, hi).iter().map(|p| along(*p, look)).fold(f64::NEG_INFINITY, f64::max) + 2000.0).max(5000.0),
            None => 15000.0,
        });
        let (z0, z1) = self.model_z_extent();
        let (mut z0, mut z1) = (z0 - 1500.0, z1 + 1500.0);
        // a callout of the elevation takes the part inside its box
        if let Some((a, b)) = self.callout_box(view) {
            (l, r, z0, z1) = (-a.x, b.x, a.y, b.y);
        }
        Some(ElevFrame { origin: [m.position.x, m.position.y], look: [look.x, look.y], right: [right.x, right.y], left_mm: l, right_mm: r, depth_mm: depth, z_min: z0, z_max: z1 })
    }

    /// The plan footprint of each wall that is not hidden, as pieces (one per joined polygon, one per run of a curved
    /// wall).
    pub(crate) fn wall_footprint_pieces(&self, hidden: &dyn Fn(Id) -> bool) -> std::collections::BTreeMap<Id, Vec<Vec<Point>>> {
        let mut wall_pieces: std::collections::BTreeMap<Id, Vec<Vec<Point>>> = Default::default();
        let polys = self.wall_polygons();
        for (id, e) in self.iter() {
            let Element::Wall(w) = e else { continue };
            if hidden(id) || self.curtain_of(w).is_some() {
                continue;
            }
            let pieces: Vec<Vec<Point>> = if w.curve.is_none() {
                polys.get(&id).cloned().into_iter().collect()
            } else {
                let path = w.path();
                let (el, er) = self.wall_extents(w);
                (1..path.pts.len())
                    .filter_map(|i| {
                        let (a, b) = (path.pts[i - 1], path.pts[i]);
                        let l = a.dist(&b);
                        if l < 1e-6 {
                            return None;
                        }
                        let n = Point::new(-(b.y - a.y) / l, (b.x - a.x) / l);
                        Some(vec![Point::new(a.x + n.x * el, a.y + n.y * el), Point::new(b.x + n.x * el, b.y + n.y * el), Point::new(b.x - n.x * er, b.y - n.y * er), Point::new(a.x - n.x * er, a.y - n.y * er)])
                    })
                    .collect()
            };
            wall_pieces.insert(id, pieces);
        }
        wall_pieces
    }

    /// The lines temporary dimensions in an elevation can use (see `ElevRef`): the boundaries of walls seen end on,
    /// the ends and top and bottom of every wall, the edges, sills and heads of openings and the edges of floors.
    pub(crate) fn elevation_refs(
        &self,
        frame: &ElevFrame,
        wall_pieces: &std::collections::BTreeMap<Id, Vec<Vec<Point>>>,
        host_near: &std::collections::BTreeMap<Id, f64>,
        hidden: &dyn Fn(Id) -> bool,
    ) -> Vec<ElevRef> {
        let o = Point::new(frame.origin[0], frame.origin[1]);
        let (look, right) = (Point::new(frame.look[0], frame.look[1]), Point::new(frame.right[0], frame.right[1]));
        let u_of = |p: Point| (p.x - o.x) * right.x + (p.y - o.y) * right.y;
        let d_of = |p: Point| (p.x - o.x) * look.x + (p.y - o.y) * look.y;
        let mut out: Vec<ElevRef> = vec![];
        let mut add = |id: Id, key: String, label: &str, vertical: bool, pos: f64, lo: f64, hi: f64| out.push(ElevRef { id, key, label: label.to_string(), vertical, pos, lo, hi });
        for (id, pieces) in wall_pieces {
            let Some(Element::Wall(w)) = self.get(*id) else { continue };
            if !host_near.contains_key(id) {
                continue;
            }
            let (z0, z1) = self.wall_extent(w);
            let us: Vec<f64> = pieces.iter().flatten().map(|p| u_of(*p)).collect();
            if us.is_empty() {
                continue;
            }
            let (u0, u1) = (us.iter().cloned().fold(f64::INFINITY, f64::min), us.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
            let len = w.start.dist(&w.end);
            let edge_on = w.curve.is_none() && len > 1e-6 && ((w.end.x - w.start.x) * right.x + (w.end.y - w.start.y) * right.y).abs() / len < 0.2;
            if edge_on {
                // seen end on: its faces, layer boundaries and centre are lines up the view
                let (dx, dy) = ((w.end.x - w.start.x) / len, (w.end.y - w.start.y) / len);
                let mid = Point::new((w.start.x + w.end.x) / 2.0, (w.start.y + w.end.y) / 2.0);
                for (v, label) in self.wall_boundaries(w) {
                    let p = Point::new(mid.x - dy * v, mid.y + dx * v);
                    add(*id, format!("w:{:.1}", v), &label, true, u_of(p), z0, z1);
                }
            } else {
                add(*id, "end:min".into(), "Wall end", true, u0, z0, z1);
                add(*id, "end:max".into(), "Wall end", true, u1, z0, z1);
            }
            add(*id, "top".into(), "Top", false, z1, u0, u1);
            add(*id, "bottom".into(), "Bottom", false, z0, u0, u1);
        }
        for (iid, i) in self.instances() {
            if hidden(iid) {
                continue;
            }
            let Some(h) = i.host else { continue };
            // a door in a curtain wall's cell shows with the wall, which draws its own pieces
            if !wall_pieces.contains_key(&h.wall) && !(h.v_mm.is_some() && !hidden(h.wall)) {
                continue;
            }
            let Some(f) = self.instance_frame(iid) else { continue };
            let wproj = f.dir.x * right.x + f.dir.y * right.y;
            if (f.width * wproj.abs() / 2.0) < 15.0 {
                continue;
            }
            let dc = d_of(f.origin);
            if dc <= 0.0 || dc >= frame.depth_mm {
                continue;
            }
            let uc = u_of(f.origin) + wproj * f.x_off;
            for (v, label) in self.opening_offsets(iid) {
                add(iid, format!("o:{:.1}", v), &label, true, uc + wproj * v, f.z0, f.z1);
            }
            let ((ow, _, _), height) = match self.get(iid) {
                Some(Element::FamilyInstance(fi)) => (self.instance_opening_size(fi), self.instance_param(fi, "Height").and_then(|v| v.as_f64())),
                _ => ((f.width, f.height, 0.0), None),
            };
            let half = ow * wproj.abs() / 2.0;
            // the family's sill (its origin level) and head, which its hole may stand outside (a window's stud opening)
            add(iid, "sill".into(), "Sill", false, f.z_ref, uc - half, uc + half);
            add(iid, "head".into(), "Head", false, height.map_or(f.z1, |h| f.z_ref + h), uc - half, uc + half);
        }
        for (id, e) in self.iter() {
            let Element::Floor(fl) = e else { continue };
            if hidden(id) {
                continue;
            }
            let Some(lv) = self.level(fl.level) else { continue };
            let thick = self.floor_type(fl.floor_type).map_or(200.0, |t| t.thickness_mm());
            let top = lv.elevation_mm + fl.offset_mm;
            let loops: Vec<Vec<Point>> = fl.loops().iter().map(|l| crate::curve::loop_polygon(l, 20.0)).collect();
            let depths = crate::curve::loop_depths(&loops);
            let mut ends: Option<(f64, f64)> = None;
            for (poly, depth) in loops.iter().zip(depths) {
                if depth != 0 || poly.len() < 3 {
                    continue;
                }
                let ds: Vec<f64> = poly.iter().map(|p| d_of(*p)).collect();
                if ds.iter().cloned().fold(f64::NEG_INFINITY, f64::max) <= 0.0 || ds.iter().cloned().fold(f64::INFINITY, f64::min) >= frame.depth_mm {
                    continue;
                }
                let us: Vec<f64> = poly.iter().map(|p| u_of(*p)).collect();
                let (a, b) = (us.iter().cloned().fold(f64::INFINITY, f64::min), us.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
                ends = Some(ends.map_or((a, b), |(x, y)| (x.min(a), y.max(b))));
            }
            if let Some((a, b)) = ends {
                add(id, "end:min".into(), "Edge", true, a, top - thick, top);
                add(id, "end:max".into(), "Edge", true, b, top - thick, top);
                add(id, "top".into(), "Top", false, top, a, b);
                add(id, "bottom".into(), "Bottom", false, top - thick, a, b);
            }
        }
        out
    }

    /// What an elevation view shows: level lines, and the walls, openings and floors in front of
    /// the clip plane, back to front.
    pub fn elevation_data(&self, view: Id) -> Result<ElevationData, String> {
        let v = self.view(view).ok_or("not a view")?;
        let frame = self.elevation_frame(view).ok_or("not an elevation view")?;
        let section = self.section_of_view(view).map(|(_, s)| s);
        let o = Point::new(frame.origin[0], frame.origin[1]);
        let (look, right) = (Point::new(frame.look[0], frame.look[1]), Point::new(frame.right[0], frame.right[1]));
        let u_of = |p: Point| (p.x - o.x) * right.x + (p.y - o.y) * right.y;
        let d_of = |p: Point| (p.x - o.x) * look.x + (p.y - o.y) * look.y;
        let levels: Vec<LevelLine> = self
            .levels()
            .into_iter()
            .map(|(id, l)| {
                let ext = l.extent.map(|[a, b]| (u_of(a), u_of(b)));
                // the level type's line (a level with no type takes the first one's)
                let look = l.level_type.and_then(|t| self.level_type(t)).or_else(|| self.level_types().first().map(|(_, t)| *t));
                let lw = |w: u8| self.line_weights().map_or(0.18, |(_, x)| x.annotation_width(w));
                let (u0, u1) = ext.map_or((-frame.left_mm, frame.right_mm), |(a, b)| (a.min(b), a.max(b)));
                LevelLine { id, name: l.name.clone(), z: l.elevation_mm, elev: self.level_display_elevation(l), bubbles: l.bubbles, head_offsets: l.head_offsets, pinned: l.pinned, story: l.building_story, u0, u1, custom_extent: ext.is_some(), end_left: ext.map_or(0, |(a, b)| if a <= b { 0 } else { 1 }), locks: l.end_locks.clone(), head: self.drawn_head(l), line_width_mm: lw(look.map_or(1, |t| t.line_weight)), line_color: look.map_or([0, 0, 0], |t| t.line_color), line_pattern: look.map_or_else(|| "Centre".to_string(), |t| t.line_pattern.clone()) }
            })
            .collect();
        let settings = self.effective_settings_of(v);
        let gd = &settings.graphic_display;
        let cue = (gd.depth_cue && matches!(settings.discipline, crate::view::Discipline::Architectural | crate::view::Discipline::Coordination)).then(|| {
            // a section that does not clip fades over the depth of the model behind it
            let depth = match section {
                Some(s) if s.far_clip == crate::section::FarClip::NoClip => self.section_fit_depth(s),
                _ => frame.depth_mm,
            };
            Cue { start: gd.depth_cue_start as f64 / 100.0, end: gd.depth_cue_end as f64 / 100.0, limit: gd.depth_cue_fade as f64 / 100.0, depth }
        });
        let hidden = |id: Id| v.hidden_elements.contains(&id) || self.filter_hides(v, id);
        // A section view is drawn run by run: each run of the line cuts at its own plane and shows what lies beyond
        // it across its own stretch of the view.
        let (mut items, wall_pieces, host_near, folds) = match self.section_slices(view) {
            Some(slices) => {
                let mut all = vec![];
                for s in &slices {
                    all.extend(self.elevation_items(v, &frame, Some(s), cue).0);
                }
                let seams: Vec<f64> = slices.iter().skip(1).map(|s| s.lo).collect();
                let folds = if section.is_some_and(|s| s.fold_lines) { seams.clone() } else { vec![] };
                (merge_at_seams(all, &seams), Default::default(), Default::default(), folds)
            }
            None => {
                let (i, w, h) = self.elevation_items(v, &frame, None, cue);
                (i, w, h, vec![])
            }
        };
        items.sort_by(|a, b| b.depth.total_cmp(&a.depth));
        // grids that run away from the viewer show as vertical lines (those across the view are not drawn)
        let mut grids: Vec<GridLine> = vec![];
        for (gid, g) in self.grids() {
            if hidden(gid) {
                continue;
            }
            let Some((a, b)) = g.line() else { continue };
            let len = a.dist(&b);
            let across = ((b.x - a.x) * right.x + (b.y - a.y) * right.y).abs() / len.max(1e-9);
            if across > 0.15 {
                continue;
            }
            let (da, db) = (d_of(a), d_of(b));
            if da.max(db) <= 0.0 || da.min(db) >= frame.depth_mm {
                continue;
            }
            let u = u_of(Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0));
            if section.is_some() && (u < -frame.left_mm || u > frame.right_mm) {
                continue;
            }
            grids.push(GridLine { id: gid, name: g.name.clone(), u, z0: frame.z_min, z1: frame.z_max, head: g.bubbles[0] || g.bubbles[1], head_dia_mm: self.grid_type(g.grid_type).map_or(8.0, |t| t.bubble_dia_mm), pinned: g.pinned, head_offset: g.view_head_offsets.get(&view).copied() });
        }
        // a section is drawn run by run, so its reference lines are worked out across the whole view
        let refs = if section.is_some() { self.elevation_dim_lines(view).map(|e| e.refs).unwrap_or_default() } else { self.elevation_refs(&frame, &wall_pieces, &host_near, &hidden) };
        // the curtain walls drawn, with their grids along their paths
        let mut seen: Vec<Id> = items.iter().filter(|i| i.part.is_some()).map(|i| i.id).collect();
        seen.sort_unstable();
        seen.dedup();
        let curtains = seen.into_iter().filter_map(|wid| self.curtain_face(wid, &u_of)).collect();
        Ok(ElevationData { view_id: view, name: v.name.clone(), frame, scale: v.settings.scale as f64, levels, grids, items, refs, visual_style: settings.visual_style, folds, curtains })
    }

    /// A curtain wall's grid in a view whose horizontal is `u_of`.
    fn curtain_face(&self, wid: Id, u_of: &dyn Fn(Point) -> f64) -> Option<CurtainFace> {
        use crate::curtain::{part_id, CurtainRef};
        let Some(Element::Wall(w)) = self.get(wid) else { return None };
        let lay = self.curtain_layout(w)?;
        let pts = w.path().pts;
        let (zb, zt) = self.wall_extent(w);
        let mut stops = vec![];
        let mut run = 0.0;
        for (k, p) in pts.iter().enumerate() {
            if k > 0 {
                run += pts[k - 1].dist(p);
            }
            stops.push([run, u_of(*p)]);
        }
        // the view's u at a distance along the wall
        let u_at = |d: f64| -> f64 {
            let k = stops.partition_point(|s| s[0] <= d).clamp(1, stops.len() - 1);
            let (a, b) = (stops[k - 1], stops[k]);
            let t = if b[0] - a[0] > 1e-9 { (d - a[0]) / (b[0] - a[0]) } else { 0.0 };
            a[1] + (b[1] - a[1]) * t
        };
        // with an edited profile, each segment only as far as the outline reaches along it
        let clip = |spans: Option<Vec<(f64, f64)>>, lo: f64, hi: f64| -> (f64, f64) {
            let Some(spans) = spans else { return (lo, hi) };
            let inside: Vec<(f64, f64)> = spans.iter().map(|(a, b)| (a.max(lo), b.min(hi))).filter(|(a, b)| b > a).collect();
            match (inside.first(), inside.last()) {
                (Some(f), Some(l)) => (f.0, l.1),
                _ => (lo, lo),
            }
        };
        let mut lines = vec![];
        for (k, at) in lay.us.iter().enumerate() {
            let u = u_at(*at);
            let col = lay.outline.as_ref().map(|o| crate::wallprofile::column(o, *at));
            let segs = (0..lay.vs.len() - 1)
                .map(|j| {
                    let (a, b) = clip(col.clone(), lay.vs[j], lay.vs[j + 1]);
                    CurtainSeg { a: [u, zb + a], b: [u, zb + b], on: lay.u_on[k][j] }
                })
                .collect();
            lines.push(CurtainGridLine { id: part_id(wid, CurtainRef::Line { vertical: true, k }), vertical: true, k, at: *at, typed: lay.u_typed[k], edge: k == 0 || k + 1 == lay.us.len(), segs });
        }
        for (j, at) in lay.vs.iter().enumerate() {
            let row = lay.outline.as_ref().map(|o| crate::wallprofile::row(o, *at));
            let segs = (0..lay.us.len() - 1)
                .map(|i| {
                    let (a, b) = clip(row.clone(), lay.us[i], lay.us[i + 1]);
                    CurtainSeg { a: [u_at(a), zb + at], b: [u_at(b), zb + at], on: lay.v_on[j][i] }
                })
                .collect();
            lines.push(CurtainGridLine { id: part_id(wid, CurtainRef::Line { vertical: false, k: j }), vertical: false, k: j, at: *at, typed: lay.v_typed[j], edge: j == 0 || j + 1 == lay.vs.len(), segs });
        }
        let mullions = lay
            .runs
            .iter()
            .map(|r| {
                let joins = (r.s0..=r.s1)
                    .map(|t| if r.vertical { (r.k, t) } else { (t, r.k) })
                    .filter(|(k, j)| lay.meets(*k, *j))
                    .map(|(k, j)| CurtainJoin { k, j, at: [u_at(lay.us[k]), zb + lay.vs[j]], through: lay.through[k][j] == r.vertical })
                    .collect();
                CurtainMullion { id: part_id(wid, CurtainRef::Mullion { vertical: r.vertical, k: r.k, s: r.s0 }), s1: r.s1, joins }
            })
            .collect();
        Some(CurtainFace { wall: wid, stops, z0: zb, z1: zt, lines, mullions })
    }

    /// The model drawn in an elevation, or in one run of a section (`sl`): walls, openings, families, floors and roofs
    /// as seen, then for a section what its plane cuts. Also the plan pieces of the walls and how near each wall
    /// comes, for the reference lines of temporary dimensions.
    #[allow(clippy::type_complexity)]
    fn elevation_items(&self, v: &View, frame: &ElevFrame, sl: Option<&crate::section::Slice>, cue: Option<Cue>) -> (Vec<ElevItem>, std::collections::BTreeMap<Id, Vec<Vec<Point>>>, std::collections::BTreeMap<Id, f64>) {
        // stairs and railings are drawn at the view's detail level
        let detail = self.effective_settings_of(v).detail_level;
        let o = Point::new(frame.origin[0], frame.origin[1]);
        let (look, right) = (Point::new(frame.look[0], frame.look[1]), Point::new(frame.right[0], frame.right[1]));
        let u_of = |p: Point| (p.x - o.x) * right.x + (p.y - o.y) * right.y;
        let d_of = |p: Point| (p.x - o.x) * look.x + (p.y - o.y) * look.y;
        let mut items: Vec<ElevItem> = vec![];
        let rect = |u0: f64, u1: f64, z0: f64, z1: f64| vec![[u0, z0], [u1, z0], [u1, z1], [u0, z1]];
        // how a model pattern lies on a plane face (`nrm` square to it, through `at`) seen in this view: along it from
        // the project origin and up, as 3D lays it (ElevItem::pattern_map)
        let plane_map = |nrm: Point, at: Point| -> [f64; 6] {
            let nrm = if nrm.x * look.x + nrm.y * look.y > 0.0 { Point::new(-nrm.x, -nrm.y) } else { nrm };
            let n = at.x * nrm.x + at.y * nrm.y;
            [-nrm.y * right.x + nrm.x * right.y, 0.0, 0.0, 1.0, n * (nrm.x * right.x + nrm.y * right.y) - (o.x * right.x + o.y * right.y), 0.0]
        };
        let (near, far) = sl.map_or((0.0, frame.depth_mm), |s| (s.plane, s.depth));
        let visible = |dmin: f64, dmax: f64| dmax > near && dmin < far;
        let hidden = |id: Id| v.hidden_elements.contains(&id) || self.filter_hides(v, id);
        // walls: one rectangle per footprint piece
        let wall_pieces = self.wall_footprint_pieces(&hidden);
        // Walls are drawn layer by layer from the joined plan layers, so a layer that runs round a corner
        // is one continuous face. A wall running along the line of sight is filled without an outline.
        struct LayerItem {
            id: Id,
            depth: f64,
            u0: f64,
            u1: f64,
            z0: f64,
            z1: f64,
            fill: [u8; 3],
            edge_on: bool,
            stroke: bool,
            /// The layer's material, whose surface pattern (brick courses, cladding) a face shows.
            material: String,
            map: Option<[f64; 6]>,
        }
        let mut layer_items: Vec<LayerItem> = vec![];
        let layer_geo = self.wall_layer_geometry();
        let mut host_near: std::collections::BTreeMap<Id, f64> = Default::default();
        for (id, pieces) in &wall_pieces {
            let Some(Element::Wall(w)) = self.get(*id) else { continue };
            let (z0, z1) = self.wall_extent(w);
            let path = w.path();
            let (a, b) = (path.pts[0], *path.pts.last().unwrap());
            let wl = (b.x - a.x).hypot(b.y - a.y).max(1e-9);
            let edge_on = ((b.x - a.x) * right.x + (b.y - a.y) * right.y).abs() / wl < 0.2;
            // an edited profile, along the wall from its start and up from its base
            let profile = if w.curve.is_none() { self.wall_profile_shapes(w) } else { None };
            let dir = Point::new((b.x - a.x) / wl, (b.y - a.y) / wl);
            let along = |p: Point| (p.x - a.x) * dir.x + (p.y - a.y) * dir.y;
            let (ua, us_per) = (u_of(a), dir.x * right.x + dir.y * right.y);
            let arc = crate::mesh::arc_frame(w);
            // how the surface pattern lies on the face of a straight wall's layer this view sees (its side, or its
            // end when the wall runs along the line of sight): along it from the project origin and up, as in 3D
            let face_map = |ring: &[Point], end_on: bool| -> Option<[f64; 6]> {
                if w.curve.is_some() {
                    return None;
                }
                let mut nrm = if end_on { dir } else { Point::new(-dir.y, dir.x) };
                if nrm.x * look.x + nrm.y * look.y > 0.0 {
                    nrm = Point::new(-nrm.x, -nrm.y);
                }
                let n = ring.iter().map(|p| p.x * nrm.x + p.y * nrm.y).fold(f64::NEG_INFINITY, f64::max);
                let (a, e) = (-nrm.y * right.x + nrm.x * right.y, n * (nrm.x * right.x + nrm.y * right.y) - (o.x * right.x + o.y * right.y));
                Some([a, 0.0, 0.0, 1.0, e, 0.0])
            };
            if let Some(wlay) = layer_geo.get(id) {
                let stroke = !(edge_on && !(wlay.free[0] && wlay.free[1]));
                for layer in wlay.layers.iter().filter(|l| !l.is_void && l.thickness > 0.0) {
                    let fill = self.material(&layer.material).map_or([200, 200, 200], |m| [m.graphics.shading_color[0], m.graphics.shading_color[1], m.graphics.shading_color[2]]);
                    for shape in &layer.shapes {
                        let Some(ring) = shape.first() else { continue };
                        let clipped;
                        let ring = match &sl {
                            Some(s) => {
                                clipped = s.clip_ring(ring);
                                &clipped
                            }
                            None => ring,
                        };
                        if ring.len() < 3 {
                            continue;
                        }
                        let us: Vec<f64> = ring.iter().map(|p| u_of(*p)).collect();
                        let ds: Vec<f64> = ring.iter().map(|p| d_of(*p)).collect();
                        let (dmin, dmax) = (ds.iter().cloned().fold(f64::INFINITY, f64::min), ds.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
                        if !visible(dmin, dmax) {
                            continue;
                        }
                        let (u0, u1) = (us.iter().cloned().fold(f64::INFINITY, f64::min), us.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
                        if u1 - u0 < 0.5 {
                            continue;
                        }
                        // end-on faces go behind face-on ones that start at the same depth
                        let depth = if edge_on { dmin + 0.5 } else { dmin };
                        let near = host_near.entry(*id).or_insert(f64::INFINITY);
                        *near = near.min(dmin);
                        if let Some(shapes) = &profile {
                            // the outline over the stretch of wall this layer piece covers: face on its shape, end on
                            // (or cut across) the heights it reaches there
                            let als: Vec<f64> = ring.iter().map(|p| along(*p)).collect();
                            let (a0, a1) = (als.iter().cloned().fold(f64::INFINITY, f64::min), als.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
                            let clipped: Vec<Vec<Vec<Point>>> = shapes.iter().map(|s| s.iter().map(|r| clip_x(r, a0, a1)).filter(|r| r.len() >= 3).collect::<Vec<_>>()).filter(|s: &Vec<Vec<Point>>| !s.is_empty()).collect();
                            if edge_on {
                                let (lo, hi) = clipped.iter().flatten().flatten().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), p| (l.min(p.y), h.max(p.y)));
                                if hi > lo {
                                    items.push(ElevItem { id: *id, category: "Walls", depth, polys: vec![rect(u0, u1, z0 + lo, z0 + hi)], lines: vec![], fill, stroke, material: Some(layer.material.clone()), pattern_map: face_map(ring, true), ..Default::default() });
                                }
                            } else {
                                let view = |r: &Vec<Point>| r.iter().map(|p| [ua + us_per * p.x, z0 + p.y]).collect::<Vec<[f64; 2]>>();
                                for s in &clipped {
                                    items.push(ElevItem { id: *id, category: "Walls", depth, polys: vec![view(&s[0])], holes: s[1..].iter().map(view).collect(), lines: vec![], fill, stroke, material: Some(layer.material.clone()), pattern_map: face_map(ring, false), ..Default::default() });
                                }
                            }
                            continue;
                        }
                        layer_items.push(LayerItem { id: *id, depth, u0, u1, z0, z1, fill, edge_on, stroke, material: layer.material.clone(), map: face_map(ring, edge_on) });
                        // a curved wall: each facet of the layer's faces that the view sees as a strip drawn over the
                        // outline, laying the pattern round the arc as 3D does
                        if let Some((c, mid)) = arc {
                            let n = ring.len();
                            let area: f64 = (0..n).map(|i| ring[i].x * ring[(i + 1) % n].y - ring[(i + 1) % n].x * ring[i].y).sum();
                            for i in 0..n {
                                let (p, q) = (ring[i], ring[(i + 1) % n]);
                                let (ex, ey) = (q.x - p.x, q.y - p.y);
                                let len = ex.hypot(ey);
                                if len < 1e-6 {
                                    continue;
                                }
                                // the outward normal: right of the edge for a counter-clockwise ring
                                let nrm = if area > 0.0 { Point::new(ey / len, -ex / len) } else { Point::new(-ey / len, ex / len) };
                                if nrm.x * look.x + nrm.y * look.y >= -1e-6 {
                                    continue;
                                }
                                let (dx, dy) = ((p.x + q.x) / 2.0 - c.x, (p.y + q.y) / 2.0 - c.y);
                                let dl = dx.hypot(dy);
                                // the wall's ends are not round the arc
                                if dl < 1e-6 || ((dx * nrm.x + dy * nrm.y) / dl).abs() < 0.7 {
                                    continue;
                                }
                                let (up, uq) = (u_of(p), u_of(q));
                                if (uq - up).abs() < 0.01 {
                                    continue;
                                }
                                let a = -nrm.y * right.x + nrm.x * right.y;
                                let e = up - a * crate::mesh::arc_s(c, mid, p, nrm);
                                let fd = d_of(p).min(d_of(q));
                                items.push(ElevItem { id: *id, category: "Walls", depth: depth - 0.01 + 1e-7 * (fd - dmin).max(0.0), polys: vec![rect(up.min(uq), up.max(uq), z0, z1)], lines: vec![], fill, stroke: false, material: Some(layer.material.clone()), pattern_map: Some([a, 0.0, 0.0, 1.0, e, 0.0]), ..Default::default() });
                            }
                        }
                    }
                }
                continue;
            }
            // no layer geometry (no type): the whole footprint in one colour
            for poly in pieces {
                let clipped;
                let poly = match &sl {
                    Some(s) => {
                        clipped = s.clip_ring(poly);
                        &clipped
                    }
                    None => poly,
                };
                if poly.len() < 3 {
                    continue;
                }
                let us: Vec<f64> = poly.iter().map(|p| u_of(*p)).collect();
                let ds: Vec<f64> = poly.iter().map(|p| d_of(*p)).collect();
                let (dmin, dmax) = (ds.iter().cloned().fold(f64::INFINITY, f64::min), ds.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
                if !visible(dmin, dmax) {
                    continue;
                }
                let (u0, u1) = (us.iter().cloned().fold(f64::INFINITY, f64::min), us.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
                let near = host_near.entry(*id).or_insert(f64::INFINITY);
                *near = near.min(dmin);
                items.push(ElevItem { id: *id, category: "Walls", depth: dmin, polys: vec![rect(u0, u1, z0, z1)], lines: vec![], fill: [200, 200, 200], stroke: true , ..Default::default() });
            }
        }
        // A layer seen end on at a corner continues the same layer of the wall in front of it: join them into one
        // face, so there is no line where the two walls meet.
        let mut merged = vec![false; layer_items.len()];
        for e in 0..layer_items.len() {
            if !layer_items[e].edge_on {
                continue;
            }
            for f in 0..layer_items.len() {
                if layer_items[f].edge_on {
                    continue;
                }
                let (a, b) = (&layer_items[e], &layer_items[f]);
                let same = a.fill == b.fill && a.material == b.material && (a.z0 - b.z0).abs() < 1.0 && (a.z1 - b.z1).abs() < 1.0 && (a.depth - b.depth).abs() < 300.0;
                if same && a.u1 >= b.u0 - 1.0 && a.u0 <= b.u1 + 1.0 {
                    let (u0, u1) = (a.u0.min(b.u0), a.u1.max(b.u1));
                    layer_items[f].u0 = u0;
                    layer_items[f].u1 = u1;
                    merged[e] = true;
                }
            }
        }
        for (k, l) in layer_items.iter().enumerate() {
            if !merged[k] {
                items.push(ElevItem { id: l.id, category: "Walls", depth: l.depth, polys: vec![rect(l.u0, l.u1, l.z0, l.z1)], lines: vec![], fill: l.fill, stroke: l.stroke, material: Some(l.material.clone()), pattern_map: l.map, ..Default::default() });
            }
        }
        // curtain walls: each panel and mullion a rectangle across the view at its depth, glass in its own colour (at
        // fine detail each glazing unit's panes); one embedded in a wall sits on that wall's face, as a door does
        let fine = self.effective_settings_of(v).detail_level == DetailLevel::Fine;
        for (id, e) in self.iter() {
            let Element::Wall(w) = e else { continue };
            if hidden(id) || self.curtain_of(w).is_none() {
                continue;
            }
            let face = self.embedded_in(id).iter().filter_map(|h| host_near.get(h)).cloned().fold(f64::INFINITY, f64::min);
            let solids = if fine { self.curtain_solids_fine(id) } else { self.curtain_solids(id) };
            // a piece cut to an edited profile is its shape in the wall's face, over the stretch the view shows
            let wl = w.start.dist(&w.end).max(1e-9);
            let dir = Point::new((w.end.x - w.start.x) / wl, (w.end.y - w.start.y) / wl);
            let along = |p: Point| (p.x - w.start.x) * dir.x + (p.y - w.start.y) * dir.y;
            let (ua, us_per) = (u_of(w.start), dir.x * right.x + dir.y * right.y);
            for s in solids {
                let clipped;
                let ring = match &sl {
                    Some(sc) => {
                        clipped = sc.clip_ring(&s.ring);
                        &clipped
                    }
                    None => &s.ring,
                };
                if ring.len() < 3 {
                    continue;
                }
                let us: Vec<f64> = ring.iter().map(|p| u_of(*p)).collect();
                let ds: Vec<f64> = ring.iter().map(|p| d_of(*p)).collect();
                let (dmin, dmax) = (ds.iter().cloned().fold(f64::INFINITY, f64::min), ds.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
                if !visible(dmin, dmax) {
                    continue;
                }
                let (u0, u1) = (us.iter().cloned().fold(f64::INFINITY, f64::min), us.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
                if u1 - u0 < 0.5 {
                    continue;
                }
                let fill = self.material(&s.material).map_or([200, 200, 200], |m| m.graphics.shading_color);
                // a mullion stands in front of the glass it frames
                let depth = if s.part == crate::curtain::CurtainPart::Panel { dmin + 0.25 } else { dmin };
                let depth = if face.is_finite() { (face - 1.0).min(depth) + if s.part == crate::curtain::CurtainPart::Panel { 0.25 } else { 0.0 } } else { depth };
                let part = Some(crate::curtain::part_id(id, s.at));
                if let Some(f) = &s.face {
                    let als: Vec<f64> = ring.iter().map(|p| along(*p)).collect();
                    let (a0, a1) = (als.iter().cloned().fold(f64::INFINITY, f64::min), als.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
                    let rs: Vec<Vec<Point>> = f.shape.iter().map(|r| clip_x(r, a0, a1)).filter(|r| r.len() >= 3).collect();
                    if us_per.abs() < 0.2 {
                        // end on or cut across: the heights it reaches there
                        let (lo, hi) = rs.iter().flatten().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), p| (l.min(p.y), h.max(p.y)));
                        if hi > lo {
                            items.push(ElevItem { id, category: "Walls", depth, polys: vec![rect(u0, u1, lo, hi)], lines: vec![], fill, stroke: true, part, ..Default::default() });
                        }
                    } else if let Some(outer) = rs.first() {
                        let view = |r: &Vec<Point>| r.iter().map(|p| [ua + us_per * p.x, p.y]).collect::<Vec<[f64; 2]>>();
                        items.push(ElevItem { id, category: "Walls", depth, polys: vec![view(outer)], holes: rs[1..].iter().map(view).collect(), lines: vec![], fill, stroke: true, part, ..Default::default() });
                    }
                    continue;
                }
                items.push(ElevItem { id, category: "Walls", depth, polys: vec![rect(u0, u1, s.z0, s.z1)], lines: vec![], fill, stroke: true, part, ..Default::default() });
            }
        }
        // doors and windows a section's plane passes through are cut like the other solids further down (their
        // frame, sashes and glass in section), not drawn as seen
        let mut cut_inserts: Vec<(Id, &'static str, [u8; 3], Vec<f32>)> = vec![];
        if sl.is_some() {
            for (iid, i) in self.instances() {
                if hidden(iid) || i.host.is_none() {
                    continue;
                }
                let Some((cat, solid, glass)) = crate::mesh::instance_meshes(self, iid) else { continue };
                let ds: Vec<f64> = solid.chunks_exact(6).chain(glass.chunks_exact(6)).map(|v| d_of(Point::new(v[0] as f64 * 1000.0, v[1] as f64 * 1000.0))).collect();
                if !(ds.iter().any(|d| *d < near) && ds.iter().any(|d| *d > near)) {
                    continue;
                }
                let kind = if cat == FamilyCategory::Doors { "Doors" } else { "Windows" };
                cut_inserts.push((iid, kind, [205, 196, 180], solid));
                if !glass.is_empty() {
                    cut_inserts.push((iid, kind, [190, 218, 236], glass));
                }
            }
        }
        // doors and windows sit on the wall face
        for (iid, i) in self.instances() {
            if hidden(iid) || cut_inserts.iter().any(|c| c.0 == iid) {
                continue;
            }
            let Some(h) = i.host else { continue };
            // a door in a curtain wall's cell shows with the wall, which draws its own pieces
            if !wall_pieces.contains_key(&h.wall) && !(h.v_mm.is_some() && !hidden(h.wall)) {
                continue;
            }
            let Some(f) = self.instance_frame(iid) else { continue };
            let wproj = f.dir.x * right.x + f.dir.y * right.y;
            let half = f.width * wproj.abs() / 2.0;
            if half < 15.0 {
                continue;
            }
            let dc = d_of(f.origin);
            if !visible(dc, dc) {
                continue;
            }
            let Some((fam, _)) = self.instance_family(i) else { continue };
            let cat = if fam.category == FamilyCategory::Doors { "Doors" } else { "Windows" };
            let depth = host_near.get(&h.wall).map_or(dc - 1.0, |d| d - 1.0);
            // drawn from the family's own geometry (a family without a body draws nothing), nearest form last, then
            // the symbolic lines of the view it is seen in: Front from the exterior side (+y), Back from the interior
            let Some(solved) = self.instance_solved(iid) else { continue };
            let Ok(s) = solved.as_ref() else { continue };
            use crate::famgeom::Axis;
            let at_detail = |v: &crate::famgeom::SolvedVis| match detail {
                crate::view::DetailLevel::Coarse => v.coarse,
                crate::view::DetailLevel::Medium => v.medium,
                crate::view::DetailLevel::Fine => v.fine,
            };
            let sl = look.x * f.left.x + look.y * f.left.y;
            let swing = if f.flip_facing { -1.0 } else { 1.0 };
            let viewer = -sl.signum() * swing;
            let mut shown: Vec<(f64, crate::famview::Piece2D)> = vec![];
            for p in s.project(Axis::Y) {
                let Some(form) = s.form(p.form) else { continue };
                if p.void || !form.vis.front_back || !form.vis.present || !at_detail(&form.vis) {
                    continue;
                }
                // how near the viewer this form lies: larger is nearer
                let y = form.solid.bounds().map_or(0.0, |b| (b[0][1] + b[1][1]) / 2.0);
                shown.push((viewer * y, p));
            }
            shown.sort_by(|a, b| a.0.total_cmp(&b.0));
            let to_view = |q: &Point| [u_of(f.fam_world(q.x, 0.0)), f.z_ref + q.y];
            let fam_y = { let (a, b) = (f.fam_world(0.0, 0.0), f.fam_world(0.0, 1.0)); Point::new(b.x - a.x, b.y - a.y) };
            let n = shown.len();
            for (k, (_, p)) in shown.into_iter().enumerate() {
                // the pattern on the face of the piece the view sees
                let map = s.form(p.form).and_then(|form| form.solid.bounds()).map(|b| {
                    let (f0, f1) = (f.fam_world(0.0, b[0][1]), f.fam_world(0.0, b[1][1]));
                    plane_map(fam_y, if d_of(f0) <= d_of(f1) { f0 } else { f1 })
                });
                // the outline, and its holes left open (a frame round its glass) so what lies behind shows through
                let mut rings = p.shape.iter().map(|ring| ring.iter().map(to_view).collect::<Vec<[f64; 2]>>());
                let polys: Vec<Vec<[f64; 2]>> = rings.next().into_iter().collect();
                let holes: Vec<Vec<[f64; 2]>> = rings.collect();
                let fill = match p.subcategory.as_str() {
                    "Glass" => [190, 218, 236],
                    "Panel" => [232, 226, 214],
                    _ => [205, 196, 180],
                };
                items.push(ElevItem { id: iid, category: cat, depth: depth - 0.01 * k as f64, polys, holes, lines: vec![], fill, stroke: true, sub: (!p.subcategory.is_empty()).then(|| p.subcategory.clone()), pattern_map: map, ..Default::default() });
            }
            let side = if viewer > 0.0 { crate::famgeom::SymView::Front } else { crate::famgeom::SymView::Back };
            for (k, y) in s.syms.iter().filter(|y| y.view == side && y.vis.present && at_detail(&y.vis) && !y.filled && y.points.len() >= 2).enumerate() {
                let pts: Vec<[f64; 2]> = y.points.iter().map(to_view).collect();
                let mut lines: Vec<[[f64; 2]; 2]> = pts.windows(2).map(|w| [w[0], w[1]]).collect();
                if y.closed {
                    lines.push([pts[pts.len() - 1], pts[0]]);
                }
                items.push(ElevItem { id: iid, category: cat, depth: depth - 0.01 * (n + k) as f64, lines, stroke: true, sub: (!y.subcategory.is_empty()).then(|| y.subcategory.clone()), ..Default::default() });
            }
        }
        // free standing families (furniture, fixtures, generic models): their solids as seen from the view. Seen square
        // on, each solid is its exact projection; seen at an angle, the outline of its corners.
        for (iid, i) in self.instances() {
            if hidden(iid) || i.host.is_some() {
                continue;
            }
            let Some(f) = self.instance_frame(iid) else { continue };
            let Some(solved) = self.instance_solved(iid) else { continue };
            let Ok(s) = solved.as_ref() else { continue };
            let Some((fam, _)) = self.instance_family(i) else { continue };
            let cat = fam.category.label();
            let Some(b) = self.instance_body_bounds(iid) else { continue };
            let corners = [f.fam_world(b[0][0], b[0][1]), f.fam_world(b[1][0], b[0][1]), f.fam_world(b[1][0], b[1][1]), f.fam_world(b[0][0], b[1][1])];
            let ds: Vec<f64> = corners.iter().map(|p| d_of(*p)).collect();
            if !visible(ds.iter().cloned().fold(f64::INFINITY, f64::min), ds.iter().cloned().fold(f64::NEG_INFINITY, f64::max)) {
                continue;
            }
            if let Some(slc) = &sl {
                if slc.clip_ring(&corners).len() < 3 {
                    continue;
                }
            }
            let hand = if f.flip_hand { -1.0 } else { 1.0 };
            let swing = if f.flip_facing { -1.0 } else { 1.0 };
            let (ax, ay) = (Point::new(f.dir.x * hand, f.dir.y * hand), Point::new(f.left.x * swing, f.left.y * swing));
            let (lx, ly) = (look.x * ax.x + look.y * ax.y, look.x * ay.x + look.y * ay.y);
            let mut shown: Vec<(f64, Vec<Vec<[f64; 2]>>, Option<[f64; 6]>)> = vec![];
            let centre = |form: &crate::famgeom::SolvedForm| form.solid.bounds().map_or(f.origin, |bb| f.fam_world((bb[0][0] + bb[1][0]) / 2.0, (bb[0][1] + bb[1][1]) / 2.0));
            if lx.abs() > 0.999 || ly.abs() > 0.999 {
                use crate::famgeom::Axis;
                let along_y = ly.abs() > 0.999;
                for p in s.project(if along_y { Axis::Y } else { Axis::X }) {
                    let Some(form) = s.form(p.form) else { continue };
                    if p.void || !form.vis.present || !(if along_y { form.vis.front_back } else { form.vis.left_right }) {
                        continue;
                    }
                    let polys = p.shape.iter().map(|ring| ring.iter().map(|q| [u_of(if along_y { f.fam_world(q.x, 0.0) } else { f.fam_world(0.0, q.x) }), f.z_ref + q.y]).collect()).collect();
                    // the pattern on the form's face nearest the viewer
                    let map = form.solid.bounds().map(|b| {
                        let (f0, f1) = if along_y { (f.fam_world(0.0, b[0][1]), f.fam_world(0.0, b[1][1])) } else { (f.fam_world(b[0][0], 0.0), f.fam_world(b[1][0], 0.0)) };
                        let axis = if along_y { ay } else { ax };
                        plane_map(axis, if d_of(f0) <= d_of(f1) { f0 } else { f1 })
                    });
                    shown.push((d_of(centre(form)), polys, map));
                }
            } else {
                for form in s.forms.iter().filter(|x| !x.void && x.vis.present) {
                    let pts: Vec<[f64; 2]> = form.solid.tris.iter().flatten().map(|q| { let w = f.fam_point(*q); [u_of(Point::new(w[0], w[1])), w[2]] }).collect();
                    let hull = convex_hull_2d(pts);
                    if hull.len() >= 3 {
                        shown.push((d_of(centre(form)), vec![hull], None));
                    }
                }
            }
            for (d, polys, map) in shown {
                items.push(ElevItem { id: iid, category: cat, depth: d, polys, lines: vec![], fill: [205, 196, 180], stroke: true, pattern_map: map, ..Default::default() });
            }
        }
        // floors seen edge on
        for (id, e) in self.iter() {
            let Element::Floor(fl) = e else { continue };
            if hidden(id) {
                continue;
            }
            let Some(lv) = self.level(fl.level) else { continue };
            let thick = self.floor_type(fl.floor_type).map_or(200.0, |t| t.thickness_mm());
            let top = lv.elevation_mm + fl.offset_mm;
            let loops: Vec<Vec<Point>> = fl.loops().iter().map(|l| crate::curve::loop_polygon(l, 20.0)).collect();
            let depths = crate::curve::loop_depths(&loops);
            for (poly, depth) in loops.iter().zip(depths) {
                if depth != 0 || poly.len() < 3 {
                    continue;
                }
                let clipped;
                let poly = match &sl {
                    Some(s) => {
                        clipped = s.clip_ring(poly);
                        &clipped
                    }
                    None => poly,
                };
                if poly.len() < 3 {
                    continue;
                }
                let us: Vec<f64> = poly.iter().map(|p| u_of(*p)).collect();
                let ds: Vec<f64> = poly.iter().map(|p| d_of(*p)).collect();
                let (dmin, dmax) = (ds.iter().cloned().fold(f64::INFINITY, f64::min), ds.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
                if !visible(dmin, dmax) {
                    continue;
                }
                let (u0, u1) = (us.iter().cloned().fold(f64::INFINITY, f64::min), us.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
                // a sloped floor is seen as its sloped edge: the hull of the top and bottom of every corner
                let sloped = self.floor_surface(fl).filter(|s| s.rise.abs() > 1e-9);
                // a shape edited floor: the hull of its surface's corners, top and underside, as seen
                let shaped = self.floor_shape(fl).map(|t| {
                    let b = self.floor_bottoms(fl, &t);
                    let pts: Vec<[f64; 2]> = t.verts.iter().zip(&b).flat_map(|(v, z)| { let u = u_of(Point::new(v[0], v[1])); [[u, v[2]], [u, *z]] }).filter(|q| q[0] >= u0 - 1.0 && q[0] <= u1 + 1.0).collect();
                    convex_hull_2d(pts)
                });
                let polys = if let Some(h) = shaped { vec![h] } else { match sloped {
                    Some(s) => {
                        let mut pts: Vec<[f64; 2]> = Vec::new();
                        for (p, u) in poly.iter().zip(&us) {
                            let z = s.z(*p);
                            pts.push([*u, z]);
                            pts.push([*u, z - thick]);
                        }
                        vec![convex_hull_2d(pts)]
                    }
                    None => vec![rect(u0, u1, top - thick, top)],
                } };
                items.push(ElevItem { id, category: "Floors", depth: dmin - 0.5, polys, lines: vec![], fill: [170, 172, 176], stroke: true , ..Default::default() });
            }
        }
        // stairs: each tread, riser, flight and landing as seen
        for (id, s) in self.stairs() {
            if hidden(id) {
                continue;
            }
            for mut it in self.stair_view_items(id, s, &u_of, &d_of, near, far, None, detail) {
                if let Some(slc) = &sl {
                    it.polys = it.polys.iter().map(|p| slc.clip_width(p)).filter(|p| p.len() >= 3).collect();
                    if it.polys.is_empty() { continue; }
                }
                items.push(it);
            }
        }
        // ramps: runs and landings as seen
        for (id, r) in self.ramps() {
            if hidden(id) {
                continue;
            }
            for mut it in self.ramp_view_items(id, r, &u_of, &d_of, near, far, None) {
                if let Some(slc) = &sl {
                    it.polys = it.polys.iter().map(|p| slc.clip_width(p)).filter(|p| p.len() >= 3).collect();
                    if it.polys.is_empty() { continue; }
                }
                items.push(it);
            }
        }
        // railings: rails, balusters and posts as seen
        for (id, r) in self.railings() {
            if hidden(id) {
                continue;
            }
            for mut it in self.railing_view_items(id, r, &u_of, &d_of, near, far, None, detail) {
                if let Some(slc) = &sl {
                    it.polys = it.polys.iter().map(|p| slc.clip_width(p)).filter(|p| p.len() >= 3).collect();
                    if it.polys.is_empty() { continue; }
                }
                items.push(it);
            }
        }
        // wall sweeps and their ends as seen
        let sweep_outlines = self.wall_outlines();
        for &id in sweep_outlines.keys() {
            if hidden(id) {
                continue;
            }
            let pieces = self.wall_sweep_pieces(id, sweep_outlines.get(&id));
            if pieces.is_empty() {
                continue;
            }
            for mut it in self.sweep_view_items(id, &pieces, &u_of, &d_of, near, far, None) {
                if let Some(slc) = &sl {
                    it.polys = it.polys.iter().map(|p| slc.clip_width(p)).filter(|p| p.len() >= 3).collect();
                    if it.polys.is_empty() && it.lines.is_empty() { continue; }
                }
                items.push(it);
            }
        }
        // fascias and gutters as seen
        for (id, _) in self.roof_sweeps() {
            if hidden(id) {
                continue;
            }
            let pieces = self.roof_sweep_pieces(id);
            let sub = self.roof_sweep(id).and_then(|s| self.roof_sweep_type(s.sweep_type)).map_or("Fascias", |t| if t.kind == crate::roofsweep::RoofSweepKind::Gutter { "Gutters" } else { "Fascias" });
            for mut it in self.sweep_view_items_as(id, &pieces, &u_of, &d_of, near, far, None, "Roofs", sub) {
                if let Some(slc) = &sl {
                    it.polys = it.polys.iter().map(|p| slc.clip_width(p)).filter(|p| p.len() >= 3).collect();
                    if it.polys.is_empty() && it.lines.is_empty() { continue; }
                }
                items.push(it);
            }
        }
        // ceilings and roof soffits seen edge on, as floors are (a basic ceiling, with no thickness, as a thin band)
        let linings = self.ceilings().into_iter().map(|(id, c)| (id, self.ceiling_slab(c), self.ceiling_thickness(c), &c.loops, "Ceilings", None))
            .chain(self.soffits().into_iter().map(|(id, s)| (id, self.soffit_slab(s), self.soffit_thickness(s), &s.loops, "Roofs", Some("Soffits"))));
        for (id, slab, thick, c_loops, category, subcat) in linings {
            if hidden(id) {
                continue;
            }
            let Some(surf) = self.floor_surface(&slab) else { continue };
            let thick = thick.max(2.0);
            let loops: Vec<Vec<Point>> = c_loops.iter().map(|l| crate::curve::loop_polygon(l, 20.0)).collect();
            let depths = crate::curve::loop_depths(&loops);
            for (poly, depth) in loops.iter().zip(depths) {
                if depth != 0 || poly.len() < 3 {
                    continue;
                }
                let clipped;
                let poly = match &sl {
                    Some(s) => {
                        clipped = s.clip_ring(poly);
                        &clipped
                    }
                    None => poly,
                };
                if poly.len() < 3 {
                    continue;
                }
                let us: Vec<f64> = poly.iter().map(|p| u_of(*p)).collect();
                let ds: Vec<f64> = poly.iter().map(|p| d_of(*p)).collect();
                let (dmin, dmax) = (ds.iter().cloned().fold(f64::INFINITY, f64::min), ds.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
                if !visible(dmin, dmax) {
                    continue;
                }
                let mut pts: Vec<[f64; 2]> = Vec::new();
                for (p, u) in poly.iter().zip(&us) {
                    let z = surf.z(*p);
                    pts.push([*u, z]);
                    pts.push([*u, z - thick]);
                }
                items.push(ElevItem { id, category, sub: subcat.map(str::to_string), depth: dmin - 0.5, polys: vec![convex_hull_2d(pts)], lines: vec![], fill: [214, 212, 206], stroke: true, ..Default::default() });
            }
        }
        // kerbs, kerb ramps and wheel stops, structural members, and the doors and windows a section cuts: the faces
        // of their solids turned toward the viewer, and the outline of those faces. Paint (line marking, bay lines, the access symbol) lies flat on the ground and is edge-on.
        let (lo, hi) = sl.map_or((f64::NEG_INFINITY, f64::INFINITY), |s| (s.lo, s.hi));
        for (id, kind, colour, verts) in crate::mesh::traffic_meshes(self).into_iter().chain(self.structural_meshes()).chain(cut_inserts) {
            let category = match kind {
                "Doors" => "Doors",
                "Windows" => "Windows",
                "Kerb" | "KerbRamp" => "Hardscape",
                "StructuralColumn" => "Structural Columns",
                "Beam" => "Structural Framing",
                "WallFoundation" | "IsolatedFooting" | "SlabEdge" => "Structural Foundations",
                "ModelText" => "Generic Models",
                "WheelStop" => "Parking",
                _ => continue,
            };
            if hidden(id) {
                continue;
            }
            // each triangle is 3 corners of position and normal, in metres
            let mut polys: Vec<Vec<[f64; 2]>> = vec![];
            let mut edges: std::collections::BTreeMap<[[i64; 2]; 2], ([[f64; 2]; 2], u32)> = Default::default();
            let mut nearest = f64::INFINITY;
            // where a section's plane passes through the solid: the pieces of its triangles on the plane
            let mut cut: Vec<[[f64; 2]; 2]> = vec![];
            for t in verts.chunks_exact(18) {
                let corner = |k: usize| Point::new(t[k * 6] as f64 * 1000.0, t[k * 6 + 1] as f64 * 1000.0);
                let ps = [corner(0), corner(1), corner(2)];
                let zs = [t[2] as f64 * 1000.0, t[8] as f64 * 1000.0, t[14] as f64 * 1000.0];
                let ds = [d_of(ps[0]), d_of(ps[1]), d_of(ps[2])];
                let us = [u_of(ps[0]), u_of(ps[1]), u_of(ps[2])];
                let (dmin, dmax) = (ds.iter().copied().fold(f64::INFINITY, f64::min), ds.iter().copied().fold(f64::NEG_INFINITY, f64::max));
                let (umin, umax) = (us.iter().copied().fold(f64::INFINITY, f64::min), us.iter().copied().fold(f64::NEG_INFINITY, f64::max));
                if dmax < near || dmin > far || umax < lo || umin > hi {
                    continue;
                }
                // (u, depth, z) of what is left of the triangle between the near and far planes
                let mut poly: Vec<[f64; 3]> = (0..3).map(|k| [us[k], ds[k], zs[k]]).collect();
                for (limit, keep_above) in [(near, true), (far, false)] {
                    let inside = |q: &[f64; 3]| if keep_above { q[1] >= limit } else { q[1] <= limit };
                    let mut out: Vec<[f64; 3]> = vec![];
                    for k in 0..poly.len() {
                        let (p, q) = (poly[k], poly[(k + 1) % poly.len()]);
                        if inside(&p) { out.push(p); }
                        if inside(&p) != inside(&q) {
                            let f = (limit - p[1]) / (q[1] - p[1]);
                            out.push([p[0] + (q[0] - p[0]) * f, limit, p[2] + (q[2] - p[2]) * f]);
                        }
                    }
                    poly = out;
                }
                if poly.len() < 3 {
                    continue;
                }
                if sl.is_some() && dmin < near {
                    let on: Vec<[f64; 2]> = poly.iter().filter(|q| (q[1] - near).abs() < 1e-6).map(|q| [q[0], q[2]]).collect();
                    if let [a, .., b] = on.as_slice() {
                        if (a[0] - b[0]).hypot(a[1] - b[1]) > 1e-3 { cut.push([*a, *b]); }
                    }
                }
                // the way the face looks, from its corners (so either winding does)
                let (e1, e2) = ([ps[1].x - ps[0].x, ps[1].y - ps[0].y, zs[1] - zs[0]], [ps[2].x - ps[0].x, ps[2].y - ps[0].y, zs[2] - zs[0]]);
                let across = (e1[1] * e2[2] - e1[2] * e2[1]) * look.x + (e1[2] * e2[0] - e1[0] * e2[2]) * look.y;
                let facing = (t[3] as f64) * look.x + (t[4] as f64) * look.y;
                if across.abs() < 1e-6 || facing > -1e-6 {
                    continue; // edge-on, or turned away
                }
                nearest = nearest.min(dmin.max(near));
                let q: Vec<[f64; 2]> = poly.iter().map(|v| [v[0], v[2]]).collect();
                for k in 0..q.len() {
                    let (a, b) = (q[k], q[(k + 1) % q.len()]);
                    let key = |p: [f64; 2]| [(p[0] * 10.0).round() as i64, (p[1] * 10.0).round() as i64];
                    let (ka, kb) = (key(a), key(b));
                    if ka != kb {
                        edges.entry(if ka < kb { [ka, kb] } else { [kb, ka] }).or_insert(([a, b], 0)).1 += 1;
                    }
                }
                polys.push(q);
            }
            // the cut face: the pieces joined end to end into closed outlines, filled and drawn as cut
            if !cut.is_empty() {
                let key = |p: [f64; 2]| [(p[0] * 10.0).round() as i64, (p[1] * 10.0).round() as i64];
                let mut left = cut;
                let mut loops: Vec<Vec<[f64; 2]>> = vec![];
                while let Some([a, b]) = left.pop() {
                    let mut ring = vec![a, b];
                    loop {
                        let end = key(*ring.last().unwrap());
                        if end == key(ring[0]) { ring.pop(); break; }
                        let Some(i) = left.iter().position(|s| key(s[0]) == end || key(s[1]) == end) else { break };
                        let s = left.swap_remove(i);
                        ring.push(if key(s[0]) == end { s[1] } else { s[0] });
                    }
                    if ring.len() >= 3 { loops.push(ring); }
                }
                if !loops.is_empty() {
                    items.push(ElevItem { id, category, depth: -1.0 + 0.004, polys: loops, fill: colour, cut: true, ..Default::default() });
                }
            }
            if polys.is_empty() {
                continue;
            }
            // an edge two faces share is inside the shape seen; one face alone has it on the outline
            let lines: Vec<[[f64; 2]; 2]> = edges.into_values().filter(|(_, n)| *n == 1).map(|(l, _)| l).collect();
            items.push(ElevItem { id, category, depth: nearest, polys, lines, fill: colour, stroke: false, ..Default::default() });
        }
        // toposolids: the ground as seen. An elevation that stands on the ground (its marker inside the boundary)
        // cuts it at its own plane, as a section does: the profile with its layers, and beyond it what is seen.
        // Without that the near side is behind the viewer and the top is edge-on, so no ground showed at all.
        let own = crate::section::Slice { o, right, look, lo: -1.0e9, hi: 1.0e9, plane: 0.0, depth: frame.depth_mm, far: crate::section::FarClip::WithoutLine };
        for (id, t) in self.toposolids() {
            if hidden(id) {
                continue;
            }
            match sl {
                Some(_) => items.extend(self.toposolid_view_items(id, t, look, &u_of, &d_of, &visible, sl)),
                None => {
                    let cut = self.toposolid_cut_items(id, t, &own, crate::section::PLANE_EPS);
                    let beyond = if cut.is_empty() { None } else { Some(&own) };
                    items.extend(cut);
                    items.extend(self.toposolid_view_items(id, t, look, &u_of, &d_of, &visible, beyond));
                }
            }
        }
        // roofs: every plane as a polygon, so hips, gables and eaves show as they are
        for (id, e) in self.iter() {
            let Element::Roof(r) = e else { continue };
            if hidden(id) {
                continue;
            }
            let Some(g) = self.roof_geometry(r) else { continue };
            let t = self.roof_type(r.roof_type);
            let top = t.and_then(|t| t.layers.first()).and_then(|l| self.material(&l.material)).map_or([150, 120, 110], |m| [m.graphics.shading_color[0], m.graphics.shading_color[1], m.graphics.shading_color[2]]);
            let thick = t.map_or(0.0, |t| t.thickness_mm());
            let top_mat = t.and_then(|t| t.layers.first()).map(|l| l.material.clone());
            // a sloping plane's surface pattern (roof tiles), laid as 3D lays it: along the eave from the project
            // origin and up the slope
            let plane_map = |f: &crate::roof::RoofFace| -> Option<[f64; 6]> {
                if f.vertical {
                    return None;
                }
                let (s, c) = f.slope_deg.to_radians().sin_cos();
                let (ox, oy) = (f.outward[0], f.outward[1]);
                let p = f.poly.first()?;
                let n = (p[0] * ox + p[1] * oy) * s + p[2] * c;
                let orr = ox * right.x + oy * right.y;
                Some([-oy * right.x + ox * right.y, 0.0, -c * orr, s, n * s * orr - (o.x * right.x + o.y * right.y), n * c])
            };
            let mut add = |poly: &[[f64; 3]], shade: f64, bias: f64, map: Option<[f64; 6]>| {
                let clipped;
                let poly = match &sl {
                    Some(s) => {
                        clipped = s.clip_ring3(poly);
                        &clipped[..]
                    }
                    None => poly,
                };
                let ds: Vec<f64> = poly.iter().map(|q| d_of(Point::new(q[0], q[1]))).collect();
                let (dmin, dmax) = (ds.iter().cloned().fold(f64::INFINITY, f64::min), ds.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
                if poly.len() < 3 || !visible(dmin, dmax) {
                    return;
                }
                let uz: Vec<[f64; 2]> = poly.iter().map(|q| [u_of(Point::new(q[0], q[1])), q[2]]).collect();
                let n = uz.len();
                let area = (0..n).map(|i| uz[i][0] * uz[(i + 1) % n][1] - uz[(i + 1) % n][0] * uz[i][1]).sum::<f64>().abs() / 2.0;
                if area < 1.0 {
                    return;
                }
                let c = |v: u8| (v as f64 * shade).clamp(0.0, 255.0) as u8;
                items.push(ElevItem { id, category: "Roofs", depth: ds.iter().cloned().fold(f64::INFINITY, f64::min) + bias, polys: vec![uz], lines: vec![], fill: [c(top[0]), c(top[1]), c(top[2])], stroke: true, material: map.and(top_mat.clone()), pattern_map: map, ..Default::default() });
            };
            for f in &g.faces {
                // faces turned toward the viewer are lit, the others a little darker
                let facing = f.outward[0] * look.x + f.outward[1] * look.y;
                let shade = if f.vertical { 0.92 } else { 1.0 - 0.18 * (facing).max(0.0) };
                add(&f.poly, shade, 0.0, plane_map(f));
                // the thickness at the eave and along gable ends
                if thick > 0.0 {
                    let n = f.poly.len();
                    let drop = thick / f.slope_deg.min(80.0).to_radians().cos().max(0.2);
                    let edges: Vec<usize> = if f.vertical { (0..n.saturating_sub(1)).collect() } else { f.ends.clone() };
                    for i in edges {
                        let (a, b) = (f.poly[i], f.poly[(i + 1) % n]);
                        if f.vertical && (a[2] - g.base_z).abs() < 1e-6 && (b[2] - g.base_z).abs() < 1e-6 {
                            continue;
                        }
                        add(&[a, b, [b[0], b[1], b[2] - drop], [a[0], a[1], a[2] - drop]], 0.8, -0.5, None);
                    }
                }
            }
            for cap in &g.caps {
                add(cap, 1.0, 0.0, None);
            }
            // a shape edited flat roof: its top, and the thickness round its edge
            if let Some((tin, bot)) = &g.shaped {
                for k in &tin.tris {
                    add(&[tin.verts[k[0]], tin.verts[k[1]], tin.verts[k[2]]], 1.0, 0.0, None);
                }
                for [i, j] in tin.boundary_edges() {
                    let (a, b) = (tin.verts[i], tin.verts[j]);
                    add(&[a, b, [b[0], b[1], bot[j]], [a[0], a[1], bot[i]]], 0.85, -0.5, None);
                }
            }
            for reg in &g.flat {
                let ring: Vec<[f64; 3]> = reg.outer.iter().map(|p| [p.x, p.y, g.base_z]).collect();
                let n = ring.len();
                for i in 0..n {
                    let (a, b) = (ring[i], ring[(i + 1) % n]);
                    add(&[a, b, [b[0], b[1], b[2] - thick], [a[0], a[1], a[2] - thick]], 0.85, 0.0, None);
                }
            }
        }
        if let Some(s) = sl {
            // keep to this run's stretch of the view, then add what its plane cuts (nearest, so drawn last)
            for it in items.iter_mut() {
                it.polys = it.polys.iter().map(|p| s.clip_width(p)).filter(|p| p.len() >= 3).collect();
                it.lines.retain(|l| l[0][0].max(l[1][0]) > s.lo && l[0][0].min(l[1][0]) < s.hi);
            }
            items.retain(|it| !it.polys.is_empty() || !it.lines.is_empty());
            let mut far = vec![];
            let mut cut = self.section_cut_items(s, &hidden, &mut far, detail);
            self.apply_geometry_joins(&mut cut);
            items.extend(cut);
            items.extend(far);
        }
        if let Some(c) = cue {
            // measured from the plane this run cuts at, as depth cueing measures from the front clip plane
            let plane = sl.map_or(0.0, |s| s.plane);
            for it in items.iter_mut().filter(|i| !i.cut) {
                it.fade = c.fade(it.depth - plane, c.depth - plane);
            }
        }
        (items, wall_pieces, host_near)
    }
}

/// A ring cut to the stretch `x0..x1` (Sutherland-Hodgman against the two lines).
pub(crate) fn clip_x(ring: &[Point], x0: f64, x1: f64) -> Vec<Point> {
    let side = |r: &[Point], keep: &dyn Fn(Point) -> bool, at: f64| -> Vec<Point> {
        let mut out = vec![];
        for i in 0..r.len() {
            let (p, q) = (r[i], r[(i + 1) % r.len()]);
            let cross = |p: Point, q: Point| Point::new(at, p.y + (at - p.x) / (q.x - p.x) * (q.y - p.y));
            match (keep(p), keep(q)) {
                (true, true) => out.push(q),
                (true, false) => out.push(cross(p, q)),
                (false, true) => {
                    out.push(cross(p, q));
                    out.push(q);
                }
                (false, false) => {}
            }
        }
        out
    };
    let r = side(ring, &|p| p.x >= x0, x0);
    side(&r, &|p| p.x <= x1, x1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn house() -> (Document, Id) {
        let mut d = Document::new_project();
        let (lvl, wt) = (d.levels()[0].0, d.wall_types().into_iter().find(|(_, t)| t.name == "Brick Veneer").unwrap().0);
        let ids: Vec<Id> = [((0., 0.), (8000., 0.)), ((8000., 0.), (8000., 6000.)), ((8000., 6000.), (0., 6000.)), ((0., 6000.), (0., 0.))]
            .iter()
            .map(|(a, b)| d.add_wall(wt, lvl, Point::new(a.0, a.1), Point::new(b.0, b.1), 2700.0).unwrap())
            .collect();
        (d, ids[0])
    }

    #[test]
    fn a_new_project_has_a_site_plan_a_base_point_and_four_elevations_round_the_model() {
        let d = Document::new_project();
        let (_, loc) = d.project_location().expect("location");
        assert_eq!(loc.base, P3::default());
        assert!(loc.survey_clipped);
        let names: Vec<String> = d.views().iter().map(|(_, v)| v.name.clone()).collect();
        for n in ["Site", "North", "South", "East", "West", "Ground", "Level 1"] {
            assert!(names.contains(&n.to_string()), "{n} in {names:?}");
        }
        let site = d.views().into_iter().find(|(_, v)| v.name == "Site").unwrap().1.clone();
        assert_eq!(site.settings.orientation, Orientation::TrueNorth);
        assert_eq!(site.settings.scale, 500);
        let ms = d.elevation_markers();
        assert_eq!(ms.len(), 4);
        // the North marker is above the model and looks south, at it
        let (_, north) = ms.iter().find(|(_, m)| m.slots[0].is_some()).unwrap();
        assert!(north.position.y > 0.0);
        let look = north.look(0);
        assert!(look.y < -0.99);
        // seen looking south, east is on the left
        assert!(north.right(0).x < -0.99);
        // defaults are not undoable
        assert!(Document::new_project().undo_name().is_none());
    }

    #[test]
    fn older_projects_get_the_defaults_round_what_they_hold_and_only_once() {
        let (mut d, _) = house();
        // pretend this is a file saved before locations existed
        let loc = d.project_location().unwrap().0;
        let markers: Vec<Id> = d.elevation_markers().iter().map(|(i, _)| *i).collect();
        let views: Vec<Id> = d.views().into_iter().filter(|(_, v)| v.view_kind == ViewKind::Elevation || v.name == "Site").map(|(i, _)| i).collect();
        for i in markers.into_iter().chain(views).chain([loc]) {
            d.elements.remove(&i);
        }
        assert!(d.project_location().is_none());
        d.ensure_site_defaults();
        let ms = d.elevation_markers();
        assert_eq!(ms.len(), 4);
        let north = ms.iter().find(|(_, m)| m.slots[0].is_some()).unwrap().1;
        assert!((north.position.x - 4000.0).abs() < 1e-6 && north.position.y > 6000.0, "{:?}", north.position);
        let n = d.views().len();
        d.ensure_site_defaults();
        assert_eq!(d.views().len(), n, "the second call changes nothing");
    }

    #[test]
    fn level_elevations_read_from_the_base_point() {
        let (mut d, _) = house();
        let l2 = d.levels()[1].0;
        assert_eq!(d.level_display_elevation(d.level(l2).unwrap()), 3000.0);
        d.move_site_point(SitePoint::Base, P3 { x: 0.0, y: 0.0, z: -10000.0 }).unwrap();
        assert_eq!(d.level_display_elevation(d.level(l2).unwrap()), 13000.0, "the datum moved, the level did not");
        assert_eq!(d.level(l2).unwrap().elevation_mm, 3000.0);
        // typing an elevation is read from the same datum
        d.patch_level(l2, &serde_json::json!({ "display_elevation_mm": 13500.0 })).unwrap();
        assert_eq!(d.level(l2).unwrap().elevation_mm, 3500.0);
        // from the survey point instead
        d.patch_level(l2, &serde_json::json!({ "elevation_base": "survey_point" })).unwrap();
        assert_eq!(d.level_display_elevation(d.level(l2).unwrap()), 3500.0);
        // pinned points refuse
        d.patch_project_location(&serde_json::json!({ "base_pinned": true })).unwrap();
        assert!(d.move_site_point(SitePoint::Base, P3::default()).unwrap_err().contains("pinned"));
        // a clipped survey point takes the shared origin with it, so shared coordinates of the base change
        d.move_site_point(SitePoint::Survey, P3 { x: 1000.0, y: 2000.0, z: 50.0 }).unwrap();
        let s = d.shared_coordinates(P3 { x: 0.0, y: 0.0, z: -10000.0 });
        assert_eq!((s.x, s.y, s.z), (-1000.0, -2000.0, -10050.0));
    }

    #[test]
    fn levels_are_added_renamed_moved_and_only_deleted_when_nothing_uses_them() {
        let (mut d, _) = house();
        let n = d.views().len();
        let l3 = d.add_level(None, 6000.0, true).unwrap();
        assert_eq!(d.level(l3).unwrap().name, "Level 3");
        assert_eq!(d.views().len(), n + 1, "its plan");
        assert!(d.add_level(Some("Level 3"), 9000.0, true).is_err());
        d.patch_level(l3, &serde_json::json!({ "name": "Roof" })).unwrap();
        assert!(d.views().iter().any(|(_, v)| v.name == "Roof" && v.level == Some(l3)), "the plan follows the name");
        // a wall that tops out at the level moves with it
        let (lvl, wt) = (d.levels()[0].0, d.wall_types()[0].0);
        let mut w = Wall::new(wt, lvl, Point::new(0., 9000.), Point::new(3000., 9000.), 2700.0);
        w.top_level = Some(l3);
        let wid = d.add_wall_with(w).unwrap();
        assert!(d.delete_level(l3).unwrap_err().contains("use level"));
        d.patch_level(l3, &serde_json::json!({ "display_elevation_mm": 6600.0 })).unwrap();
        let Some(Element::Wall(w)) = d.get(wid) else { panic!() };
        assert_eq!(d.wall_extent(w).1, 6600.0);
        d.delete(&[wid]).unwrap();
        d.delete_level(l3).unwrap();
        assert!(d.level(l3).is_none() && !d.views().iter().any(|(_, v)| v.level == Some(l3)));
        d.undo();
        assert!(d.level(l3).is_some() && d.views().iter().any(|(_, v)| v.level == Some(l3)), "one undo brings back the level and its plan");
    }

    #[test]
    fn markers_make_and_drop_views_and_the_last_one_takes_the_marker() {
        let (mut d, _) = house();
        let lvl = d.levels()[0].0;
        let m = d.add_elevation_marker(lvl, Point::new(2000.0, 3000.0), 0.0, [true, false, true, false]).unwrap();
        let mk = d.elevation_marker(m).unwrap().clone();
        assert!(mk.slots[0].is_some() && mk.slots[1].is_none() && mk.slots[2].is_some());
        assert_eq!(d.view(mk.slots[0].unwrap()).unwrap().name, "Elevation 1 - a");
        d.set_marker_slot(m, 1, true).unwrap();
        d.set_marker_slot(m, 0, false).unwrap();
        d.set_marker_slot(m, 2, false).unwrap();
        assert!(d.elevation_marker(m).is_some());
        d.set_marker_slot(m, 1, false).unwrap();
        assert!(d.elevation_marker(m).is_none(), "a marker without views is gone");
        assert!(!d.views().iter().any(|(_, v)| v.name.starts_with("Elevation 1")));
    }

    #[test]
    fn the_north_elevation_draws_the_far_and_near_walls_and_a_door_in_the_wall_facing_it() {
        let (mut d, _) = house();
        let lvl = d.levels()[0].0;
        let t = d.family_types().iter().find(|(_, t)| t.name.contains("820 x 2040")).unwrap().0;
        let north_wall = d.iter().find_map(|(id, e)| match e { Element::Wall(w) if w.start.y == 6000.0 && w.end.y == 6000.0 => Some(id), _ => None }).unwrap();
        let door = d.place_on_wall(t, north_wall, Point::new(4000.0, 6300.0)).unwrap();
        let view = d.views().into_iter().find(|(_, v)| v.name == "North").unwrap().0;
        let e = d.elevation_data(view).unwrap();
        assert!(e.levels.iter().any(|l| l.name == "Level 1" && l.elev == 3000.0));
        assert!(e.items.iter().filter(|i| i.category == "Walls").count() >= 4);
        let its: Vec<&ElevItem> = e.items.iter().filter(|i| i.id == door).collect();
        assert!(its.len() >= 2, "the door is drawn as its frame and leaf");
        // seen from the north, the wall's x runs right to left: x = 4000 is centred about u = 4000 - the marker's own x offset
        let m = d.elevation_markers().into_iter().find(|(_, m)| m.slots[0].is_some()).unwrap().1.clone();
        let uc = -(4000.0 - m.position.x);
        let xs: Vec<f64> = its.iter().flat_map(|i| i.polys.iter().flatten().map(|p| p[0])).collect();
        assert!(((xs.iter().cloned().fold(f64::INFINITY, f64::min) + xs.iter().cloned().fold(f64::NEG_INFINITY, f64::max)) / 2.0 - uc).abs() < 1.0, "{xs:?} vs {uc}");
        // painter's order: far first, so the door (on the near wall) comes after the far south wall
        let south_wall = d.iter().find_map(|(id, e)| match e { Element::Wall(w) if w.start.y == 0.0 && w.end.y == 0.0 => Some(id), _ => None }).unwrap();
        let pos = |id: Id| e.items.iter().position(|i| i.id == id).unwrap();
        assert!(pos(south_wall) < pos(north_wall) && pos(north_wall) < pos(door));
        // the leaf is a closed panel 820 wide and 2040 high, off the floor by the bottom gap
        let leaf = its.iter().find(|i| i.fill == [232, 226, 214]).expect("a leaf");
        let (lx, lz): (Vec<f64>, Vec<f64>) = (leaf.polys[0].iter().map(|p| p[0]).collect(), leaf.polys[0].iter().map(|p| p[1]).collect());
        let span = |v: &[f64]| v.iter().cloned().fold(f64::NEG_INFINITY, f64::max) - v.iter().cloned().fold(f64::INFINITY, f64::min);
        assert!((span(&lx) - 820.0).abs() < 1e-6 && (span(&lz) - 2040.0).abs() < 1e-6, "{lx:?} {lz:?}");
        let _ = lvl;
    }

    #[test]
    fn elevation_reference_lines_name_wall_faces_opening_edges_sills_and_heads() {
        let (mut d, _) = house();
        let t = d.family_types().iter().find(|(_, t)| t.name.contains("820 x 2040")).unwrap().0;
        let north_wall = d.iter().find_map(|(id, e)| match e { Element::Wall(w) if w.start.y == 6000.0 && w.end.y == 6000.0 => Some(id), _ => None }).unwrap();
        let door = d.place_on_wall(t, north_wall, Point::new(4000.0, 6300.0)).unwrap();
        let view = d.views().into_iter().find(|(_, v)| v.name == "North").unwrap().0;
        let e = d.elevation_data(view).unwrap();
        let m = d.elevation_markers().into_iter().find(|(_, m)| m.slots[0].is_some()).unwrap().1.clone();
        let uc = -(4000.0 - m.position.x);
        // the opening's edges are the hole in the wall (a little wider than the 820 leaf), either side of the door's centre
        let edges: Vec<&ElevRef> = e.refs.iter().filter(|r| r.id == door && r.label == "Opening edge").collect();
        assert_eq!(edges.len(), 2);
        let mut ps: Vec<f64> = edges.iter().map(|r| r.pos).collect();
        ps.sort_by(|a, b| a.total_cmp(b));
        assert!(((ps[0] + ps[1]) / 2.0 - uc).abs() < 1.0 && ps[1] - ps[0] >= 820.0, "{ps:?} vs {uc}");
        let z = |label: &str| e.refs.iter().find(|r| r.id == door && r.label == label && !r.vertical).map(|r| r.pos).unwrap_or(f64::NAN);
        assert!(z("Head") - z("Sill") >= 2040.0 && z("Head") - z("Sill") < 2200.0, "{} {}", z("Sill"), z("Head"));
        // walls seen end on offer their faces and centreline up the view; the ones across it their ends
        let east = d.iter().find_map(|(id, el)| match el { Element::Wall(w) if w.start.x == 8000.0 && w.end.x == 8000.0 => Some(id), _ => None }).unwrap();
        let labels: Vec<&str> = e.refs.iter().filter(|r| r.id == east && r.vertical).map(|r| r.label.as_str()).collect();
        assert!(labels.contains(&"Face") && labels.contains(&"Centreline"), "{labels:?}");
        assert!(e.refs.iter().any(|r| r.id == north_wall && r.label == "Wall end"));
        assert!(e.refs.iter().any(|r| r.id == north_wall && r.label == "Top" && !r.vertical));
    }
    #[test]
    fn plans_are_made_on_demand_and_numbered_when_duplicated() {
        let mut d = Document::new_project();
        let l3 = d.add_level(Some("Level 2"), 6000.0, false).unwrap();
        assert!(!d.views().iter().any(|(_, v)| v.level == Some(l3)), "a new level makes no plan unless asked");
        let fp = d.view_types().into_iter().find(|(_, t)| t.view_kind == ViewKind::FloorPlan).unwrap().0;
        let cp = d.view_types().into_iter().find(|(_, t)| t.view_kind == ViewKind::CeilingPlan).unwrap().0;
        let made = d.create_plan_views(fp, &[l3], true, Some(50)).unwrap();
        let v = d.view(made[0]).unwrap();
        assert_eq!((v.name.as_str(), v.settings.scale, v.view_type, v.level), ("Level 2", 50, Some(fp), Some(l3)));
        assert!(d.create_plan_views(fp, &[l3], true, None).is_err(), "nothing new to make");
        let again = d.create_plan_views(fp, &[l3], false, None).unwrap();
        assert_eq!(d.view(again[0]).unwrap().name, "Level 2(1)");
        // a ceiling plan can share the level's name, since it is another kind of view
        let rcp = d.create_plan_views(cp, &[l3], true, None).unwrap();
        assert_eq!(d.view(rcp[0]).unwrap().name, "Level 2");
        assert_eq!(d.view(rcp[0]).unwrap().view_kind, ViewKind::CeilingPlan);
        // renaming the level renames the plans that carry its name
        d.patch_level(l3, &serde_json::json!({ "name": "Roof" })).unwrap();
        assert_eq!(d.view(made[0]).unwrap().name, "Roof");
        assert_eq!(d.view(rcp[0]).unwrap().name, "Roof");
        // every plan in a new project has a type
        assert!(d.views().iter().filter(|(_, v)| v.view_kind.is_plan()).all(|(_, v)| v.view_type.is_some()));
    }

}

/// A location's latitude, longitude and time zone must be on the earth.
fn check_place(l: &ProjectLocation) -> Result<(), String> {
    if l.latitude_deg.is_some_and(|v| !(-90.0..=90.0).contains(&v)) {
        return Err("Latitude is between -90 (south) and 90 (north).".into());
    }
    if l.longitude_deg.is_some_and(|v| !(-180.0..=180.0).contains(&v)) {
        return Err("Longitude is between -180 (west) and 180 (east).".into());
    }
    if l.time_zone_hours.is_some_and(|v| !(-12.0..=14.0).contains(&v)) {
        return Err("The time zone is between UTC-12 and UTC+14.".into());
    }
    Ok(())
}
