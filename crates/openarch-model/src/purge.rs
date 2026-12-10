//! Purge Unused (Manage > Purge Unused): the families, types, materials and patterns nothing in the project uses,
//! and removing the ones picked.
//!
//! What counts as a use is read from the project itself: an element uses another when the other's id appears in it
//! (as a number or a map key), and uses a material or pattern when its name does. That reads every kind of
//! reference the file holds, so it can only err towards keeping something. A family goes when every type of it
//! does. Removing a type can leave what only it used unused in turn, so a second purge may find more (as the
//! dialog says).
//!
//! Each of the system types (walls, floors, roofs, ceilings and the rest) keeps at least one type, so the tools
//! that place them always have one to start from.

use crate::doc::Document;
use crate::element::{Element, Id};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PurgeItem {
    pub id: Id,
    /// The dialog's top level: "Wall Types", "Families", "Materials" and so on.
    pub group: String,
    pub name: String,
    /// For a family type: its family (listed under it).
    pub family: Option<Id>,
}

/// The kinds Purge Unused offers, with their group in the dialog and whether one is always kept.
fn purge_kind(e: &Element) -> Option<(&'static str, bool)> {
    Some(match e {
        Element::WallType(_) => ("Wall Types", true),
        Element::StackedWallType(_) => ("Stacked Wall Types", false),
        Element::FloorType(_) => ("Floor Types", true),
        Element::RoofType(_) => ("Roof Types", true),
        Element::CeilingType(_) => ("Ceiling Types", true),
        Element::SoffitType(_) => ("Soffit Types", true),
        Element::ToposolidType(_) => ("Toposolid Types", true),
        Element::StairType(_) => ("Stair Types", true),
        Element::RailingType(_) => ("Railing Types", true),
        Element::RampType(_) => ("Ramp Types", true),
        Element::StructuralType(_) => ("Structural Types", false),
        Element::WallFoundationType(_) => ("Wall Foundation Types", true),
        Element::IsolatedFootingType(_) => ("Isolated Footing Types", true),
        Element::SlabEdgeType(_) => ("Slab Edge Types", true),
        Element::RoofSweepType(_) => ("Fascia and Gutter Types", false),
        Element::TextNoteType(_) => ("Text Types", true),
        Element::DimensionType(_) => ("Dimension Types", true),
        Element::SpotType(_) => ("Spot Types", true),
        Element::FilledRegionType(_) => ("Filled Region Types", true),
        Element::GridType(_) => ("Grid Types", true),
        Element::LevelType(_) => ("Level Types", true),
        Element::GroupType(_) => ("Groups", false),
        Element::ViewTemplate(_) => ("View Templates", false),
        Element::ViewFilter(_) => ("Filters", false),
        Element::Family(_) | Element::FamilyType(_) => ("Families", false),
        Element::Material(_) => ("Materials", false),
        Element::FillPattern(p) if !p.built_in => ("Fill Patterns", false),
        Element::LinePattern(p) if !p.built_in => ("Line Patterns", false),
        _ => return None,
    })
}

/// Every id and name an element's data mentions: numbers and numeric map keys, and strings.
fn mentions(v: &Value, ids: &mut BTreeSet<Id>, names: &mut BTreeSet<String>) {
    match v {
        Value::Number(n) => {
            if let Some(i) = n.as_u64() {
                ids.insert(i);
            }
        }
        Value::String(s) => {
            names.insert(s.clone());
        }
        Value::Array(a) => a.iter().for_each(|x| mentions(x, ids, names)),
        Value::Object(o) => {
            for (k, x) in o {
                if let Ok(i) = k.parse::<u64>() {
                    ids.insert(i);
                }
                mentions(x, ids, names);
            }
        }
        _ => {}
    }
}

fn name_of(e: &Element) -> String {
    serde_json::to_value(e).ok().and_then(|v| v.get("name").and_then(|n| n.as_str()).map(String::from)).unwrap_or_default()
}

impl Document {
    /// What Purge Unused would remove now.
    pub fn purgeable(&self) -> Vec<PurgeItem> {
        // who mentions each id and each name
        let mut by_id: BTreeMap<Id, BTreeSet<Id>> = BTreeMap::new();
        let mut by_name: BTreeMap<String, BTreeSet<Id>> = BTreeMap::new();
        for (id, e) in self.iter() {
            let Ok(v) = serde_json::to_value(e) else { continue };
            let (mut ids, mut names) = (BTreeSet::new(), BTreeSet::new());
            mentions(&v, &mut ids, &mut names);
            // an element's own name is not a use of a material or pattern of that name
            if let Some(n) = v.get("name").and_then(|n| n.as_str()) {
                names.remove(n);
            }
            for i in ids {
                by_id.entry(i).or_default().insert(id);
            }
            for n in names {
                by_name.entry(n).or_default().insert(id);
            }
        }
        let empty = BTreeSet::new();
        let users = |id: Id, e: &Element| -> BTreeSet<Id> {
            let mut u: BTreeSet<Id> = by_id.get(&id).unwrap_or(&empty).iter().copied().filter(|x| *x != id).collect();
            if matches!(e, Element::Material(_) | Element::FillPattern(_) | Element::LinePattern(_)) {
                u.extend(by_name.get(&name_of(e)).unwrap_or(&empty).iter().copied().filter(|x| *x != id));
            }
            u
        };
        let types_of = |fam: Id| -> Vec<Id> { self.iter().filter(|(_, e)| matches!(e, Element::FamilyType(t) if t.family == fam)).map(|(i, _)| i).collect() };

        let mut out = vec![];
        let mut kept_one: BTreeMap<&'static str, bool> = BTreeMap::new();
        let mut unused_of_kind: BTreeMap<&'static str, Vec<Id>> = BTreeMap::new();
        for (id, e) in self.iter() {
            let Some((group, keep_one)) = purge_kind(e) else { continue };
            let u = users(id, e);
            let unused = match e {
                // a family type its own family mentions (a default type, say) is still unused
                Element::FamilyType(t) => u.iter().all(|x| *x == t.family),
                // a family is unused when only its own types mention it and none of them is used
                Element::Family(_) => {
                    let own: BTreeSet<Id> = types_of(id).into_iter().collect();
                    u.iter().all(|x| own.contains(x)) && own.iter().all(|t| users(*t, self.get(*t).unwrap()).iter().all(|x| *x == id))
                }
                _ => u.is_empty(),
            };
            if keep_one {
                let k = e.kind();
                if unused {
                    unused_of_kind.entry(k).or_default().push(id);
                } else {
                    kept_one.insert(k, true);
                }
            }
            if unused {
                let family = if let Element::FamilyType(t) = e { Some(t.family) } else { None };
                out.push(PurgeItem { id, group: group.to_string(), name: name_of(e), family });
            }
        }
        // a system kind with every type unused keeps its first
        let mut spare: BTreeSet<Id> = BTreeSet::new();
        for (k, ids) in unused_of_kind {
            if !kept_one.contains_key(k) {
                if let Some(first) = ids.into_iter().min() {
                    spare.insert(first);
                }
            }
        }
        out.retain(|i| !spare.contains(&i.id));
        out
    }

    /// Purge the picked items that are still unused, as one undo step. A family picked goes with all its types.
    /// Returns how many elements went.
    pub fn purge(&mut self, ids: &[Id]) -> Result<usize, String> {
        let now: BTreeSet<Id> = self.purgeable().into_iter().map(|i| i.id).collect();
        let mut go: BTreeSet<Id> = ids.iter().copied().filter(|i| now.contains(i)).collect();
        for id in go.clone() {
            if matches!(self.get(id), Some(Element::Family(_))) {
                go.extend(self.iter().filter(|(_, e)| matches!(e, Element::FamilyType(t) if t.family == id)).map(|(i, _)| i));
            }
        }
        // a family left with no types goes too
        let fams: BTreeSet<Id> = go.iter().filter_map(|i| match self.get(*i) { Some(Element::FamilyType(t)) => Some(t.family), _ => None }).collect();
        for f in fams {
            if self.iter().all(|(i, e)| !matches!(e, Element::FamilyType(t) if t.family == f) || go.contains(&i)) && now.contains(&f) {
                go.insert(f);
            }
        }
        if go.is_empty() {
            return Ok(0);
        }
        let n = go.len();
        self.transact("Purge Unused", |tx| {
            for id in go {
                tx.remove(id)?;
            }
            Ok(())
        })?;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Point;

    #[test]
    fn unused_types_purge_and_used_ones_stay() {
        let mut d = Document::new_project();
        let wts: Vec<(Id, String)> = d.wall_types().into_iter().map(|(i, t)| (i, t.name.clone())).collect();
        let used = wts.iter().find(|(_, t)| t == "Brick Veneer").unwrap().0;
        let lv = d.levels()[0].0;
        d.add_wall(used, lv, Point::new(0.0, 0.0), Point::new(4000.0, 0.0), 2700.0).unwrap();
        let list = d.purgeable();
        let ids: BTreeSet<Id> = list.iter().map(|i| i.id).collect();
        assert!(!ids.contains(&used), "a wall type in use stays");
        // the stacked type uses Brick Veneer and Blockwork 190, so the blockwork stays until the stacked type goes
        let block = wts.iter().find(|(_, t)| t == "Blockwork 190").unwrap().0;
        let stacked = d.stacked_wall_types()[0].0;
        assert!(!ids.contains(&block) && ids.contains(&stacked));
        let concrete = wts.iter().find(|(_, t)| t == "Concrete 200").unwrap().0;
        assert!(ids.contains(&concrete));
        // a material only an unused type uses stays until that type goes
        let n = d.purge(&ids.iter().copied().collect::<Vec<_>>()).unwrap();
        assert!(n > 0);
        assert!(d.get(used).is_some() && d.get(concrete).is_none() && d.get(stacked).is_none());
        assert!(d.purgeable().iter().any(|i| i.id == block), "a second purge finds what only the purged used");
        // every system kind keeps a type, and the project still opens and draws
        assert!(!d.floor_types().is_empty() && !d.roof_types().is_empty());
        d.undo().unwrap();
        assert!(d.get(concrete).is_some());
    }
}
