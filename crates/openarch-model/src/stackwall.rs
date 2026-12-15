//! Stacked walls: basic walls stacked one on another and placed as one wall (a brick base under a clad upper
//! storey, say). The stacked wall type lists its members top first, as the Edit Assembly dialog shows them: each
//! a basic wall type, a height (one member is Variable and takes up what the others leave), an offset across the
//! stack and a flip.
//!
//! A stacked wall is its own element holding the location line, constraints and instance values. Its members
//! are ordinary walls that carry `stack` (the stacked wall and which member they are), so plans, sections, 3D,
//! hosting and schedules treat them as walls. They are kept to the stacked wall after every change: a member
//! moved, dragged or flipped moves the whole stack with it, and the rest follow. Deleting a member deletes the
//! stack. Break Up turns the members into walls of their own.
//!
//! Offsets: each member's location line is the type's Offset line (wall centreline, core centreline, a finish
//! or core face) and lies `offset_mm` to the exterior side of the stacked wall's own line.

use crate::doc::{Change, Document};
use crate::element::{Element, Id, IfcParams, LocationLine, StructuralUsage, TypeInfo, Wall, WallFunction};
use crate::geom::Point;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StackMember {
    /// A basic wall type (not a curtain wall or another stacked type).
    pub wall_type: Id,
    /// Ignored for the Variable member, which takes the height the others leave.
    #[serde(default)]
    pub height_mm: f64,
    #[serde(default)]
    pub variable: bool,
    /// Across the stack, to the exterior side of the stacked wall's line.
    #[serde(default)]
    pub offset_mm: f64,
    /// The member's layers run the other way round.
    #[serde(default)]
    pub flip: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StackedWallType {
    pub name: String,
    /// Top first.
    pub members: Vec<StackMember>,
    /// Offset: the line of each member that its offset is measured to.
    #[serde(default)]
    pub offset_basis: LocationLine,
    /// How tall the Edit Assembly preview draws the stack.
    #[serde(default = "sample")]
    pub sample_height_mm: f64,
    #[serde(default)]
    pub function: WallFunction,
    #[serde(default)]
    pub info: TypeInfo,
}

fn sample() -> f64 {
    6000.0
}
fn yes() -> bool {
    true
}

/// Which stacked wall a member wall belongs to, and which of its type's members it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackSlot {
    pub parent: Id,
    pub index: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StackedWall {
    pub stacked_type: Id,
    pub start: Point,
    pub end: Point,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve: Option<crate::curve::Curve>,
    pub base_level: Id,
    #[serde(default)]
    pub base_offset_mm: f64,
    #[serde(default)]
    pub top_level: Option<Id>,
    #[serde(default)]
    pub top_offset_mm: f64,
    /// Unconnected Height, when there is no top level.
    pub height_mm: f64,
    #[serde(default)]
    pub flipped: bool,
    #[serde(default = "yes")]
    pub room_bounding: bool,
    #[serde(default)]
    pub structural: bool,
    #[serde(default)]
    pub structural_usage: StructuralUsage,
    #[serde(default)]
    pub mark: String,
    #[serde(default)]
    pub comments: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub ifc: IfcParams,
}

impl StackedWall {
    /// The stack's line for a wall drawn with it, the wall's own values carried over.
    pub fn from_wall(stacked_type: Id, w: &Wall) -> StackedWall {
        StackedWall {
            stacked_type,
            start: w.start,
            end: w.end,
            curve: w.curve.clone(),
            base_level: w.base_level,
            base_offset_mm: w.base_offset_mm,
            top_level: w.top_level,
            top_offset_mm: w.top_offset_mm,
            height_mm: w.height_mm,
            flipped: w.flipped,
            room_bounding: w.room_bounding,
            structural: w.structural,
            structural_usage: w.structural_usage,
            mark: w.mark.clone(),
            comments: w.comments.clone(),
            pinned: w.pinned,
            ifc: IfcParams { guid: crate::element::new_ifc_guid(), ..w.ifc.clone() },
        }
    }
}

impl StackedWallType {
    pub fn check(&self, d: &Document) -> Result<(), String> {
        if self.members.is_empty() {
            return Err("A stacked wall needs at least one wall in it.".into());
        }
        if self.members.iter().filter(|m| m.variable).count() != 1 {
            return Err("Exactly one wall of a stack is Variable: it takes the height the others leave.".into());
        }
        for m in &self.members {
            match d.wall_type(m.wall_type) {
                None => return Err("Each wall in a stack is a basic wall type.".into()),
                Some(t) if t.curtain.is_some() => return Err("Curtain walls cannot be stacked.".into()),
                _ => {}
            }
            if !m.variable && !(m.height_mm > 0.0) {
                return Err("Each wall in a stack other than the Variable one needs a height.".into());
            }
            if !m.offset_mm.is_finite() {
                return Err("Offsets are numbers.".into());
            }
        }
        Ok(())
    }

    /// The heights of the members from the bottom up, for a stack `total` tall: the Variable member takes what the
    /// others leave. When the stack is shorter than its fixed members, the top ones are cut back (and those left
    /// with no height are not built).
    pub fn heights(&self, total: f64) -> Vec<f64> {
        let fixed: f64 = self.members.iter().filter(|m| !m.variable).map(|m| m.height_mm).sum();
        let mut left = total.max(0.0);
        let mut out = vec![0.0; self.members.len()];
        for i in (0..self.members.len()).rev() {
            let m = &self.members[i];
            let h = if m.variable { (total - fixed).max(0.0) } else { m.height_mm }.min(left);
            out[i] = h;
            left -= h;
        }
        out
    }

    /// The thickest member's thickness, for type lists.
    pub fn thickness_mm(&self, d: &Document) -> f64 {
        self.members.iter().filter_map(|m| d.wall_type(m.wall_type)).map(|t| t.thickness_mm()).fold(0.0, f64::max)
    }
}

/// The path of `start`, `end` and `curve` moved `d` to the left (looking from start to end).
fn shifted(start: Point, end: Point, curve: &Option<crate::curve::Curve>, d: f64) -> (Point, Point, Option<crate::curve::Curve>) {
    if d.abs() < 1e-9 {
        return (start, end, curve.clone());
    }
    match curve {
        None => {
            let (dx, dy) = (end.x - start.x, end.y - start.y);
            let len = dx.hypot(dy);
            if len < 1e-9 {
                return (start, end, None);
            }
            let (nx, ny) = (-dy / len * d, dx / len * d);
            (Point::new(start.x + nx, start.y + ny), Point::new(end.x + nx, end.y + ny), None)
        }
        Some(c) => {
            // the side of the curve to its left, from a point just along it
            let pts = crate::curve::Curve::tessellate(c, 8.0);
            let (a, b) = (pts[0], pts[1.min(pts.len() - 1)]);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let len = dx.hypot(dy).max(1e-9);
            let s = d.signum();
            let towards = Point::new((a.x + b.x) / 2.0 - dy / len * s, (a.y + b.y) / 2.0 + dx / len * s);
            match crate::sketch::offset_curve(c, towards, d.abs()) {
                Ok(o) => (o.start(), o.end(), Some(o)),
                Err(_) => (start, end, curve.clone()),
            }
        }
    }
}

impl Document {
    pub fn stacked_wall_types(&self) -> Vec<(Id, &StackedWallType)> {
        self.iter().filter_map(|(i, e)| if let Element::StackedWallType(t) = e { Some((i, t)) } else { None }).collect()
    }

    pub fn stacked_wall_type(&self, id: Id) -> Option<&StackedWallType> {
        match self.get(id)? {
            Element::StackedWallType(t) => Some(t),
            _ => None,
        }
    }

    pub fn stacked_wall(&self, id: Id) -> Option<&StackedWall> {
        match self.get(id)? {
            Element::StackedWall(s) => Some(s),
            _ => None,
        }
    }

    /// The stacked wall a wall is a member of.
    pub fn stack_of(&self, wall: Id) -> Option<Id> {
        match self.get(wall)? {
            Element::Wall(w) => w.stack.map(|s| s.parent),
            _ => None,
        }
    }

    /// The member walls of a stacked wall, by member index.
    pub fn stack_members(&self, parent: Id) -> Vec<(usize, Id)> {
        let mut v: Vec<(usize, Id)> =
            self.iter().filter_map(|(id, e)| match e { Element::Wall(w) => w.stack.filter(|s| s.parent == parent).map(|s| (s.index, id)), _ => None }).collect();
        v.sort();
        v
    }

    /// Ids with every member of a stack picked counted as the whole stack: the stacked wall and all its members.
    pub fn with_whole_stacks(&self, ids: &[Id]) -> Vec<Id> {
        let mut set: BTreeSet<Id> = ids.iter().copied().collect();
        for &id in ids {
            let parent = match self.get(id) {
                Some(Element::StackedWall(_)) => Some(id),
                Some(Element::Wall(w)) => w.stack.map(|s| s.parent),
                _ => None,
            };
            if let Some(p) = parent {
                set.insert(p);
                set.extend(self.stack_members(p).into_iter().map(|(_, m)| m));
            }
        }
        set.into_iter().collect()
    }

    fn stack_total_height(&self, s: &StackedWall) -> f64 {
        let base = self.level(s.base_level).map_or(0.0, |l| l.elevation_mm) + s.base_offset_mm;
        match s.top_level.and_then(|t| self.level(t)) {
            Some(l) => l.elevation_mm + s.top_offset_mm - base,
            None => s.height_mm,
        }
    }

    /// The member walls a stacked wall wants, by member index (None where a member has no height left), each laid
    /// over `old` when there is one so what the stack does not decide (joins, Edit Profile) is kept.
    fn stack_wants(&self, parent: Id, s: &StackedWall, old: &BTreeMap<usize, Wall>) -> Vec<Option<Wall>> {
        let Some(t) = self.stacked_wall_type(s.stacked_type) else { return vec![] };
        let heights = t.heights(self.stack_total_height(s));
        // the bottom member is the last; heights accumulate from it
        let mut below = 0.0;
        let mut out = vec![None; t.members.len()];
        for i in (0..t.members.len()).rev() {
            let (m, h) = (&t.members[i], heights[i]);
            if h <= 0.5 || self.wall_type(m.wall_type).is_none() {
                continue;
            }
            let side = if s.flipped { -1.0 } else { 1.0 };
            let (a, b, c) = shifted(s.start, s.end, &s.curve, m.offset_mm * side);
            let mut w = old.get(&i).cloned().unwrap_or_else(|| Wall::new(m.wall_type, s.base_level, a, b, h));
            w.wall_type = m.wall_type;
            (w.start, w.end, w.curve) = (a, b, c);
            (w.base_level, w.base_offset_mm, w.top_level, w.top_offset_mm, w.height_mm) = (s.base_level, s.base_offset_mm + below, None, 0.0, h);
            w.location_line = t.offset_basis;
            w.flipped = s.flipped ^ m.flip;
            (w.room_bounding, w.structural, w.structural_usage, w.pinned) = (s.room_bounding, s.structural, s.structural_usage, s.pinned);
            w.stack = Some(StackSlot { parent, index: i });
            out[i] = Some(w);
            below += h;
        }
        out
    }

    /// The stacked wall's line and flip, read back from one of its members as it is now.
    fn stack_from_member(&self, s: &StackedWall, w: &Wall, index: usize) -> StackedWall {
        let mut n = s.clone();
        let Some(m) = self.stacked_wall_type(s.stacked_type).and_then(|t| t.members.get(index)) else { return n };
        n.flipped = w.flipped ^ m.flip;
        let side = if n.flipped { -1.0 } else { 1.0 };
        (n.start, n.end, n.curve) = shifted(w.start, w.end, &w.curve, -m.offset_mm * side);
        n
    }

    /// What keeps stacks whole after `changes`: stacked walls follow members that were moved, copied members
    /// make a new stacked wall, members follow their stacked walls, and the members of a deleted stack go.
    pub(crate) fn stack_plan(&self, changes: &[Change]) -> Vec<Change> {
        let touches = changes.iter().any(|c| {
            matches!(c.after.as_ref().or(c.before.as_ref()), Some(Element::Wall(_) | Element::StackedWall(_) | Element::StackedWallType(_) | Element::WallType(_) | Element::Level(_)))
        });
        if !touches {
            return vec![];
        }
        let mut parents: BTreeMap<Id, StackedWall> = self.iter().filter_map(|(id, e)| match e { Element::StackedWall(s) => Some((id, s.clone())), _ => None }).collect();
        let members: Vec<(Id, Wall)> = self.iter().filter_map(|(id, e)| match e { Element::Wall(w) if w.stack.is_some() => Some((id, w.clone())), _ => None }).collect();
        if parents.is_empty() && members.is_empty() {
            return vec![];
        }
        let mut out = vec![];
        let mut next = self.next_id;
        let parent_changed: BTreeSet<Id> = changes.iter().filter(|c| matches!(c.after, Some(Element::StackedWall(_)))).map(|c| c.id).collect();
        // members reassigned to a new stacked wall (copies)
        let mut moved_to: BTreeMap<Id, StackSlot> = BTreeMap::new();

        // a member moved or flipped by itself carries its stack; copied members make a new one
        let mut copies: Vec<((Id, i64, i64, i64, i64), Id, StackedWall)> = vec![];
        let mut synced: BTreeSet<Id> = BTreeSet::new();
        for c in changes {
            let Some(Element::Wall(w)) = &c.after else { continue };
            let Some(slot) = w.stack else { continue };
            let Some(orig) = parents.get(&slot.parent).cloned() else { continue };
            match &c.before {
                Some(Element::Wall(b)) if b.stack == w.stack => {
                    let moved = b.start != w.start || b.end != w.end || b.curve != w.curve || b.flipped != w.flipped;
                    if moved && !parent_changed.contains(&slot.parent) && synced.insert(slot.parent) {
                        let n = self.stack_from_member(&orig, w, slot.index);
                        parents.insert(slot.parent, n);
                    }
                }
                None => {
                    // a copy: the members copied together (same place) share one new stacked wall
                    let n = self.stack_from_member(&orig, w, slot.index);
                    let r = |v: f64| (v * 10.0).round() as i64;
                    let key = (slot.parent, r(n.start.x), r(n.start.y), r(n.end.x), r(n.end.y));
                    let pid = match copies.iter().find(|(k, _, _)| *k == key) {
                        Some((_, pid, _)) => *pid,
                        None => {
                            let pid = next;
                            next += 1;
                            let mut n = n;
                            n.pinned = false;
                            n.mark.clear();
                            n.ifc.guid = crate::element::new_ifc_guid();
                            copies.push((key, pid, n));
                            pid
                        }
                    };
                    moved_to.insert(c.id, StackSlot { parent: pid, index: slot.index });
                }
                _ => {}
            }
        }
        for (_, pid, n) in &copies {
            out.push(Change { id: *pid, before: None, after: Some(Element::StackedWall(n.clone())) });
        }
        for (id, s) in &parents {
            if let Some(Element::StackedWall(o)) = self.get(*id) {
                if o != s {
                    out.push(Change { id: *id, before: Some(Element::StackedWall(o.clone())), after: Some(Element::StackedWall(s.clone())) });
                }
            }
        }
        for (_, pid, n) in copies {
            parents.insert(pid, n);
        }

        // the members each stack wants, laid over the members it has
        let mut have: BTreeMap<Id, BTreeMap<usize, (Id, Wall)>> = BTreeMap::new();
        let mut orphans = vec![];
        for (id, w) in &members {
            let slot = moved_to.get(id).copied().or(w.stack).unwrap();
            let slots = have.entry(slot.parent).or_default();
            if !parents.contains_key(&slot.parent) || slots.contains_key(&slot.index) {
                orphans.push((*id, w.clone()));
            } else {
                slots.insert(slot.index, (*id, w.clone()));
            }
        }
        for (pid, s) in &parents {
            let slots = have.remove(pid).unwrap_or_default();
            let old: BTreeMap<usize, Wall> = slots.iter().map(|(i, (_, w))| (*i, w.clone())).collect();
            let wants = self.stack_wants(*pid, s, &old);
            for (i, want) in wants.iter().enumerate() {
                match (slots.get(&i), want) {
                    (Some((id, w)), Some(n)) => {
                        if n != w {
                            out.push(Change { id: *id, before: Some(Element::Wall(w.clone())), after: Some(Element::Wall(n.clone())) });
                        }
                    }
                    (None, Some(n)) => {
                        let mut n = n.clone();
                        n.ifc.guid = crate::element::new_ifc_guid();
                        out.push(Change { id: next, before: None, after: Some(Element::Wall(n)) });
                        next += 1;
                    }
                    (Some((id, w)), None) => out.push(Change { id: *id, before: Some(Element::Wall(w.clone())), after: None }),
                    (None, None) => {}
                }
            }
            for (i, (id, w)) in &slots {
                if *i >= wants.len() {
                    out.push(Change { id: *id, before: Some(Element::Wall(w.clone())), after: None });
                }
            }
        }
        for (id, w) in orphans {
            out.push(Change { id, before: Some(Element::Wall(w)), after: None });
        }
        out
    }

    /// The starter stacked type: brick veneer on a blockwork base course, their outside faces in line.
    pub fn ensure_stacked_wall_types(&mut self) {
        if !self.stacked_wall_types().is_empty() {
            return;
        }
        let find = |n: &str| self.wall_types().into_iter().find(|(_, t)| t.name == n).map(|(i, _)| i);
        let (Some(top), Some(base)) = (find("Brick Veneer"), find("Blockwork 190")) else { return };
        let t = StackedWallType {
            name: "Brick Veneer on Block Base".into(),
            members: vec![
                StackMember { wall_type: top, height_mm: 0.0, variable: true, offset_mm: 0.0, flip: false },
                StackMember { wall_type: base, height_mm: 600.0, variable: false, offset_mm: 0.0, flip: false },
            ],
            offset_basis: LocationLine::FinishFaceExterior,
            sample_height_mm: 6000.0,
            function: WallFunction::Exterior,
            info: TypeInfo::default(),
        };
        let _ = self.transact("Stacked wall types", |tx| Ok(tx.add(Element::StackedWallType(t))));
    }

    // ---- commands ------------------------------------------------------------------------------------------

    /// Place a stacked wall along `w`'s line with `w`'s constraints. Returns the stacked wall's id.
    pub fn add_stacked_wall(&mut self, stacked_type: Id, w: &Wall) -> Result<Id, String> {
        let t = self.stacked_wall_type(stacked_type).ok_or("no such stacked wall type")?;
        t.check(self)?;
        let s = StackedWall::from_wall(stacked_type, w);
        self.transact("Stacked Wall", |tx| Ok(tx.add(Element::StackedWall(s))))
    }

    pub fn patch_stacked_wall(&mut self, id: Id, patch: &serde_json::Value) -> Result<(), String> {
        let s = self.stacked_wall(id).ok_or("no such stacked wall")?.clone();
        let n: StackedWall = crate::doc::apply_patch(&s, patch)?;
        if s.pinned && n.pinned && (n.start != s.start || n.end != s.end || n.curve != s.curve) {
            return Err("The wall is pinned: unpin it to move it.".into());
        }
        if self.stacked_wall_type(n.stacked_type).is_none() {
            return Err("no such stacked wall type".into());
        }
        if self.level(n.base_level).is_none() || n.top_level.is_some_and(|t| self.level(t).is_none()) {
            return Err("no such level".into());
        }
        if self.stack_total_height(&n) <= 0.0 {
            return Err("The wall's top is below its base.".into());
        }
        self.transact("Stacked Wall properties", |tx| tx.update(id, Element::StackedWall(n)))
    }

    pub fn patch_stacked_wall_type(&mut self, id: Id, patch: &serde_json::Value) -> Result<(), String> {
        let t = self.stacked_wall_type(id).ok_or("no such stacked wall type")?.clone();
        let n: StackedWallType = crate::doc::apply_patch(&t, patch)?;
        n.check(self)?;
        if n.name.trim().is_empty() {
            return Err("A type needs a name.".into());
        }
        if self.stacked_wall_types().iter().any(|(o, x)| *o != id && x.name == n.name) || self.wall_types().iter().any(|(_, x)| x.name == n.name) {
            return Err(format!("A wall type called {} already exists.", n.name));
        }
        self.transact("Stacked wall type", |tx| tx.update(id, Element::StackedWallType(n)))
    }

    pub fn duplicate_stacked_wall_type(&mut self, id: Id, name: &str) -> Result<Id, String> {
        let mut t = self.stacked_wall_type(id).ok_or("no such stacked wall type")?.clone();
        if self.stacked_wall_types().iter().any(|(_, x)| x.name == name) || self.wall_types().iter().any(|(_, x)| x.name == name) {
            return Err(format!("A wall type called {name} already exists."));
        }
        t.name = name.to_string();
        self.transact("Duplicate type", |tx| Ok(tx.add(Element::StackedWallType(t))))
    }

    /// A member, or its stacked wall, given another type. A stacked type changes the whole stack's type; a basic
    /// type breaks the stack up and gives this member the stack's full height. A basic wall given a stacked type
    /// becomes the bottom of a new stack.
    pub fn set_stack_type(&mut self, id: Id, type_id: Id) -> Result<Id, String> {
        let parent = match self.get(id) {
            Some(Element::StackedWall(_)) => Some(id),
            Some(Element::Wall(w)) => w.stack.map(|s| s.parent),
            _ => return Err("not a wall".into()),
        };
        match (parent, self.stacked_wall_type(type_id).is_some()) {
            (Some(p), true) => {
                self.patch_stacked_wall(p, &serde_json::json!({ "stacked_type": type_id }))?;
                Ok(p)
            }
            (Some(p), false) => {
                let s = self.stacked_wall(p).ok_or("no such stacked wall")?.clone();
                let keep = if id == p { self.stack_members(p).last().map(|(_, m)| *m).ok_or("the stack has no walls")? } else { id };
                let others: Vec<Id> = self.stack_members(p).into_iter().map(|(_, m)| m).filter(|m| *m != keep).collect();
                self.grouped("Change wall type", |d| {
                    d.break_up_stack(p)?;
                    let Some(Element::Wall(w)) = d.get(keep).cloned() else { return Err("no such wall".into()) };
                    let mut w = w;
                    (w.start, w.end, w.curve) = (s.start, s.end, s.curve.clone());
                    (w.base_level, w.base_offset_mm, w.top_level, w.top_offset_mm, w.height_mm, w.flipped) =
                        (s.base_level, s.base_offset_mm, s.top_level, s.top_offset_mm, s.height_mm, s.flipped);
                    w.wall_type = type_id;
                    d.transact("Change wall type", |tx| tx.update(keep, Element::Wall(w)))?;
                    if !others.is_empty() {
                        d.delete_items(&others)?;
                    }
                    Ok(keep)
                })
            }
            (None, true) => {
                let Some(Element::Wall(w)) = self.get(id).cloned() else { return Err("not a wall".into()) };
                if self.curtain_of(&w).is_some() {
                    return Err("A curtain wall cannot become a stacked wall.".into());
                }
                let t = self.stacked_wall_type(type_id).unwrap().clone();
                t.check(self)?;
                let bottom = t.members.len() - 1;
                let s = StackedWall::from_wall(type_id, &w);
                self.transact("Change wall type", |tx| {
                    let p = tx.add(Element::StackedWall(s));
                    let mut w = w;
                    w.stack = Some(StackSlot { parent: p, index: bottom });
                    tx.update(id, Element::Wall(w))?;
                    Ok(p)
                })
            }
            (None, false) => Err("not a stacked wall".into()),
        }
    }

    /// Break Up: the members become walls of their own and the stacked wall goes.
    pub fn break_up_stack(&mut self, id: Id) -> Result<Vec<Id>, String> {
        let p = match self.get(id) {
            Some(Element::StackedWall(_)) => id,
            Some(Element::Wall(w)) => w.stack.map(|s| s.parent).ok_or("not part of a stacked wall")?,
            _ => return Err("not a stacked wall".into()),
        };
        let s = self.stacked_wall(p).ok_or("no such stacked wall")?;
        if s.pinned {
            return Err("The wall is pinned: unpin it first.".into());
        }
        self.release_stack(p)
    }

    /// The stacked wall goes and its members become walls of their own.
    pub(crate) fn release_stack(&mut self, p: Id) -> Result<Vec<Id>, String> {
        let members = self.stack_members(p);
        let walls: Vec<(Id, Wall)> = members.iter().filter_map(|(_, m)| match self.get(*m) { Some(Element::Wall(w)) => Some((*m, w.clone())), _ => None }).collect();
        let ids: Vec<Id> = walls.iter().map(|(m, _)| *m).collect();
        self.transact("Break Up", |tx| {
            for (m, mut w) in walls {
                w.stack = None;
                tx.update(m, Element::Wall(w))?;
            }
            tx.remove(p)?;
            Ok(())
        })?;
        Ok(ids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::Document;

    pub(crate) fn stack_type(d: &mut Document) -> Id {
        let wts = d.wall_types();
        let (a, b) = (wts[0].0, wts[1].0);
        d.transact("t", |tx| {
            Ok(tx.add(Element::StackedWallType(StackedWallType {
                name: "Stack".into(),
                members: vec![
                    StackMember { wall_type: a, height_mm: 0.0, variable: true, offset_mm: 0.0, flip: false },
                    StackMember { wall_type: b, height_mm: 900.0, variable: false, offset_mm: 50.0, flip: false },
                ],
                offset_basis: LocationLine::WallCentreline,
                sample_height_mm: 6000.0,
                function: WallFunction::Exterior,
                info: TypeInfo::default(),
            })))
        })
        .unwrap()
    }

    fn level(d: &Document) -> Id {
        d.levels()[0].0
    }

    #[test]
    fn a_stacked_wall_builds_its_members_and_they_move_together() {
        let mut d = Document::new_project();
        let st = stack_type(&mut d);
        let lv = level(&d);
        let w = Wall::new(d.wall_types()[0].0, lv, Point::new(0.0, 0.0), Point::new(5000.0, 0.0), 3000.0);
        let p = d.add_stacked_wall(st, &w).unwrap();
        let m = d.stack_members(p);
        assert_eq!(m.len(), 2);
        let wall = |d: &Document, id: Id| match d.get(id) { Some(Element::Wall(w)) => w.clone(), _ => panic!() };
        let (top, bottom) = (wall(&d, m[0].1), wall(&d, m[1].1));
        assert!((bottom.height_mm - 900.0).abs() < 1e-6 && bottom.base_offset_mm.abs() < 1e-6);
        assert!((top.height_mm - 2100.0).abs() < 1e-6 && (top.base_offset_mm - 900.0).abs() < 1e-6);
        // the bottom one sits 50 to the exterior (left, +y)
        assert!((bottom.start.y - 50.0).abs() < 1e-6 && top.start.y.abs() < 1e-6);

        // moving the top member moves the stack, and the bottom follows
        d.transform_elements(&[m[0].1], crate::edit::Xform::Move { dx: 0.0, dy: 1000.0 }, Default::default()).unwrap();
        assert!((d.stacked_wall(p).unwrap().start.y - 1000.0).abs() < 1e-6);
        assert!((wall(&d, m[1].1).start.y - 1050.0).abs() < 1e-6);

        // a taller stack grows the Variable member
        d.patch_stacked_wall(p, &serde_json::json!({ "height_mm": 4000.0 })).unwrap();
        assert!((wall(&d, m[0].1).height_mm - 3100.0).abs() < 1e-6);
        // undo takes the members back with it
        d.undo().unwrap();
        assert!((wall(&d, m[0].1).height_mm - 2100.0).abs() < 1e-6);
    }

    #[test]
    fn deleting_a_member_deletes_the_stack_and_break_up_frees_them() {
        let mut d = Document::new_project();
        let st = stack_type(&mut d);
        let lv = level(&d);
        let w = Wall::new(d.wall_types()[0].0, lv, Point::new(0.0, 0.0), Point::new(5000.0, 0.0), 3000.0);
        let p = d.add_stacked_wall(st, &w).unwrap();
        let m = d.stack_members(p);
        d.delete_items(&[m[1].1]).unwrap();
        assert!(d.get(p).is_none() && d.get(m[0].1).is_none());

        let p = d.add_stacked_wall(st, &w).unwrap();
        let ids = d.break_up_stack(p).unwrap();
        assert_eq!(ids.len(), 2);
        assert!(d.get(p).is_none());
        assert!(ids.iter().all(|i| d.stack_of(*i).is_none()));

        // a basic wall given the stacked type becomes the stack's bottom wall, then a basic type breaks it up
        let wid = d.add_wall_with(w.clone()).unwrap();
        let p = d.set_stack_type(wid, st).unwrap();
        assert_eq!(d.stack_members(p).len(), 2);
        assert_eq!(d.stack_members(p)[1].1, wid);
        let bt = d.wall_types()[2].0;
        let keep = d.set_stack_type(wid, bt).unwrap();
        assert_eq!(keep, wid);
        assert!(d.get(p).is_none());
        let Some(Element::Wall(k)) = d.get(wid) else { panic!() };
        assert!(k.stack.is_none() && (k.height_mm - 3000.0).abs() < 1e-6 && k.start.y.abs() < 1e-6);
    }

    #[test]
    fn copying_a_member_copies_the_stack() {
        let mut d = Document::new_project();
        let st = stack_type(&mut d);
        let lv = level(&d);
        let w = Wall::new(d.wall_types()[0].0, lv, Point::new(0.0, 0.0), Point::new(5000.0, 0.0), 3000.0);
        let p = d.add_stacked_wall(st, &w).unwrap();
        let m = d.stack_members(p);
        let opt = crate::edit::EditOptions { copy: true, ..Default::default() };
        d.transform_elements(&[m[0].1], crate::edit::Xform::Move { dx: 0.0, dy: 3000.0 }, opt).unwrap();
        let stacks: Vec<Id> = d.iter().filter(|(_, e)| matches!(e, Element::StackedWall(_))).map(|(i, _)| i).collect();
        assert_eq!(stacks.len(), 2);
        let q = *stacks.iter().find(|i| **i != p).unwrap();
        assert_eq!(d.stack_members(q).len(), 2);
        assert!((d.stacked_wall(q).unwrap().start.y - 3000.0).abs() < 1e-6);
        assert_eq!(d.stack_members(p).len(), 2);
    }
}
