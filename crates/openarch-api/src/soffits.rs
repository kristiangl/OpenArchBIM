//! Roof soffits: sketching, Edit Boundary, Properties, and what plan views draw.
use serde_json::{json, Value};

use openarch_model::curve::Curve;
use openarch_model::element::SlopeArrow;
use openarch_model::soffit::{Soffit, DEFAULT_HEIGHT_MM};
use openarch_model::view::ViewKind;
use openarch_model::{Document, Id};

use crate::{id_of, Res, Session};

fn curves_of(p: &Value) -> Result<Vec<Curve>, String> {
    p["curves"].as_array().ok_or("missing curves")?.iter().map(|v| serde_json::from_value(v.clone()).map_err(|e| format!("bad curve: {e}"))).collect()
}

fn slope_of(p: &Value) -> Result<Option<SlopeArrow>, String> {
    match p.get("slope").filter(|v| !v.is_null()) { Some(v) => serde_json::from_value(v.clone()).map(Some).map_err(|e| format!("bad slope arrow: {e}")), None => Ok(None) }
}

/// Area (m²), perimeter (mm) and the rings of a soffit's plan shape.
fn measures(s: &Soffit) -> (f64, f64, Vec<Vec<[f64; 2]>>) {
    let regions = s.regions(0.5);
    let area: f64 = regions.iter().map(|r| r.area()).sum::<f64>() / 1e6;
    let rings: Vec<Vec<[f64; 2]>> = regions.iter().flat_map(|r| std::iter::once(&r.outer).chain(r.holes.iter())).map(|ring| ring.iter().map(|p| [p.x, p.y]).collect()).collect();
    let perimeter = rings.iter().map(|ring| (0..ring.len()).map(|i| { let (a, b) = (ring[i], ring[(i + 1) % ring.len()]); (b[0] - a[0]).hypot(b[1] - a[1]) }).sum::<f64>()).sum();
    (area, perimeter, rings)
}

impl Session {
    pub(crate) fn handle_soffits(&mut self, method: &str, p: &Value) -> Option<Res> {
        Some(match method {
            "ensure_soffit_types" => (|| { self.doc.ensure_soffit_types()?; Ok(json!({})) })(),
            // { type_id, level_id, curves, offset_mm?, slope? }
            "add_soffit" => (|| {
                let offset = p["offset_mm"].as_f64().unwrap_or(DEFAULT_HEIGHT_MM);
                let id = self.doc.add_soffit_sketch(id_of(p, "type_id")?, id_of(p, "level_id")?, curves_of(p)?, offset, slope_of(p)?)?;
                Ok(json!({ "id": id }))
            })(),
            "set_soffit_sketch" => (|| { self.doc.set_soffit_sketch(id_of(p, "id")?, curves_of(p)?, slope_of(p)?)?; Ok(json!({})) })(),
            // Edit Boundary: the sketch to reopen
            "soffit_sketch" => (|| {
                let s = self.doc.soffit(id_of(p, "id")?).ok_or("not a soffit")?;
                Ok(json!({ "level_id": s.level, "type_id": s.soffit_type, "offset_mm": s.offset_mm, "curves": s.loops.concat().iter().map(crate::describe_curve).collect::<Vec<_>>(), "slope": s.slope }))
            })(),
            "patch_soffit" => (|| { self.doc.patch_soffit(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?; Ok(json!({})) })(),
            _ => return None,
        })
    }

    pub(crate) fn soffit_props(&self, id: Id, s: &Soffit) -> Value {
        let d = &self.doc;
        let t = d.soffit_type(s.soffit_type);
        let thick = d.soffit_thickness(s);
        let (area, perimeter, _) = measures(s);
        let slope = d.floor_surface(&d.soffit_slab(s)).map_or("Flat".to_string(), |f| if f.rise.abs() < 1e-9 { "Flat".into() } else { format!("{:.2}%", f.percent()) });
        let free = !s.pinned;
        let num = |label: &str, path: &str, v: f64, on: bool| json!({ "label": label, "path": path, "kind": if on { "number" } else { "ro" }, "raw": v, "value": format!("{v}") });
        let boolean = |label: &str, path: &str, v: bool| json!({ "label": label, "path": path, "kind": "bool", "raw": v, "value": if v { "Yes" } else { "No" } });
        let text = |label: &str, path: &str, v: &str| json!({ "label": label, "path": path, "kind": "text", "value": v });
        let ro = |label: &str, value: String, raw: Option<f64>| json!({ "label": label, "kind": "ro", "value": value, "raw": raw });
        json!({
            "id": id, "kind": "Soffit", "category": "Roofs", "type_id": s.soffit_type,
            "title": format!("Roof Soffit: {}", t.map_or("?", |t| t.name.as_str())),
            "target": { "method": "patch_soffit", "id": id },
            "groups": [
                { "name": "Constraints", "rows": [
                    crate::props::level_select(d, "Level", "level", s.level, free),
                    num("Height Offset From Level", "offset_mm", s.offset_mm, free),
                    boolean("Room Bounding", "room_bounding", s.room_bounding),
                    boolean("Pinned", "pinned", s.pinned),
                ] },
                { "name": "Dimensions", "rows": [
                    ro("Slope", slope, None),
                    ro("Perimeter", format!("{perimeter:.0}"), Some(perimeter)),
                    ro("Area", format!("{area:.2} m\u{b2}"), Some(area)),
                    ro("Volume", format!("{:.3} m\u{b3}", area * thick / 1000.0), Some(area * thick / 1000.0)),
                    ro("Thickness", format!("{thick:.1}"), Some(thick)),
                ] },
                { "name": "Identity Data", "rows": [text("Comments", "comments", &s.comments), text("Mark", "mark", &s.mark)] },
            ],
        })
    }
}

/// What a plan view draws for soffits on its level: a floor plan shows them overhead (dashed, above the cut plane),
/// a reflected ceiling plan as seen from below.
pub(crate) fn drawing(d: &Document, view: Id) -> Value {
    let Some(v) = d.view(view) else { return json!({}) };
    if !matches!(v.view_kind, ViewKind::FloorPlan | ViewKind::CeilingPlan) { return json!({ "soffits": [] }); }
    let settings = d.effective_settings(view).unwrap_or_default();
    if settings.overrides.model.get("Roofs").is_some_and(|o| !o.visible) { return json!({ "soffits": [] }); }
    let overhead = v.view_kind == ViewKind::FloorPlan;
    let soffits: Vec<Value> = d.soffits().into_iter().filter(|(id, s)| Some(s.level) == v.level && !v.hidden_elements.contains(id)).map(|(id, s)| {
        let (_, _, rings) = measures(s);
        json!({ "id": id, "rings": rings, "pinned": s.pinned, "overhead": overhead })
    }).collect();
    json!({ "soffits": soffits })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn a_soffit_is_sketched_drawn_and_described() {
        let mut s = crate::Session::new();
        let info = s.handle("doc_info", &json!({})).unwrap();
        let ty = info["soffit_types"][0]["id"].as_u64().unwrap();
        let lv = info["levels"][0]["id"].as_u64().unwrap();
        let pts = [[0.0, -600.0], [8000.0, -600.0], [8000.0, 0.0], [0.0, 0.0]];
        let curves: Vec<_> = (0..4).map(|i| json!({ "type": "line", "a": pts[i], "b": pts[(i + 1) % 4] })).collect();
        let id = s.handle("add_soffit", &json!({ "type_id": ty, "level_id": lv, "curves": curves })).unwrap()["id"].as_u64().unwrap();
        let p = s.handle("describe", &json!({ "id": id })).unwrap();
        assert_eq!(p["kind"], "Soffit");
        assert_eq!(p["target"]["method"], "patch_soffit");
        s.handle("patch_soffit", &json!({ "id": id, "patch": { "offset_mm": 2700.0 } })).unwrap();
        let sk = s.handle("soffit_sketch", &json!({ "id": id })).unwrap();
        assert_eq!(sk["offset_mm"], 2700.0);
        assert_eq!(sk["curves"].as_array().unwrap().len(), 4);
        // a section across the eave cuts the lining, in Roofs: Soffits
        let sec = s.handle("add_section", &json!({ "level_id": lv, "start": [4000.0, -3000.0], "end": [4000.0, 3000.0] })).unwrap();
        let el = s.handle("elevation", &json!({ "view_id": sec["view_id"] })).unwrap().to_string();
        assert!(el.contains("\"Soffits\""), "the section shows the soffit");
        let tp = s.handle("describe_any_type", &json!({ "id": ty })).unwrap();
        assert_eq!(tp["family"], "Roof Soffit");
        let dup = s.handle("duplicate_system_type", &json!({ "id": ty, "name": "Wide" })).unwrap();
        assert!(dup["id"].as_u64().is_some());
    }
}
