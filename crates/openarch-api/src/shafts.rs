//! Shaft openings: sketching (boundary and symbolic lines), Edit Boundary, Properties, and what plans draw.
use serde_json::{json, Value};

use openarch_model::curve::Curve;
use openarch_model::shaft::Shaft;
use openarch_model::view::ViewKind;
use openarch_model::{Document, Id};

use crate::{id_of, Res, Session};

fn curves_at(p: &Value, key: &str) -> Result<Vec<Curve>, String> {
    match p.get(key).and_then(|v| v.as_array()) {
        Some(a) => a.iter().map(|v| serde_json::from_value(v.clone()).map_err(|e| format!("bad curve: {e}"))).collect(),
        None => Ok(vec![]),
    }
}

impl Session {
    pub(crate) fn handle_shafts(&mut self, method: &str, p: &Value) -> Option<Res> {
        Some(match method {
            // { level_id, curves, symbolic?, top_level_id? }
            "add_shaft" => (|| {
                let top = p.get("top_level_id").and_then(|v| v.as_u64());
                let id = self.doc.add_shaft_sketch(id_of(p, "level_id")?, curves_at(p, "curves")?, curves_at(p, "symbolic")?, top)?;
                Ok(json!({ "id": id }))
            })(),
            "set_shaft_sketch" => (|| { self.doc.set_shaft_sketch(id_of(p, "id")?, curves_at(p, "curves")?, curves_at(p, "symbolic")?)?; Ok(json!({})) })(),
            "shaft_sketch" => (|| {
                let id = id_of(p, "id")?;
                let s = self.doc.shaft(id).ok_or("not a shaft")?;
                let (curves, symbolic) = self.doc.shaft_sketch_curves(id).unwrap_or_default();
                Ok(json!({ "level_id": s.base_level, "curves": curves.iter().map(crate::describe_curve).collect::<Vec<_>>(), "symbolic": symbolic.iter().map(crate::describe_curve).collect::<Vec<_>>() }))
            })(),
            "patch_shaft" => (|| { self.doc.patch_shaft(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?; Ok(json!({})) })(),
            _ => return None,
        })
    }

    pub(crate) fn shaft_props(&self, id: Id, s: &Shaft) -> Value {
        let d = &self.doc;
        let free = !s.pinned;
        let num = |label: &str, path: &str, v: f64, on: bool| json!({ "label": label, "path": path, "kind": if on { "number" } else { "ro" }, "raw": v, "value": format!("{v}") });
        let boolean = |label: &str, path: &str, v: bool| json!({ "label": label, "path": path, "kind": "bool", "raw": v, "value": if v { "Yes" } else { "No" } });
        let text = |label: &str, path: &str, v: &str| json!({ "label": label, "path": path, "kind": "text", "value": v });
        let tops: Vec<(String, Value, bool)> = std::iter::once(("Unconnected".to_string(), json!({ "top_level": null }), s.top_level.is_none()))
            .chain(d.levels().iter().map(|(lid, l)| (format!("Up to level: {}", l.name), json!({ "top_level": lid }), s.top_level == Some(*lid))))
            .collect();
        let (z0, z1) = d.shaft_extent(s).unwrap_or((0.0, 0.0));
        json!({
            "id": id, "kind": "Shaft", "category": "Shaft Openings",
            "title": "Shaft Opening",
            "target": { "method": "patch_shaft", "id": id },
            "groups": [
                { "name": "Constraints", "rows": [
                    crate::props::level_select(d, "Base Constraint", "base_level", s.base_level, free),
                    num("Base Offset", "base_offset_mm", s.base_offset_mm, free),
                    crate::props::select("Top Constraint", tops),
                    num("Unconnected Height", "height_mm", if s.top_level.is_some() { z1 - z0 } else { s.height_mm }, free && s.top_level.is_none()),
                    num("Top Offset", "top_offset_mm", s.top_offset_mm, free && s.top_level.is_some()),
                    boolean("Pinned", "pinned", s.pinned),
                ] },
                { "name": "Identity Data", "rows": [text("Comments", "comments", &s.comments), text("Mark", "mark", &s.mark)] },
            ],
        })
    }
}

/// What a plan view draws for shafts: the outline and symbolic lines of each shaft its cut plane passes through.
pub(crate) fn drawing(d: &Document, view: Id) -> Value {
    let Some(v) = d.view(view) else { return json!({}) };
    if !v.view_kind.is_plan() { return json!({ "shafts": [] }); }
    let settings = d.effective_settings(view).unwrap_or_default();
    if settings.overrides.model.get("Shaft Openings").is_some_and(|o| !o.visible) { return json!({ "shafts": [] }); }
    let Some(level) = v.level.and_then(|l| d.level(l)) else { return json!({ "shafts": [] }) };
    let cut = level.elevation_mm + settings.view_range.cut_offset_mm;
    let shafts: Vec<Value> = d.shafts().into_iter().filter(|(id, s)| !v.hidden_elements.contains(id) && d.shaft_extent(s).is_some_and(|(a, b)| a <= cut && cut <= b)).map(|(id, s)| {
        let rings: Vec<Vec<[f64; 2]>> = s.polygons(20.0).iter().map(|r| r.iter().map(|p| [p.x, p.y]).collect()).collect();
        let lines: Vec<Vec<[f64; 2]>> = s.symbolic.iter().map(|c| c.tessellate(20.0).iter().map(|p| [p.x, p.y]).collect()).collect();
        json!({ "id": id, "rings": rings, "lines": lines, "pinned": s.pinned })
    }).collect();
    json!({ "shafts": shafts })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn a_shaft_is_sketched_drawn_and_described() {
        let mut s = crate::Session::new();
        let info = s.handle("doc_info", &json!({})).unwrap();
        let lv = info["levels"][0]["id"].as_u64().unwrap();
        let pts = [[1000.0, 1000.0], [3000.0, 1000.0], [3000.0, 3000.0], [1000.0, 3000.0]];
        let curves: Vec<_> = (0..4).map(|i| json!({ "type": "line", "a": pts[i], "b": pts[(i + 1) % 4] })).collect();
        let cross = vec![json!({ "type": "line", "a": pts[0], "b": pts[2] }), json!({ "type": "line", "a": pts[1], "b": pts[3] })];
        let id = s.handle("add_shaft", &json!({ "level_id": lv, "curves": curves, "symbolic": cross })).unwrap()["id"].as_u64().unwrap();
        let p = s.handle("describe", &json!({ "id": id })).unwrap();
        assert_eq!(p["kind"], "Shaft");
        let view = info["views"].as_array().unwrap().iter().find(|v| v["view_kind"] == "floor_plan" && v["level_id"] == lv).unwrap()["id"].clone();
        let plan = s.handle("plan", &json!({ "view_id": view })).unwrap();
        assert_eq!(plan["shafts"][0]["lines"].as_array().unwrap().len(), 2);
        let sk = s.handle("shaft_sketch", &json!({ "id": id })).unwrap();
        assert_eq!(sk["curves"].as_array().unwrap().len(), 4);
        assert_eq!(sk["symbolic"].as_array().unwrap().len(), 2);
    }
}
