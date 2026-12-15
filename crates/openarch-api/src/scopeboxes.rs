//! Scope boxes: drawing one, its Properties, a view's Scope Box parameter, and what plans draw.
use serde_json::{json, Value};

use openarch_model::scopebox::ScopeBox;
use openarch_model::{Document, Id};

use crate::{id_of, point_of, Res, Session};

impl Session {
    pub(crate) fn handle_scope_boxes(&mut self, method: &str, p: &Value) -> Option<Res> {
        Some(match method {
            // { a, b }: two opposite corners in plan
            "add_scope_box" => (|| Ok(json!({ "id": self.doc.add_scope_box(point_of(&p["a"])?, point_of(&p["b"])?)? })))(),
            "patch_scope_box" => (|| {
                let id = id_of(p, "id")?;
                let patch = sizes_to_halves(&self.doc, id, p.get("patch").ok_or("missing patch")?);
                self.doc.patch_scope_box(id, &patch)?;
                Ok(json!({}))
            })(),
            _ => return None,
        })
    }

    pub(crate) fn scope_box_props(&self, id: Id, b: &ScopeBox) -> Value {
        let d = &self.doc;
        let free = !b.pinned;
        let num = |label: &str, path: &str, v: f64, on: bool| json!({ "label": label, "path": path, "kind": if on { "number" } else { "ro" }, "raw": v, "value": format!("{v}") });
        let levels = |key: &str, now: Option<Id>, none: &str| {
            let opts: Vec<(String, Value, bool)> = std::iter::once((none.to_string(), json!({ key: null }), now.is_none()))
                .chain(d.levels().iter().map(|(lid, l)| (l.name.clone(), json!({ key: lid }), now == Some(*lid))))
                .collect();
            opts
        };
        let users = d.views().into_iter().filter(|(_, v)| v.scope_box == Some(id)).count();
        json!({
            "id": id, "kind": "ScopeBox", "category": "Scope Boxes",
            "title": format!("Scope Box: {}", b.name),
            "target": { "method": "patch_scope_box", "id": id },
            "groups": [
                { "name": "Extents", "rows": [
                    crate::props::select("Bottom Level", levels("bottom_level", b.bottom_level, "<Lowest level>")),
                    num("Bottom Offset", "bottom_offset_mm", b.bottom_offset_mm, true),
                    crate::props::select("Top Level", levels("top_level", b.top_level, "<Highest level>")),
                    num("Top Offset", "top_offset_mm", b.top_offset_mm, true),
                    num("Width", "width_mm", b.half[0] * 2.0, free),
                    num("Depth", "depth_mm", b.half[1] * 2.0, free),
                    num("Rotation", "rotation_deg", b.rotation_deg, free),
                ] },
                { "name": "Identity Data", "rows": [
                    { "label": "Name", "path": "name", "kind": "text", "value": b.name },
                    { "label": "Views Using It", "kind": "ro", "value": users.to_string() },
                ] },
                { "name": "Other", "rows": [{ "label": "Pinned", "path": "pinned", "kind": "bool", "raw": b.pinned, "value": if b.pinned { "Yes" } else { "No" } }] },
            ],
        })
    }
}

/// Width and depth come from Properties as whole sizes; the box keeps halves.
pub(crate) fn sizes_to_halves(d: &Document, id: Id, patch: &Value) -> Value {
    let mut patch = patch.clone();
    if let (Some(o), Some(b)) = (patch.as_object_mut(), d.scope_box(id)) {
        let (w, h) = (o.remove("width_mm").and_then(|v| v.as_f64()), o.remove("depth_mm").and_then(|v| v.as_f64()));
        if w.is_some() || h.is_some() {
            o.insert("half".into(), json!([w.map_or(b.half[0], |w| w / 2.0), h.map_or(b.half[1], |h| h / 2.0)]));
        }
    }
    patch
}

/// The scope boxes a plan view draws: each one whose height takes in the view's level, as its corners and name.
pub(crate) fn drawing(d: &Document, view: Id) -> Value {
    let settings = d.effective_settings(view).unwrap_or_default();
    if settings.overrides.annotation.get("Scope Boxes").is_some_and(|o| !o.visible) { return json!({ "scope_boxes": [] }); }
    let hidden = d.view(view).map(|v| v.hidden_elements.clone()).unwrap_or_default();
    let boxes: Vec<Value> = d.scope_boxes_in_view(view).into_iter().filter(|id| !hidden.contains(id)).filter_map(|id| d.scope_box(id).map(|b| (id, b))).map(|(id, b)| {
        json!({ "id": id, "name": b.name, "corners": b.corners().iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(), "pinned": b.pinned })
    }).collect();
    json!({ "scope_boxes": boxes })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn a_plan_on_a_scope_box_crops_to_it() {
        let mut s = crate::Session::new();
        let info = s.handle("doc_info", &json!({})).unwrap();
        let view = info["views"].as_array().unwrap().iter().find(|v| v["view_kind"] == "floor_plan").unwrap()["id"].clone();
        let id = s.handle("add_scope_box", &json!({ "a": [0.0, 0.0], "b": [8000.0, 6000.0] })).unwrap()["id"].clone();
        s.handle("patch_scope_box", &json!({ "id": id, "patch": { "width_mm": 10000.0 } })).unwrap();
        s.handle("patch_view", &json!({ "id": view, "patch": { "scope_box": id, "crop": { "enabled": true } } })).unwrap();
        let plan = s.handle("plan", &json!({ "view_id": view })).unwrap();
        assert_eq!(plan["crop"]["region"], json!([[-1000.0, 0.0], [9000.0, 6000.0]]));
        assert_eq!(plan["scope_boxes"][0]["name"], "Scope Box 1");
        let p = s.handle("describe", &json!({ "id": id })).unwrap();
        assert_eq!(p["kind"], "ScopeBox");
        let vp = s.handle("describe", &json!({ "id": view })).unwrap().to_string();
        assert!(vp.contains("Scope Box 1"));
    }
}
