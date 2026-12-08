//! Fascias and gutters (Roof > Fascia, Roof > Gutter): placing them edge by edge, their Properties and their types.

use crate::props::{boolean, group, num, ro, select, text};
use crate::{id_of, Res, Session};
use openarch_model::element::Id;
use openarch_model::roofsweep::{RoofEdgeRef, RoofSweep, RoofSweepKind, RoofSweepType};
use openarch_model::Document;
use serde_json::{json, Value};

fn kind_of(p: &Value) -> Result<RoofSweepKind, String> {
    match p["kind"].as_str() {
        Some("fascia") => Ok(RoofSweepKind::Fascia),
        Some("gutter") => Ok(RoofSweepKind::Gutter),
        _ => Err("kind is fascia or gutter".into()),
    }
}

fn edge_of(v: &Value) -> Result<RoofEdgeRef, String> {
    serde_json::from_value(v.clone()).map_err(|e| format!("bad edge: {e}"))
}

impl Session {
    pub(crate) fn handle_roof_sweeps(&mut self, method: &str, p: &Value) -> Option<Res> {
        Some(match method {
            // the eave nearest a plan point: { point: [x, y], tol? } -> { roof, edge, a, b } or null
            "roof_edge_at" => (|| {
                let q = p["point"].as_array().ok_or("missing point")?;
                let at = openarch_model::Point::new(q[0].as_f64().unwrap_or(f64::NAN), q.get(1).and_then(|v| v.as_f64()).unwrap_or(f64::NAN));
                let tol = p["tol"].as_f64().unwrap_or(500.0);
                Ok(match self.doc.roof_edge_at(at, tol) {
                    Some(e) => {
                        let ev = self.doc.roof_eave(e.roof, e.edge);
                        json!({ "roof": e.roof, "edge": e.edge, "a": ev.map(|v| v.a), "b": ev.map(|v| v.b) })
                    }
                    None => Value::Null,
                })
            })(),
            // { kind: fascia | gutter, edges: [{ roof, edge }] } -> { id }
            "add_roof_sweep" => (|| {
                let edges: Vec<RoofEdgeRef> = p["edges"].as_array().ok_or("missing edges")?.iter().map(edge_of).collect::<Result<_, _>>()?;
                Ok(json!({ "id": self.doc.add_roof_sweep(kind_of(p)?, edges)? }))
            })(),
            // Add/Remove Segments: { id, edge: { roof, edge } }
            "toggle_roof_sweep_edge" => (|| {
                self.doc.toggle_roof_sweep_edge(id_of(p, "id")?, edge_of(&p["edge"])?)?;
                Ok(json!({}))
            })(),
            "patch_roof_sweep" => (|| {
                self.doc.patch_roof_sweep(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            })(),
            "patch_roof_sweep_type" => (|| {
                self.doc.patch_roof_sweep_type(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            })(),
            "duplicate_roof_sweep_type" => (|| Ok(json!({ "id": self.doc.duplicate_roof_sweep_type(id_of(p, "id")?, p["name"].as_str().ok_or("missing name")?)? })))(),
            _ => return None,
        })
    }
}

/// A fascia or gutter's Properties.
pub(crate) fn props(d: &Document, id: Id, s: &RoofSweep) -> Value {
    let t = d.roof_sweep_type(s.sweep_type);
    let kind = t.map_or(RoofSweepKind::Fascia, |t| t.kind);
    let types: Vec<(String, Value, bool)> = d.roof_sweep_types().into_iter().filter(|(_, x)| x.kind == kind).map(|(tid, x)| (x.name.clone(), json!({ "sweep_type": tid }), tid == s.sweep_type)).collect();
    let free = !s.pinned;
    json!({
        "id": id, "kind": "RoofSweep", "category": "Roofs", "title": format!("Roof: {}", kind.label()), "type_label": t.map_or(String::new(), |t| t.name.clone()),
        "type_id": s.sweep_type,
        "target": { "method": "patch_roof_sweep", "id": id },
        "groups": [
            group("Constraints", vec![
                num("Vertical Profile Offset", "vertical_offset_mm", s.vertical_offset_mm, free),
                num("Horizontal Profile Offset", "horizontal_offset_mm", s.horizontal_offset_mm, free),
                boolean("Flip Horizontal", "flip_horizontal", s.flip_horizontal, free),
                boolean("Flip Vertical", "flip_vertical", s.flip_vertical, free),
                boolean("Pinned", "pinned", s.pinned, true),
            ]),
            group("Type", vec![select("Type", types)]),
            group("Dimensions", vec![ro("Length", format!("{:.0}", d.roof_sweep_length(id))), ro("Edges", format!("{}", s.edges.len()))]),
            group("Identity Data", vec![text("Mark", "mark", &s.mark), text("Comments", "comments", &s.comments)]),
        ],
    })
}

/// A fascia or gutter type's properties.
pub(crate) fn type_props(d: &Document, id: Id, t: &RoofSweepType) -> Value {
    let mats: Vec<(String, Value, bool)> = std::iter::once(("<By Category>".to_string(), json!({ "material": null }), t.material.is_none()))
        .chain(d.materials().into_iter().map(|(_, m)| (m.name.clone(), json!({ "material": m.name }), t.material.as_deref() == Some(m.name.as_str()))))
        .collect();
    let profiles: Vec<(String, Value, bool)> = std::iter::once(("Default (rectangle)".to_string(), json!({ "profile": null }), t.profile.is_none()))
        .chain(d.family_types().into_iter().filter_map(|(pid, pt)| {
            d.family(pt.family).filter(|f| f.category == openarch_model::family::FamilyCategory::Profiles).map(|f| (format!("{}: {}", f.name, pt.name), json!({ "profile": pid }), t.profile == Some(pid)))
        }))
        .collect();
    let rect = t.profile.is_none();
    json!({
        "id": id, "kind": "RoofSweepType", "title": t.name, "family": format!("{}", t.kind.label()),
        "siblings": d.roof_sweep_types().iter().filter(|(_, x)| x.kind == t.kind).map(|(i, x)| json!({ "id": i, "name": x.name })).collect::<Vec<_>>(),
        "patch": "patch_roof_sweep_type", "duplicate": "duplicate_roof_sweep_type",
        "groups": [
            group("Construction", vec![
                select("Profile", profiles),
                num("Width", "width_mm", t.width_mm, rect),
                num("Depth", "depth_mm", t.depth_mm, rect),
            ]),
            group("Materials and Finishes", vec![select("Material", mats)]),
            group("Identity Data", vec![text("Type Name", "name", &t.name), text("Type Mark", "type_mark", &t.type_mark), text("Description", "description", &t.description)]),
        ],
        "rect": rect,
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
    fn a_fascia_is_picked_edge_by_edge_and_shows_in_3d() {
        let mut s = Session::new();
        let level = s.doc.levels()[0].0;
        let rt = s.doc.roof_types()[0].0;
        let pts = [[0.0, 0.0], [10000.0, 0.0], [10000.0, 6000.0], [0.0, 6000.0]];
        let edges: Vec<openarch_model::roof::RoofEdge> = (0..4)
            .map(|i| {
                let mut e = openarch_model::roof::RoofEdge::new(openarch_model::curve::Curve::line(openarch_model::Point::new(pts[i][0], pts[i][1]), openarch_model::Point::new(pts[(i + 1) % 4][0], pts[(i + 1) % 4][1])));
                e.defines_slope = true;
                e.slope_deg = 25.0;
                e
            })
            .collect();
        let r = s.doc.add_roof_sketch(rt, level, edges).unwrap();
        let e = call(&mut s, "roof_edge_at", json!({ "point": [5000, -200] }));
        assert_eq!((e["roof"].as_u64(), e["edge"].as_u64()), (Some(r), Some(0)));
        let f = call(&mut s, "add_roof_sweep", json!({ "kind": "fascia", "edges": [{ "roof": r, "edge": 0 }] }))["id"].as_u64().unwrap();
        call(&mut s, "toggle_roof_sweep_edge", json!({ "id": f, "edge": { "roof": r, "edge": 1 } }));
        let scene = call(&mut s, "scene", json!({}));
        assert_eq!(scene["meshes"].as_array().unwrap().iter().filter(|m| m["id"].as_u64() == Some(f)).count(), 2);
        let d = call(&mut s, "describe", json!({ "id": f }));
        assert_eq!(d["title"], "Roof: Fascia");
        call(&mut s, "patch_roof_sweep", json!({ "id": f, "patch": { "vertical_offset_mm": 50.0 } }));
        let t = s.doc.roof_sweep(f).unwrap().sweep_type;
        call(&mut s, "patch_roof_sweep_type", json!({ "id": t, "patch": { "width_mm": 30.0, "depth_mm": 240.0 } }));
        assert!(call(&mut s, "describe_any_type", json!({ "id": t }))["title"].as_str().unwrap().starts_with("Fascia"));
        // the plan shows it
        let plan = s.doc.views().into_iter().find(|(_, v)| v.view_kind == openarch_model::view::ViewKind::FloorPlan).unwrap().0;
        let pl = call(&mut s, "plan", json!({ "view_id": plan }));
        assert!(pl["roof_sweeps"].as_array().unwrap().iter().any(|x| x["id"].as_u64() == Some(f)));
    }
}
