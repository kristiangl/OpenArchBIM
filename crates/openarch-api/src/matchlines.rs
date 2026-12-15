//! Matchlines and view references: drawing them, their Properties, and what plans draw.
use serde_json::{json, Value};

use openarch_model::matchline::{Matchline, ViewReference};
use openarch_model::{Document, Id};

use crate::{id_of, point_of, Res, Session};

impl Session {
    pub(crate) fn handle_matchlines(&mut self, method: &str, p: &Value) -> Option<Res> {
        Some(match method {
            // { points: [[x, y], ...] } in plan
            "add_matchline" => (|| {
                let pts = p["points"].as_array().ok_or("missing points")?.iter().map(point_of).collect::<Result<Vec<_>, _>>()?;
                Ok(json!({ "id": self.doc.add_matchline(pts)? }))
            })(),
            "patch_matchline" => (|| { self.doc.patch_matchline(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?; Ok(json!({})) })(),
            // { view_id, target, at: [x, y] }
            "add_view_reference" => (|| {
                let view = self.doc.annotation_view(id_of(p, "view_id")?);
                Ok(json!({ "id": self.doc.add_view_reference(view, id_of(p, "target")?, point_of(&p["at"])?)? }))
            })(),
            "patch_view_reference" => (|| { self.doc.patch_view_reference(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?; Ok(json!({})) })(),
            _ => return None,
        })
    }

    pub(crate) fn matchline_props(&self, id: Id, m: &Matchline) -> Value {
        let d = &self.doc;
        let num = |label: &str, path: &str, v: f64| json!({ "label": label, "path": path, "kind": "number", "raw": v, "value": format!("{v}") });
        let levels = |key: &str, now: Option<Id>, none: &str| -> Vec<(String, Value, bool)> {
            std::iter::once((none.to_string(), json!({ key: null }), now.is_none()))
                .chain(d.levels().iter().map(|(lid, l)| (l.name.clone(), json!({ key: lid }), now == Some(*lid))))
                .collect()
        };
        json!({
            "id": id, "kind": "Matchline", "category": "Matchline",
            "title": "Matchline",
            "target": { "method": "patch_matchline", "id": id },
            "groups": [
                { "name": "Constraints", "rows": [
                    crate::props::select("Bottom Constraint", levels("bottom_level", m.bottom_level, "<Lowest level>")),
                    num("Bottom Offset", "bottom_offset_mm", m.bottom_offset_mm),
                    crate::props::select("Top Constraint", levels("top_level", m.top_level, "<Highest level>")),
                    num("Top Offset", "top_offset_mm", m.top_offset_mm),
                ] },
                { "name": "Other", "rows": [{ "label": "Pinned", "path": "pinned", "kind": "bool", "raw": m.pinned, "value": if m.pinned { "Yes" } else { "No" } }] },
            ],
        })
    }

    pub(crate) fn view_reference_props(&self, id: Id, r: &ViewReference) -> Value {
        let d = &self.doc;
        // the target can be any other view of the same kind (any plan, for a plan)
        let kind = d.view(r.view).map(|v| v.view_kind);
        let targets: Vec<(String, Value, bool)> = d.views().into_iter()
            .filter(|(vid, v)| *vid != r.view && Some(v.view_kind) == kind)
            .map(|(vid, v)| (v.name.clone(), json!({ "target": vid }), r.target == Some(vid)))
            .collect();
        let (num, sheet, _) = d.view_reference_labels(r);
        json!({
            "id": id, "kind": "ViewReference", "category": "View References",
            "title": "View Reference",
            "target": { "method": "patch_view_reference", "id": id },
            "groups": [
                { "name": "Identity Data", "rows": [
                    crate::props::select("Target View", targets),
                    crate::props::enum_select("Label", "label", &crate::props::name_of(&r.label), &[("numbers", "Detail / Sheet Number"), ("name", "View Name"), ("numbers_and_name", "Numbers and View Name")]),
                    { "label": "Detail Number", "kind": "ro", "value": num },
                    { "label": "Sheet Number", "kind": "ro", "value": sheet },
                ] },
                { "name": "Other", "rows": [
                    { "label": "Rotation", "path": "rotation_deg", "kind": if r.pinned { "ro" } else { "number" }, "raw": r.rotation_deg, "value": format!("{}", r.rotation_deg) },
                    { "label": "Pinned", "path": "pinned", "kind": "bool", "raw": r.pinned, "value": if r.pinned { "Yes" } else { "No" } },
                ] },
            ],
        })
    }
}

/// What a plan draws: the matchlines its level falls in, and the view references placed in it, with what they read.
pub(crate) fn drawing(d: &Document, view: Id) -> Value {
    let settings = d.effective_settings(view).unwrap_or_default();
    let shown = |cat: &str| settings.overrides.annotation.get(cat).is_none_or(|o| o.visible);
    let hidden = d.view(view).map(|v| v.hidden_elements.clone()).unwrap_or_default();
    let lines: Vec<Value> = if shown("Matchline") {
        d.matchlines_in_view(view).into_iter().filter(|id| !hidden.contains(id)).filter_map(|id| d.matchline(id).map(|m| (id, m)))
            .map(|(id, m)| json!({ "id": id, "points": m.points.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(), "pinned": m.pinned }))
            .collect()
    } else { vec![] };
    let refs: Vec<Value> = if shown("View References") {
        d.view_references_in(view).into_iter().filter(|(id, _)| !hidden.contains(id)).map(|(id, r)| {
            let (num, sheet, name) = d.view_reference_labels(r);
            json!({ "id": id, "at": [r.at.x, r.at.y], "rotation_deg": r.rotation_deg, "label": r.label, "number": num, "sheet": sheet, "name": name, "target": r.target, "pinned": r.pinned })
        }).collect()
    } else { vec![] };
    json!({ "matchlines": lines, "view_references": refs })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn a_plan_draws_its_matchlines_and_view_references() {
        let mut s = crate::Session::new();
        let info = s.handle("doc_info", &json!({})).unwrap();
        let plans: Vec<serde_json::Value> = info["views"].as_array().unwrap().iter().filter(|v| v["view_kind"] == "floor_plan").map(|v| v["id"].clone()).collect();
        let (view, other) = (plans[0].clone(), plans[1].clone());
        let m = s.handle("add_matchline", &json!({ "points": [[5000.0, 0.0], [5000.0, 8000.0]] })).unwrap()["id"].clone();
        let r = s.handle("add_view_reference", &json!({ "view_id": view, "target": other, "at": [5400.0, 4000.0] })).unwrap()["id"].clone();
        let plan = s.handle("plan", &json!({ "view_id": view })).unwrap();
        assert_eq!(plan["matchlines"][0]["id"], m);
        assert_eq!(plan["view_references"][0]["id"], r);
        assert_eq!(plan["view_references"][0]["number"], "-");
        s.handle("patch_view_reference", &json!({ "id": r, "patch": { "label": "name" } })).unwrap();
        let p = s.handle("describe", &json!({ "id": r })).unwrap();
        assert_eq!(p["kind"], "ViewReference");
        assert!(p.to_string().contains("View Name"));
        assert_eq!(s.handle("describe", &json!({ "id": m })).unwrap()["kind"], "Matchline");
    }
}
