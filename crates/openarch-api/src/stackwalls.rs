//! Stacked walls: their Properties (shown for any of their member walls), their types and Break Up.

use crate::props::{boolean, dialog, enum_select, group, name_of, nest, num, ro, select, text};
use crate::{id_of, Res, Session};
use openarch_model::element::{Element, Id};
use openarch_model::stackwall::{StackedWall, StackedWallType};
use openarch_model::Document;
use serde_json::{json, Value};

impl Session {
    pub(crate) fn handle_stacked_walls(&mut self, method: &str, p: &Value) -> Option<Res> {
        Some(match method {
            // { id: the stacked wall or one of its members, patch }
            "patch_stacked_wall" => (|| {
                let id = id_of(p, "id")?;
                let id = self.doc.stack_of(id).unwrap_or(id);
                self.doc.patch_stacked_wall(id, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            })(),
            "patch_stacked_wall_type" => (|| {
                self.doc.patch_stacked_wall_type(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            })(),
            "duplicate_stacked_wall_type" => (|| Ok(json!({ "id": self.doc.duplicate_stacked_wall_type(id_of(p, "id")?, p["name"].as_str().ok_or("missing name")?)? })))(),
            // Break Up: { id: the stacked wall or a member } -> { ids: the walls it leaves }
            "break_up_stack" => (|| Ok(json!({ "ids": self.doc.break_up_stack(id_of(p, "id")?)? })))(),
            _ => return None,
        })
    }
}

/// The stacked wall's Properties, for itself or for `shown` (a member picked in a view, whose id the selection keeps).
pub(crate) fn props(d: &Document, id: Id, s: &StackedWall, shown: Id) -> Value {
    let t = d.stacked_wall_type(s.stacked_type);
    let levels = d.levels();
    let level_opts = |current: Option<Id>, path: &str, prefix: &str| -> Vec<(String, Value, bool)> {
        levels.iter().map(|(lid, l)| (format!("{prefix}{}", l.name), nest(path, json!(lid)), current == Some(*lid))).collect()
    };
    let has_top = s.top_level.is_some();
    let free = !s.pinned;
    let members = d.stack_members(id);
    let len = members.first().and_then(|(_, m)| match d.get(*m) { Some(Element::Wall(w)) => Some(w.length()), _ => None }).unwrap_or(0.0);
    let area: f64 = members.iter().filter_map(|(_, m)| match d.get(*m) { Some(Element::Wall(w)) => Some((w.length() * w.height_mm - d.wall_opening_area(*m)) / 1e6), _ => None }).sum();
    json!({
        "id": shown, "kind": "Wall", "stack": id, "type_id": s.stacked_type,
        "title": format!("Stacked Wall: {}", t.map_or("?", |t| t.name.as_str())),
        "target": { "method": "patch_stacked_wall", "id": id },
        "groups": [
            group("Constraints", vec![
                boolean("Flipped", "flipped", s.flipped, free),
                boolean("Pinned", "pinned", s.pinned, true),
                select("Base Constraint", level_opts(Some(s.base_level), "base_level", "")),
                num("Base Offset", "base_offset_mm", s.base_offset_mm, free),
                select("Top Constraint", {
                    let mut o = vec![("Unconnected".to_string(), nest("top_level", Value::Null), !has_top)];
                    o.extend(level_opts(s.top_level, "top_level", "Up to level: "));
                    o
                }),
                num("Unconnected Height", "height_mm", s.height_mm, free && !has_top),
                num("Top Offset", "top_offset_mm", s.top_offset_mm, free && has_top),
                boolean("Room Bounding", "room_bounding", s.room_bounding, true),
            ]),
            group("Structural", vec![
                boolean("Structural", "structural", s.structural, true),
                if s.structural {
                    enum_select("Structural Usage", "structural_usage", &name_of(&s.structural_usage), &[
                        ("bearing", "Bearing"), ("shear", "Shear"), ("structural_combination", "Structural combination"), ("non_bearing", "Non-bearing"),
                    ])
                } else {
                    ro("Structural Usage", "Non-bearing")
                },
            ]),
            group("Dimensions", vec![ro("Length", format!("{len:.0}")), ro("Area", format!("{area:.3} m\u{b2}"))]),
            group("Identity Data", vec![text("Comments", "comments", &s.comments), text("Mark", "mark", &s.mark)]),
        ],
    })
}

const BASES: [(&str, &str); 6] = [
    ("wall_centreline", "Wall Centerline"),
    ("core_centreline", "Core Centerline"),
    ("finish_face_exterior", "Finish Face: Exterior"),
    ("finish_face_interior", "Finish Face: Interior"),
    ("core_face_exterior", "Core Face: Exterior"),
    ("core_face_interior", "Core Face: Interior"),
];

/// Type Properties of a stacked wall type. Edit Structure opens the members table (`members`, with the basic wall
/// types each may be in `wall_types`).
pub(crate) fn type_props(d: &Document, id: Id, t: &StackedWallType) -> Value {
    let wall_types: Vec<Value> = d.wall_types().iter().filter(|(_, x)| x.curtain.is_none()).map(|(i, x)| json!({ "id": i, "name": x.name, "thickness_mm": x.thickness_mm() })).collect();
    let fixed: f64 = t.members.iter().filter(|m| !m.variable).map(|m| m.height_mm).sum();
    json!({
        "id": id, "kind": "StackedWallType", "title": t.name, "family": "Stacked Wall",
        "siblings": d.stacked_wall_types().iter().map(|(i, x)| json!({ "id": i, "name": x.name })).collect::<Vec<_>>(),
        "patch": "patch_stacked_wall_type", "duplicate": "duplicate_stacked_wall_type",
        "members": t.members, "offset_basis": t.offset_basis, "sample_height_mm": t.sample_height_mm,
        "wall_types": wall_types, "bases": BASES.iter().map(|(v, l)| json!({ "value": v, "label": l })).collect::<Vec<_>>(),
        "groups": [
            group("Construction", vec![
                dialog("Structure", "stack_assembly", "Edit..."),
                enum_select("Offset", "offset_basis", &name_of(&t.offset_basis), &BASES),
                ro("Fixed Height", format!("{fixed:.0}")),
                ro("Width", format!("{:.0}", t.thickness_mm(d))),
            ]),
            group("Identity Data", vec![
                text("Type Name", "name", &t.name),
                text("Keynote", "info.keynote", &t.info.keynote),
                text("Type Comments", "info.type_comments", &t.info.type_comments),
                text("Description", "info.description", &t.info.description),
            ]),
        ],
    })
}

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::{json, Value};

    fn call(s: &mut Session, m: &str, p: Value) -> Value {
        s.handle(m, &p).unwrap_or_else(|e| panic!("{m} failed: {e}"))
    }

    #[test]
    fn a_stacked_wall_is_drawn_with_the_wall_tool_and_shows_as_one() {
        let mut s = Session::new();
        let info = call(&mut s, "doc_info", json!({}));
        let st = info["wall_types"].as_array().unwrap().iter().find(|t| t["stacked"] == true).expect("a starter stacked type")["id"].as_u64().unwrap();
        let level = info["levels"][0]["id"].as_u64().unwrap();
        let p = call(&mut s, "add_wall", json!({ "type_id": st, "level_id": level, "start": [0, 0], "end": [6000, 0], "height_mm": 3000 }))["id"].as_u64().unwrap();
        let members = s.doc.stack_members(p);
        assert_eq!(members.len(), 2);
        let bottom = members[1].1;
        // a member shows the stacked wall's Properties, and edits go to the stacked wall
        let d = call(&mut s, "describe", json!({ "id": bottom }));
        assert!(d["title"].as_str().unwrap().starts_with("Stacked Wall"));
        assert_eq!(d["id"].as_u64(), Some(bottom));
        call(&mut s, d["target"]["method"].as_str().unwrap(), json!({ "id": d["target"]["id"], "patch": { "height_mm": 3600.0 } }));
        let top = match s.doc.get(members[0].1) { Some(openarch_model::element::Element::Wall(w)) => w.height_mm, _ => 0.0 };
        assert!((top - 3000.0).abs() < 1e-6);
        // the plan draws both members as walls; the type's Edit Structure lists them
        let t = call(&mut s, "describe_any_type", json!({ "id": st }));
        assert_eq!(t["members"].as_array().unwrap().len(), 2);
        let mut ms = t["members"].clone();
        ms[1]["height_mm"] = json!(900.0);
        call(&mut s, "patch_stacked_wall_type", json!({ "id": st, "patch": { "members": ms } }));
        let h = match s.doc.get(bottom) { Some(openarch_model::element::Element::Wall(w)) => w.height_mm, _ => 0.0 };
        assert!((h - 900.0).abs() < 1e-6);
        let dup = call(&mut s, "duplicate_stacked_wall_type", json!({ "id": st, "name": "Other stack" }))["id"].as_u64().unwrap();
        call(&mut s, "set_wall_type", json!({ "id": bottom, "type_id": dup }));
        assert_eq!(s.doc.stacked_wall(p).unwrap().stacked_type, dup);
        let ids = call(&mut s, "break_up_stack", json!({ "id": bottom }))["ids"].as_array().unwrap().len();
        assert_eq!(ids, 2);
        assert!(s.doc.get(p).is_none());
    }
}
