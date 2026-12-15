//! Callouts: the commands that draw and change them, what a plan, section or elevation draws for the callouts in it,
//! and a callout's Properties. The model is crates/openarch-model/src/callout.rs.
use serde_json::{json, Value};

use openarch_model::callout::Callout;
use openarch_model::{Document, Id};

use crate::graphics::{style_for, Hint};
use crate::props::{boolean, group, nest, num, ro, select};
use crate::{id_of, point_of, Res, Session};

/// Points arrive as [x, y]; the model stores {x, y}.
fn patch_points(patch: &mut Value) -> Result<(), String> {
    for key in ["min", "max", "head", "elbow"] {
        match patch.get(key).cloned() {
            Some(Value::Null) | None => {}
            Some(v) => {
                let p = point_of(&v)?;
                patch[key] = json!({ "x": p.x, "y": p.y });
            }
        }
    }
    if let Some(Value::Array(pts)) = patch.get("sketch").cloned() {
        let pts: Result<Vec<Value>, String> = pts.iter().map(|v| point_of(v).map(|p| json!({ "x": p.x, "y": p.y }))).collect();
        patch["sketch"] = Value::Array(pts?);
    }
    Ok(())
}

/// Where a callout's head sits when it has not been moved: just outside the box's top right corner, 8 mm away on
/// the parent's paper.
fn head_of(c: &Callout, scale: f64) -> [f64; 2] {
    let off = 8.0 * scale;
    c.head.map_or([c.max.x + off, c.max.y + off], |p| [p.x, p.y])
}

/// The callouts drawn in a view, in its drawing coordinates (plan x, y or elevation u, z).
pub(crate) fn drawing(d: &Document, view: Id) -> Value {
    let Some(v) = d.view(view) else { return json!({ "callouts": [] }) };
    let settings = d.effective_settings(view).unwrap_or_default();
    if settings.overrides.annotation.get("Callouts").is_some_and(|o| !o.visible) {
        return json!({ "callouts": [] });
    }
    let scale = settings.scale.max(1) as f64;
    let callouts: Vec<Value> = d
        .callouts_in(view)
        .into_iter()
        .filter(|(id, _)| !v.hidden_elements.contains(id))
        .filter_map(|(id, c)| {
            let style = style_for(d, &settings, "Callouts", None, v.element_overrides.get(&id), "normal", &Hint::default())?;
            let (number, sheet, name) = d.callout_labels(c);
            let shown = c.reference.or(c.view);
            Some(json!({
                "id": id, "view_id": shown, "reference": c.reference.is_some(), "name": name, "number": number, "sheet": sheet,
                "min": [c.min.x, c.min.y], "max": [c.max.x, c.max.y], "sketch": c.sketch.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(),
                "head": head_of(c, scale), "head_moved": c.head.is_some(), "elbow": c.elbow.map(|p| [p.x, p.y]),
                "corner_radius_mm": c.corner_radius_mm, "pinned": c.pinned, "style": style,
            }))
        })
        .collect();
    json!({ "callouts": callouts })
}

/// A callout's Properties: the view it makes (with the callout as the selected marker), or for a reference callout
/// the view it points at.
pub(crate) fn props(d: &Document, id: Id, c: &Callout) -> Value {
    if let Some((vid, view)) = c.view.and_then(|v| d.view(v).map(|x| (v, x))) {
        let mut p = crate::props::view_props(d, vid, view);
        p["selected_marker"] = json!(id);
        return p;
    }
    let target = c.reference.unwrap_or(0);
    let opts = d.callout_targets(c.parent).into_iter().map(|(vid, v)| (v.name.clone(), nest("reference", json!(vid)), vid == target)).collect();
    json!({
        "id": id, "kind": "Callout", "title": "Reference Callout", "type_label": "Callout",
        "target": { "method": "patch_callout", "id": id },
        "groups": [
            group("Constraints", vec![boolean("Pinned", "pinned", c.pinned, true)]),
            group("Graphics", vec![num("Corner Radius", "corner_radius_mm", c.corner_radius_mm, true)]),
            group("Identity Data", vec![select("Referenced View", opts), ro("Drawn In", d.view(c.parent).map_or(String::new(), |v| v.name.clone()))]),
        ],
    })
}

impl Session {
    pub(crate) fn handle_callouts(&mut self, method: &str, p: &Value) -> Option<Res> {
        Some(match method {
            // { view_id, a: [x, y], b: [x, y], reference: view id (a reference callout, no view of its own) } -> { id, view_id }
            "add_callout" => (|| {
                let (parent, a, b) = (id_of(p, "view_id")?, point_of(&p["a"])?, point_of(&p["b"])?);
                let id = match p.get("reference").and_then(|v| v.as_u64()) {
                    Some(target) => self.doc.add_reference_callout(parent, a, b, target)?,
                    None => self.doc.add_callout(parent, a, b)?,
                };
                Ok(json!({ "id": id, "view_id": self.doc.callout(id).and_then(|c| c.view) }))
            })(),
            // { id, patch: any of min, max, head, elbow ([x, y] or null), sketch, corner_radius_mm, reference, pinned }
            "patch_callout" => (|| {
                let mut patch = p.get("patch").cloned().ok_or("missing patch")?;
                patch_points(&mut patch)?;
                self.doc.patch_callout(id_of(p, "id")?, &patch)?;
                Ok(json!({}))
            })(),
            // { view_id } -> the views a reference callout drawn in that view can point at
            "callout_targets" => (|| {
                let parent = id_of(p, "view_id")?;
                Ok(json!(self.doc.callout_targets(parent).iter().map(|(id, v)| json!({ "id": id, "name": v.name, "view_kind": v.view_kind })).collect::<Vec<_>>()))
            })(),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::Session;
    use serde_json::{json, Value};

    fn call(s: &mut Session, m: &str, p: Value) -> Value {
        s.handle(m, &p).unwrap_or_else(|e| panic!("{m} failed: {e}"))
    }

    #[test]
    fn callouts_are_drawn_in_their_parent_and_open_as_views() {
        let mut s = Session::new();
        let plan = s.doc.views().into_iter().find(|(_, v)| v.view_kind == openarch_model::view::ViewKind::FloorPlan).unwrap().0;
        let r = call(&mut s, "add_callout", json!({ "view_id": plan, "a": [0, 0], "b": [3000, 2000] }));
        let (id, view) = (r["id"].as_u64().unwrap(), r["view_id"].as_u64().unwrap());
        let drawn = call(&mut s, "plan", json!({ "view_id": plan }));
        let c = &drawn["callouts"][0];
        assert_eq!((c["id"].as_u64(), c["view_id"].as_u64(), c["number"].as_str()), (Some(id), Some(view), Some("-")));
        assert_eq!(c["max"], json!([3000.0, 2000.0]));
        // its view is a cropped plan
        let v = call(&mut s, "plan", json!({ "view_id": view }));
        assert_eq!(v["crop"]["region"], json!([[0.0, 0.0], [3000.0, 2000.0]]));
        // the head moves; Properties are the view's, with the callout as the selected marker
        call(&mut s, "patch_callout", json!({ "id": id, "patch": { "head": [4000, 2500] } }));
        assert_eq!(call(&mut s, "plan", json!({ "view_id": plan }))["callouts"][0]["head"], json!([4000.0, 2500.0]));
        assert_eq!(call(&mut s, "describe", json!({ "id": id }))["selected_marker"].as_u64(), Some(id));
        // moving it moves the box and the head together
        call(&mut s, "transform", json!({ "ids": [id], "kind": "move", "dx": 100, "dy": 0 }));
        let moved = &call(&mut s, "plan", json!({ "view_id": plan }))["callouts"][0];
        assert_eq!((moved["min"].clone(), moved["head"].clone()), (json!([100.0, 0.0]), json!([4100.0, 2500.0])));
        // deleting it deletes its view
        call(&mut s, "delete", json!({ "ids": [id] }));
        assert!(s.doc.view(view).is_none());
    }
}

#[cfg(test)]
mod join_tests {
    use crate::Session;
    use serde_json::{json, Value};

    fn call(s: &mut Session, m: &str, p: Value) -> Value {
        s.handle(m, &p).unwrap_or_else(|e| panic!("{m} failed: {e}"))
    }

    #[test]
    fn join_geometry_runs_from_the_ui_commands() {
        let mut s = Session::new();
        let level = s.doc.levels()[0].0;
        let wt = s.doc.wall_types()[0].0;
        let ft = s.doc.floor_types()[0].0;
        let w = call(&mut s, "add_wall", json!({ "type_id": wt, "level_id": level, "start": [0, 0], "end": [6000, 0] }))["id"].as_u64().unwrap();
        call(&mut s, "patch_wall", json!({ "id": w, "patch": { "base_offset_mm": -150.0 } }));
        let f = call(&mut s, "add_floor", json!({ "type_id": ft, "level_id": level, "points": [[-2000, -2000], [8000, -2000], [8000, 2000], [-2000, 2000]] }))["id"].as_u64().unwrap();
        let r = call(&mut s, "add_section", json!({ "level_id": level, "start": [3000, -3000], "end": [3000, 3000] }));
        let view = r["view_id"].as_u64().unwrap();
        let lowest = |s: &mut Session| -> f64 {
            let e = call(s, "elevation", json!({ "view_id": view }));
            e["items"].as_array().unwrap().iter().filter(|i| i["cut"] == true && i["id"].as_u64() == Some(w)).flat_map(|i| i["polys"].as_array().unwrap().iter().flat_map(|p| p.as_array().unwrap().iter().map(|q| q[1].as_f64().unwrap())).collect::<Vec<_>>()).fold(f64::INFINITY, f64::min)
        };
        assert!((lowest(&mut s) + 150.0).abs() < 1e-6, "the wall runs down into the slab");
        call(&mut s, "join_geometry", json!({ "a": f, "b": w }));
        assert!(lowest(&mut s) > -1.0, "the slab cuts the foot off the wall");
        assert!(s.handle("join_geometry", &json!({ "a": w, "b": f })).is_err(), "already joined");
        call(&mut s, "switch_join_order", json!({ "a": w, "b": f }));
        assert!((lowest(&mut s) + 150.0).abs() < 1e-6, "the wall cuts now");
        call(&mut s, "unjoin_geometry", json!({ "a": f, "b": w }));
        assert!(s.handle("unjoin_geometry", &json!({ "a": f, "b": w })).is_err());
    }
}

#[cfg(test)]
mod section_box_tests {
    use crate::Session;
    use serde_json::{json, Value};

    fn call(s: &mut Session, m: &str, p: Value) -> Value {
        s.handle(m, &p).unwrap_or_else(|e| panic!("{m} failed: {e}"))
    }

    #[test]
    fn a_section_box_cuts_the_3d_view_and_can_be_drawn_round_a_selection() {
        let mut s = Session::new();
        let level = s.doc.levels()[0].0;
        let wt = s.doc.wall_types()[0].0;
        let a = call(&mut s, "add_wall", json!({ "type_id": wt, "level_id": level, "start": [0, 0], "end": [6000, 0] }))["id"].as_u64().unwrap();
        let b = call(&mut s, "add_wall", json!({ "type_id": wt, "level_id": level, "start": [0, 8000], "end": [6000, 8000] }))["id"].as_u64().unwrap();
        let v3 = s.doc.views().into_iter().find(|(_, v)| v.view_kind == openarch_model::view::ViewKind::ThreeD).unwrap().0;
        let ids = |s: &mut Session| -> Vec<u64> { call(s, "scene", json!({ "view_id": v3 }))["meshes"].as_array().unwrap().iter().filter_map(|m| m["id"].as_u64()).collect() };
        assert!(call(&mut s, "scene", json!({ "view_id": v3 }))["section_box"].is_null());
        // turned on, it starts round the whole model
        call(&mut s, "patch_view", json!({ "id": v3, "patch": { "section_box": { "enabled": true } } }));
        let shown = ids(&mut s);
        assert!(shown.contains(&a) && shown.contains(&b));
        // round the first wall only: the second is outside it
        call(&mut s, "section_box_selection", json!({ "view_id": v3, "ids": [a] }));
        let shown = ids(&mut s);
        assert!(shown.contains(&a) && !shown.contains(&b), "{shown:?}");
        assert_eq!(call(&mut s, "scene", json!({ "view_id": v3 }))["section_box"]["corners"].as_array().unwrap().len(), 8);
        // one face moved: the box keeps the rest
        call(&mut s, "patch_view", json!({ "id": v3, "patch": { "section_box": { "max": { "y": 9000.0 } } } }));
        assert!(ids(&mut s).contains(&b));
        // off, everything is back; on again, the same box
        call(&mut s, "patch_view", json!({ "id": v3, "patch": { "section_box": { "enabled": false } } }));
        assert!(call(&mut s, "scene", json!({ "view_id": v3 }))["section_box"].is_null());
        call(&mut s, "patch_view", json!({ "id": v3, "patch": { "section_box": { "enabled": true } } }));
        assert_eq!(s.doc.view(v3).unwrap().section_box.max.y, 9000.0);
        // a plan has none
        let plan = s.doc.views().into_iter().find(|(_, v)| v.view_kind == openarch_model::view::ViewKind::FloorPlan).unwrap().0;
        assert!(s.handle("patch_view", &json!({ "id": plan, "patch": { "section_box": { "enabled": true } } })).is_err());
    }
}
