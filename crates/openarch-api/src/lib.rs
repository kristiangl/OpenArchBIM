//! JSON command interface between the UI and the Rust core.
//!
//! The desktop shell and the dev server both call `Session::handle`, so the UI
//! behaves the same in the app and in a browser during development.
#![recursion_limit = "256"]

use std::collections::BTreeMap;
use std::path::PathBuf;

use openarch_model::view::*;
use openarch_model::edit::{EditOptions, Xform};
use openarch_model::tempdim::{DimEdit, Pins, TempDimSettings};
use openarch_model::dimension::{DimKind, DimRef, DimWant};
use openarch_model::spot::{SpotKind, SpotSurface};
use openarch_model::curve::{self, Curve};
use openarch_model::sketch;
use openarch_model::{SlopeArrow, SpanDirection};
use openarch_model::{mesh, symbol, Document, Element, EndJoin, FamilyCategory, Id, JoinChange, JoinCleanup, JoinKind, LocationLine, Point, Wall};

mod graphics;
mod viewfilter;
mod props;
mod schedule;
mod ifc_schedule;
mod keys;
mod rooms;
mod revisions;
mod tags;
mod ceilings;
mod soffits;
mod shafts;
mod scopeboxes;
mod matchlines;
mod phasing;
mod designopt;
mod sun;
mod warnings;
mod topo;
mod propline;
mod cad;
mod traffic;
mod callouts;
mod roofsweeps;
mod stackwalls;
mod structural;
mod areas;
mod clipboard;
mod hide;
mod stairs;
mod railings;
mod ramps;
mod colorfill;
mod guard;
mod foundations;
mod materials;
use graphics::{layers_hint, style_for, Hint, LayeredWall};
use openarch_params::{Column, ColumnKind, Project, Row, Schedule, Value as PValue};
use serde_json::{json, Value};

pub struct Session {
    pub doc: Document,
    pub path: Option<PathBuf>,
    saved_revision: u64,
    /// The group open in Edit Group, if any.
    group_editing: Option<Id>,
    /// Copy / Cut: the snapshot, and which project it came from (`doc_serial` when it was taken).
    clipboard: Option<(u64, openarch_model::clipboard::Clipboard)>,
    /// Counts the projects this session has opened, so a paste knows whether the clipboard is from this one.
    doc_serial: u64,
    /// The revision last written to a recovery copy, so a request that keeps failing writes it once.
    recovered_revision: Option<u64>,
}

impl Default for Session {
    fn default() -> Self {
        Session::new()
    }
}

type Res = Result<Value, String>;

fn ids_of(p: &Value, key: &str) -> Result<Vec<Id>, String> {
    let a = p.get(key).and_then(|v| v.as_array()).ok_or_else(|| format!("missing {key}"))?;
    Ok(a.iter().filter_map(|v| v.as_u64()).collect())
}

/// Pins a panel or mullion of a curtain wall to its type, or unpins it.
fn pin_curtain_part(d: &mut Document, id: Id, pinned: bool) -> Result<(), String> {
    use openarch_model::curtain::{part_of, CurtainRef};
    match part_of(id).ok_or("not a part of a curtain wall")? {
        (wall, CurtainRef::Panel { i, j }) => d.set_curtain_panel_pinned(wall, i, j, pinned),
        (wall, CurtainRef::Mullion { vertical, k, s }) => d.set_curtain_mullion_pinned(wall, vertical, k, s, pinned),
        (_, CurtainRef::Line { .. }) => Err("A curtain grid line is pinned when the type lays it out, and free when it was placed by hand.".into()),
    }
}

/// Ids the plan uses for the project base point and the survey point, which are not elements of
/// their own (both live in the project location). Below 2^53 so they survive JSON.
pub const SITE_BASE_ID: u64 = 4_503_599_627_370_001;
pub const SITE_SURVEY_ID: u64 = 4_503_599_627_370_002;

/// Read a family file (.oaf; the older .ibfam files are the same JSON).
fn read_annotation_file(path: &std::path::Path) -> Result<Option<(openarch_model::annotation::AnnotationFamily, Value)>, String> {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("rfa")) {
        return Ok(None); // a Revit family is binary, read by read_revit_family
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let file: Value = serde_json::from_str(&text).map_err(|e| format!("not a family file: {e}"))?;
    if file.get("format").and_then(|v| v.as_str()) != Some("openarch-annotation") { return Ok(None); }
    if file.get("version").and_then(|v| v.as_u64()) != Some(1) { return Err("unsupported annotation family file version".into()); }
    let family = serde_json::from_value(file.get("family").cloned().ok_or("missing annotation family")?).map_err(|e| format!("bad annotation family: {e}"))?;
    Ok(Some((family, file)))
}

/// A Revit family (.rfa) read into a family file, with notes on what was left out. `face` says which way up a
/// face-based one goes ("wall", the default, or "floor").
fn read_revit_family(path: &std::path::Path, face: Option<&str>) -> Result<Option<openarch_rfa::RfaFamily>, String> {
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("rfa")) {
        return Ok(None);
    }
    let face = if face == Some("floor") { openarch_rfa::FaceAs::Floor } else { openarch_rfa::FaceAs::Wall };
    openarch_rfa::read(path, face).map(Some)
}

fn read_family_file(path: &std::path::Path) -> Result<openarch_model::faminst::FamilyFile, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{} is not a family file: {e}", path.display()))
}

fn id_of(p: &Value, key: &str) -> Result<Id, String> {
    p.get(key).and_then(|v| v.as_u64()).ok_or_else(|| format!("missing {key}"))
}

fn num_of(p: &Value, key: &str) -> Result<f64, String> {
    p.get(key).and_then(|v| v.as_f64()).ok_or_else(|| format!("missing {key}"))
}

/// A wall can run up to a level (`top_level_id`, with `top_offset_mm`) instead of a fixed height.
fn set_top(w: &mut Wall, p: &Value) -> Result<(), String> {
    if let Some(t) = p.get("top_level_id").filter(|v| !v.is_null()) {
        w.top_level = Some(t.as_u64().ok_or("top_level_id must be an id")?);
        w.top_offset_mm = p.get("top_offset_mm").and_then(|v| v.as_f64()).unwrap_or(0.0);
    }
    Ok(())
}

fn point_of(v: &Value) -> Result<Point, String> {
    let a = v.as_array().filter(|a| a.len() == 2).ok_or("point must be [x, y]")?;
    Ok(Point::new(a[0].as_f64().ok_or("bad x")?, a[1].as_f64().ok_or("bad y")?))
}

/// Section points arrive as [x, y]; the model stores {x, y}.
fn section_patch_points(patch: &mut Value) -> Result<(), String> {
    for key in ["start", "end"] {
        if let Some(v) = patch.get(key).cloned() {
            let pt = point_of(&v)?;
            patch[key] = json!({ "x": pt.x, "y": pt.y });
        }
    }
    if let Some(bends) = patch.get("bends").and_then(|v| v.as_array()).cloned() {
        let pts: Result<Vec<Value>, String> = bends.iter().map(|b| point_of(b).map(|p| json!({ "x": p.x, "y": p.y }))).collect();
        patch["bends"] = Value::Array(pts?);
    }
    Ok(())
}

/// What a 2D view shows of its detail lines, regions and text notes (paper mm, round the view's origin), with the
/// lists the tools need. Plans, elevations and sections all send it.
/// The images placed in a view or on a sheet, without their pictures (`image_data` sends those, once): centre,
/// size on paper, and a key that changes with the picture.
fn images_json(d: &Document, view: Id) -> Value {
    json!(d.images_in(view).into_iter().filter(|(id, _)| !d.hidden_in(view, *id)).map(|(id, i)| json!({
        "id": id, "at": { "x": i.at.x, "y": i.at.y }, "width_mm": i.width_mm, "height_mm": i.height_mm(), "pinned": i.pinned,
        "name": i.name, "key": format!("{id}:{}:{}", i.data.len(), &i.data[i.data.len().saturating_sub(16)..]),
    })).collect::<Vec<_>>())
}

/// The symbols placed in a view or on a sheet: where, turned how far, and their family's drawing (paper mm).
/// A view's work plane, with its name ({ plane, name }), or null.
fn work_plane_json(d: &Document, view: Id) -> Value {
    match d.work_plane_of(view) {
        Some(w @ openarch_model::workplane::WorkPlane::Level { id }) => json!({ "plane": w, "name": d.level(id).map_or(String::new(), |l| format!("Level : {}", l.name)) }),
        Some(w @ openarch_model::workplane::WorkPlane::RefPlane { id }) => json!({ "plane": w, "name": d.ref_plane(id).map_or(String::new(), |r| format!("Reference Plane : {}", if r.name.is_empty() { format!("({id})") } else { r.name.clone() })) }),
        None => Value::Null,
    }
}

fn symbols_json(d: &Document, view: Id) -> Value {
    // a scale bar is drawn for the view's scale
    let scale = d.view(view).and_then(|_| d.effective_settings(view)).map_or(1.0, |st| st.scale as f64);
    // a north arrow in a plan points to true north
    let north = if d.view(view).is_some_and(|v| v.view_kind.is_plan()) { d.project_location().map_or(0.0, |(_, l)| l.angle_true_north_deg) } else { 0.0 };
    json!(d.symbols_in(view).into_iter().filter(|(id, _)| !d.hidden_in(view, *id)).filter_map(|(id, s)| {
        let fam = d.annotation_family(s.family)?;
        let bar = fam.scale_bar_mm.map(|_| fam.scale_bar_drawing(scale));
        let f = bar.as_ref().unwrap_or(fam);
        Some(json!({ "id": id, "at": { "x": s.at.x, "y": s.at.y }, "rotation_deg": s.rotation_deg + if fam.points_north { north } else { 0.0 }, "pinned": s.pinned, "name": f.name,
            "family": d.symbol_drawing(f, false), "labels": d.symbol_texts(f, &|_| None, false) }))
    }).collect::<Vec<_>>())
}

fn detail_json(d: &Document, vid: Id, settings: &openarch_model::view::ViewSettings) -> serde_json::Map<String, Value> {
    let ann_shown = |cat: &str| settings.overrides.annotation.get(cat).is_none_or(|o| o.visible);
    let scale = settings.scale as f64;
    let v = json!({
        "detail": d.detail_paths(vid, scale, ann_shown("Lines"), ann_shown("Detail Items")),
        "detail_lines": d.detail_lines(vid).iter().filter(|(id, _)| !d.hidden_in(vid, *id)).map(|(id, l)| json!({ "id": id, "style": l.style, "pinned": l.pinned, "insulation": l.insulation, "entry": describe_curve(&l.curve) })).collect::<Vec<_>>(),
        // the Model Line session's lines: a plan's, or those on an elevation's or section's work plane, in its frame
        "model_lines": d.model_lines_drawn(vid, match d.work_plane_of(vid) { Some(openarch_model::workplane::WorkPlane::RefPlane { id }) => Some(id), _ => None })
            .iter().filter(|_| d.view(vid).is_some_and(|v| v.view_kind.is_plan()) || d.work_plane_of(vid).is_some())
            .map(|(id, l, c)| json!({ "id": id, "style": l.style, "pinned": l.pinned, "entry": describe_curve(c) })).collect::<Vec<_>>(),
        "work_plane": work_plane_json(d, vid),
        "text_notes": if ann_shown("Text Notes") { d.text_note_draws(vid, scale) } else { vec![] },
        "regions": d.detail_regions(vid).iter().filter(|(id, _)| !d.hidden_in(vid, *id)).map(|(id, r)| json!({ "id": id, "masking": r.masking, "region_type": r.region_type, "pinned": r.pinned })).collect::<Vec<_>>(),
        "line_styles": d.line_styles(),
        "filled_region_types": d.filled_region_types().iter().map(|(id, t)| json!({ "id": id, "name": t.name })).collect::<Vec<_>>(),
    });
    match v {
        Value::Object(o) => o,
        _ => serde_json::Map::new(),
    }
}

/// An annotation family as a view draws it: its body and pointer as paths in paper mm.
fn symbol_json(d: &Document, id: Id, f: &openarch_model::annotation::AnnotationFamily) -> Value {
    let dr = d.symbol_drawing(f, false);
    json!({ "id": id, "body": dr.body, "pointer": dr.pointer })
}

/// A section as the plan draws it: the corners of its line, its runs and jogs (for their grips, counted from the
/// head), the view box, the break in this plan if there is one, and its marker.
fn section_json(d: &Document, id: Id, s: &openarch_model::section::Section, plan: Id) -> Value {
    let (right, look) = s.axes().unwrap_or((Point::new(1.0, 0.0), Point::new(0.0, 1.0)));
    let dr = s.drawn();
    let runs: Vec<Value> = dr.as_ref().map_or(vec![], |dr| dr.runs.iter().map(|&(s0, s1, dd)| { let (a, b) = (dr.at(s0, dd), dr.at(s1, dd)); json!({ "a": [a.x, a.y], "b": [b.x, b.y] }) }).collect());
    let jogs: Vec<Value> = dr.as_ref().map_or(vec![], |dr| dr.runs.windows(2).map(|w| { let (a, b) = (dr.at(w[0].1, w[0].2), dr.at(w[1].0, w[1].2)); json!({ "a": [a.x, a.y], "b": [b.x, b.y] }) }).collect());
    // the view box: the left end of the view, across it and how deep (a reference section looks at nothing)
    let depth = s.view.and_then(|v| d.elevation_frame(v)).map(|f| f.depth_mm).filter(|v| *v < 1.0e6);
    let frame = s.view_runs().map(|(o, r)| json!({ "o": [o.x, o.y], "right": [right.x, right.y], "look": [look.x, look.y], "width": r.last().map_or(0.0, |r| r.u1), "depth": depth }));
    let symbols = d.section_symbols(s);
    let family = d.section_marker_family(symbols.0);
    json!({
        "id": id, "view_id": s.reference.or(s.view), "name": s.reference.or(s.view).and_then(|v| d.view(v)).map(|v| v.name.clone()),
        "reference": s.reference.is_some(),
        "start": [s.start.x, s.start.y], "end": [s.end.x, s.end.y], "flipped": s.flipped, "look": [look.x, look.y],
        "pts": s.points().iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(), "runs": runs, "jogs": jogs, "frame": frame,
        "path_length": s.path_length(),
        "gap": s.break_in(plan).map(|b| json!({ "head_mm": b.head_mm, "tail_mm": b.tail_mm })),
        "broken_style": family.map(|(_, f)| f.broken_style),
        "pinned": s.pinned, "level_id": s.level, "far_clip": s.far_clip, "depth": depth,
        "family": family.map(|(fid, f)| symbol_json(d, fid, f)),
        "labels": d.section_labels(s),
        "tail_family": symbols.1.and_then(|f| d.section_marker_family(Some(f))).map(|(fid, f)| symbol_json(d, fid, f)),
        "start_marker": s.start_marker, "end_marker": s.end_marker,
    })
}

fn end_of(p: &Value) -> Result<u8, String> {
    match p.get("end").and_then(|v| v.as_u64()) {
        Some(e @ (0 | 1)) => Ok(e as u8),
        _ => Err("end must be 0 (start) or 1 (end)".into()),
    }
}

fn kind_name(k: JoinKind) -> &'static str {
    match k {
        JoinKind::Butt => "butt",
        JoinKind::Miter => "miter",
        JoinKind::SquareOff => "square_off",
    }
}

fn cleanup_name(c: JoinCleanup) -> &'static str {
    match c {
        JoinCleanup::UseView => "use_view",
        JoinCleanup::Clean => "clean",
        JoinCleanup::DontClean => "dont_clean",
    }
}

fn pt(p: &Point) -> Value {
    json!([p.x, p.y])
}

const LOCATION_LINES: [(&str, LocationLine, &str); 6] = [
    ("wall_centreline", LocationLine::WallCentreline, "Wall Centerline"),
    ("core_centreline", LocationLine::CoreCentreline, "Core Centerline"),
    ("finish_face_exterior", LocationLine::FinishFaceExterior, "Finish Face: Exterior"),
    ("finish_face_interior", LocationLine::FinishFaceInterior, "Finish Face: Interior"),
    ("core_face_exterior", LocationLine::CoreFaceExterior, "Core Face: Exterior"),
    ("core_face_interior", LocationLine::CoreFaceInterior, "Core Face: Interior"),
];

impl Session {
    pub fn new() -> Self {
        let doc = Document::new_project();
        Session { saved_revision: doc.revision(), doc, path: None, group_editing: None, clipboard: None, doc_serial: 0, recovered_revision: None }
    }

    /// Answers one request. A panic anywhere inside it is caught here: the project is put back as it was before
    /// the request and the caller gets an error, so one fault does not end the session and lose the work in it.
    pub fn handle(&mut self, method: &str, p: &Value) -> Res {
        self.guarded(method, |s| s.handle_unguarded(method, p))
    }

    fn handle_unguarded(&mut self, method: &str, p: &Value) -> Res {
        // what each view's filters match, for whatever is about to be drawn
        self.prime_filters();
        #[cfg(test)]
        if method == "test_panic" {
            // half a step, then a fault: what a bug in a command looks like
            let levels = p.get("levels").and_then(|v| v.as_u64()).unwrap_or(0);
            return self.doc.grouped("Test", |d| {
                for i in 0..levels {
                    d.add_level(Some(&format!("Panic {i}")), 9000.0 + i as f64, false)?;
                }
                panic!("test fault")
            });
        }
        // a dependent view shows and takes annotations as its primary does (it draws through its own crop)
        let remapped;
        let p = match p.get("view_id").and_then(|v| v.as_u64()).and_then(|v| self.doc.primary_of(v)) {
            Some(primary) if !matches!(method, "plan" | "place_view" | "view_print" | "duplicate_view" | "patch_view" | "convert_to_independent") => {
                let mut q = p.clone();
                q["view_id"] = json!(primary);
                remapped = q;
                &remapped
            }
            _ => p,
        };
        // a view's drawing shows its Temporary Hide/Isolate, or Reveal Hidden Elements
        if matches!(method, "plan" | "scene" | "elevation") {
            return self.drawn(method, p, |s| s.handle_inner(method, p));
        }
        self.handle_inner(method, p)
    }

    fn handle_inner(&mut self, method: &str, p: &Value) -> Res {
        if let Some(r) = self.handle_hide(method, p) {
            return r;
        }
        if let Some(r) = self.handle_stairs(method, p) {
            return r;
        }
        if let Some(r) = self.handle_railings(method, p) {
            return r;
        }
        if let Some(r) = self.handle_ramps(method, p) {
            return r;
        }
        if let Some(r) = self.handle_tags(method, p) {
            return r;
        }
        if let Some(r) = self.handle_foundations(method, p) {
            return r;
        }
        if let Some(r) = self.handle_scope_boxes(method, p) {
            return r;
        }
        if let Some(r) = self.handle_matchlines(method, p) {
            return r;
        }
        if let Some(r) = self.handle_shafts(method, p) {
            return r;
        }
        if let Some(r) = self.handle_soffits(method, p) {
            return r;
        }
        if let Some(r) = self.handle_ceilings(method, p) {
            return r;
        }
        if let Some(r) = self.handle_phasing(method, p) {
            return r;
        }
        if let Some(r) = self.handle_design_options(method, p) {
            return r;
        }
        if let Some(r) = self.handle_sun(method, p) {
            return r;
        }
        if let Some(r) = self.handle_warnings(method, p) {
            return r;
        }
        if let Some(r) = self.handle_structural(method, p) {
            return r;
        }
        if let Some(r) = self.handle_traffic(method, p) {
            return r;
        }
        if let Some(r) = self.handle_roof_sweeps(method, p) {
            return r;
        }
        if let Some(r) = self.handle_stacked_walls(method, p) {
            return r;
        }
        if let Some(r) = self.handle_callouts(method, p) {
            return r;
        }
        if let Some(r) = self.handle_propline(method, p) {
            return r;
        }
        if let Some(r) = self.handle_cad(method, p) {
            return r;
        }
        if let Some(r) = self.handle_viewfilter(method, p) {
            return r;
        }
        if let Some(r) = self.handle_topo(method, p) {
            return r;
        }
        if let Some(r) = self.handle_areas(method, p) {
            return r;
        }
        if let Some(r) = self.handle_color_fills(method, p) {
            return r;
        }
        if let Some(r) = self.handle_clipboard(method, p) {
            return r;
        }
        match method {
            "add_project_parameter" => self.create_project_parameter(p),
            "project_parameters" => Ok(self.project_parameters_json()),
            "edit_project_parameter" => self.edit_project_parameter(p),
            "remove_project_parameter" => { self.doc.remove_project_parameter(id_of(p, "id")?)?; Ok(self.project_parameters_json()) }
            "add_key_row" => Ok(json!({ "row": self.doc.add_key_row(id_of(p, "id")?)? })),
            "patch_key_row" => { self.doc.patch_key_row(id_of(p, "id")?, id_of(p, "row")?, p.get("patch").ok_or("missing patch")?)?; Ok(json!({})) },
            "delete_key_rows" => { self.doc.delete_key_rows(id_of(p, "id")?, &ids_of(p, "rows")?)?; Ok(json!({})) },
            "patch_element_keys" | "patch_project_values" => {
                let ids = if p["ids"].is_array() { ids_of(p, "ids")? } else { vec![id_of(p, "id")?] };
                let patch = p.get("patch").ok_or("missing patch")?;
                self.doc.grouped("Change instance parameters", |d| {
                    if method == "patch_element_keys" {
                        for (schedule, key) in patch["keys"].as_object().ok_or("missing keys")? {
                            let schedule: Id = schedule.parse().map_err(|_| "invalid schedule ID")?;
                            let row = if key.is_null() { None } else { Some(key.as_u64().ok_or("invalid key ID")?) };
                            d.assign_key(schedule, &ids, row)?;
                        }
                    } else {
                        for (parameter, value) in patch["values"].as_object().ok_or("missing values")? {
                            let parameter: Id = parameter.parse().map_err(|_| "invalid parameter ID")?;
                            for id in &ids { d.set_project_value(parameter, *id, value.clone())?; }
                        }
                    }
                    Ok(())
                })?;
                Ok(json!({}))
            }
            "embedded_categories" => Ok(json!(openarch_model::FamilyCategory::all().iter().map(|c|c.label()).collect::<Vec<_>>())),
            "revisions" => Ok(self.revision_data()),
            "add_revision" => Ok(json!({"id":self.doc.add_revision(p["sequence"].as_str().unwrap_or("numeric"))?})),
            "patch_revision" => {self.doc.patch_revision(id_of(p,"id")?,&p["patch"])?;Ok(json!({}))},
            "set_revision_settings" => {self.doc.set_revision_settings(serde_json::from_value(p["settings"].clone()).map_err(|e|e.to_string())?)?;Ok(json!({}))},
            "reorder_revisions" => {self.doc.reorder_revisions(&serde_json::from_value::<Vec<Id>>(p["ids"].clone()).map_err(|e|e.to_string())?)?;Ok(json!({}))},
            "merge_revisions" => {self.doc.merge_revisions(id_of(p,"source")?,id_of(p,"target")?)?;Ok(json!({}))},
            "set_sheet_revisions" => {self.doc.set_sheet_revisions(id_of(p,"sheet_id")?,serde_json::from_value(p["ids"].clone()).map_err(|e|e.to_string())?)?;Ok(json!({}))},
            "set_revision_table" => self.set_revision_table(p),
            "revision_drawing" => Ok(revisions::drawing(&self.doc,id_of(p,"view_id")?)),
            "add_revision_cloud" => {let c=serde_json::from_value(p["cloud"].clone()).map_err(|e|e.to_string())?;Ok(json!({"id":self.doc.add_revision_cloud(c,p["tag"].as_bool().unwrap_or(true))?}))},
            "patch_revision_cloud" => {self.doc.patch_revision_cloud(id_of(p,"id")?,&p["patch"])?;Ok(json!({}))},
            "add_revision_tag" => Ok(json!({"id":self.doc.add_revision_tag(id_of(p,"view_id")?,id_of(p,"cloud_id")?,point_of(&p["point"])?)?})),
            "patch_revision_tag" => {self.doc.patch_revision_tag(id_of(p,"id")?,&p["patch"])?;Ok(json!({}))},
            "rooms" => Ok(json!(self.doc.rooms().iter().map(|(id,r)|json!({"id":id,"at":r.at,"level":r.level,"number":r.number,"name":r.name})).collect::<Vec<_>>())),
            "place_all_rooms" => {let level=id_of(p,"level_id")?;let faces=self.doc.room_faces(level);let points:Vec<_>=faces.iter().filter_map(|r|{let(pts,tris)=openarch_model::geom::triangulate_region(r)?;let t=tris.first()?;Some(Point::new((pts[t[0]].x+pts[t[1]].x+pts[t[2]].x)/3.0,(pts[t[0]].y+pts[t[1]].y+pts[t[2]].y)/3.0))}).filter(|p|self.doc.room_at(level,*p).is_none()).collect();let view=p["view_id"].as_u64().filter(|_|p["tag"].as_bool().unwrap_or(true));let ids=self.doc.grouped("Place rooms automatically",|d|points.into_iter().map(|p|d.add_room(level,Some(p),view)).collect::<Result<Vec<_>,_>>())?;Ok(json!({"ids":ids}))},
            "add_room" => self.add_room_api(p),
            "patch_room" => { self.doc.patch_room(id_of(p,"id")?,p.get("patch").ok_or("missing patch")?)?;Ok(json!({})) },
            "unplace_room" => { self.doc.unplace_room(id_of(p,"id")?)?;Ok(json!({})) },
            "place_room" => { self.doc.place_unplaced_room(id_of(p,"id")?,id_of(p,"level_id")?,point_of(p.get("point").ok_or("missing point")?)?)?;Ok(json!({})) },
            "room_settings" => Ok(json!(self.doc.room_settings())),
            "set_room_settings" => { let settings=serde_json::from_value(p.get("settings").cloned().ok_or("missing settings")?).map_err(|e|e.to_string())?;self.doc.set_room_settings(settings)?;Ok(json!({})) },
            "room_at" => { let level=id_of(p,"level_id")?;let point=point_of(p.get("point").ok_or("missing point")?)?;Ok(json!({"id":self.doc.room_at(level,point)})) },
            "add_room_tag" => { let room=if let Some(id)=p["room_id"].as_u64().or_else(||p["room"].as_u64()){id}else{self.doc.room_at(id_of(p,"level_id")?,point_of(p.get("point").ok_or("missing point")?)?).ok_or("No room at this point")?};Ok(json!({"id":self.doc.add_room_tag(id_of(p,"view_id")?,room,point_of(p.get("point").ok_or("missing point")?)?)?})) },
            "patch_room_tag" => {self.doc.patch_room_tag(id_of(p,"id")?,p.get("patch").ok_or("missing patch")?)?;Ok(json!({}))},
            "patch_room_separation" => {let id=id_of(p,"id")?;let Some(Element::RoomSeparation(old))=self.doc.get(id)else{return Err("not a room separator".into())};let new:openarch_model::rooms::RoomSeparation=openarch_model::doc::apply_patch(old,&p["patch"])?;if old.pinned&&old.curve!=new.curve{return Err("Unpin the separator before changing it.".into());}if new.level!=old.level||new.curve.length()<0.1||new.curve.tessellate(1.0).iter().any(|p|!p.x.is_finite()||!p.y.is_finite()){return Err("Invalid room separation curve.".into());}self.doc.transact("Room separation",|tx|tx.update(id,Element::RoomSeparation(new)))?;Ok(json!({}))},
            "set_room_separators" => {let curves:Vec<Curve>=p["curves"].as_array().ok_or("missing curves")?.iter().map(|v|serde_json::from_value(v.clone()).map_err(|e|e.to_string())).collect::<Result<_,_>>()?;Ok(json!({"ids":self.doc.add_room_separators(id_of(p,"level_id")?,curves)?}))},
            "doc_info" => Ok(self.doc_info()),
            "standards" => graphics::standards(&self.doc),
            "patch_object_styles" => graphics::patch_object_styles(&mut self.doc, p),
            // the Line Styles window (Manage > Additional Settings): how much each style is used, renaming and deleting
            "line_style_usage" => Ok(json!(self.doc.line_style_usage())),
            "rename_line_style" => {
                self.doc.rename_line_style(p.get("from").and_then(|v| v.as_str()).ok_or("missing from")?, p.get("to").and_then(|v| v.as_str()).ok_or("missing to")?)?;
                Ok(json!({}))
            }
            "delete_line_style" => {
                self.doc.delete_line_style(p.get("name").and_then(|v| v.as_str()).ok_or("missing name")?, p.get("replace_with").and_then(|v| v.as_str()).ok_or("missing replace_with")?)?;
                Ok(json!({}))
            }
            "patch_line_weights" => graphics::patch_line_weights(&mut self.doc, p),
            "add_style_item" => graphics::add_style_item(&mut self.doc, p),
            "patch_style_item" => graphics::patch_style_item(&mut self.doc, p),
            "delete_style_item" => graphics::delete_style_item(&mut self.doc, p),
            // the Material Manager's appearance: generator, image maps, Realistic textures, baking and the user library
            "material_presets" => materials::presets(),
            "material_maps" => materials::maps(&self.doc, p),
            "material_textures" => materials::textures(&self.doc, p),
            "material_load_map" => materials::load_map(&mut self.doc, p),
            "material_export" => materials::export(&self.doc, p),
            "material_library_dir" => Ok(json!({ "dir": materials::default_library_dir().to_string_lossy() })),
            "material_library_list" => materials::library_list(p),
            "material_library_save" => materials::library_save(&mut self.doc, p),
            "material_library_update" => materials::library_update(&mut self.doc, p),
            "material_library_import" => materials::library_import(&mut self.doc, p),
            "material_library_delete" => materials::library_delete(p),
            "material_library_add_category" => materials::library_add_category(p),
            "material_library_move" => materials::library_move(p),
            "material_update_generated" => materials::update_generated(&mut self.doc, p),
            "material_generated_status" => Ok(json!({ "version": openarch_model::matgen::GENERATOR_VERSION, "outdated": self.doc.outdated_generated().into_iter().map(|(id, n)| json!({ "id": id, "name": n })).collect::<Vec<_>>() })),
            "plan" => self.plan(p),
            "scene" => Ok(self.scene(p)),
            "patch_wall" => {
                self.doc.patch_wall(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            "patch_view" => {
                self.doc.patch_view(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            "patch_view_template" => {
                self.doc.patch_view_template(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            // { id, mode?: "duplicate" | "with_detailing" | "dependent" }
            "duplicate_view" => {
                let mode = match p.get("mode") { Some(m) if !m.is_null() => serde_json::from_value(m.clone()).map_err(|e| format!("bad mode: {e}"))?, _ => openarch_model::dependent::DuplicateMode::Duplicate };
                Ok(json!({ "id": self.doc.duplicate_view_as(id_of(p, "id")?, mode)? }))
            }
            "convert_to_independent" => { self.doc.convert_to_independent(id_of(p, "id")?)?; Ok(json!({})) }
            // Annotate > Symbol: the generic annotation families (none yet: the North Arrow comes with the first one)
            "symbol_families" => Ok(json!({ "families": self.doc.symbol_families().iter().map(|(id, f)| json!({ "id": id, "name": f.name })).collect::<Vec<_>>() })),
            // { view_id (a view or a sheet), family_id?, point, rotation_deg? }
            "add_symbol" => {
                let builtin = if p.get("builtin").and_then(|v| v.as_str()) == Some("scale_bar") { openarch_model::annsymbol::BuiltinSymbol::ScaleBar } else { openarch_model::annsymbol::BuiltinSymbol::NorthArrow };
                Ok(json!({ "id": self.doc.add_symbol_of(id_of(p, "view_id")?, p.get("family_id").and_then(|v| v.as_u64()), builtin, point_of(p.get("point").ok_or("missing point")?)?, p.get("rotation_deg").and_then(|v| v.as_f64()).unwrap_or(0.0))? }))
            }
            // Insert > Image: { view_id (a view or a sheet), path, point, width_mm? }
            "add_image" => {
                let path = PathBuf::from(p.get("path").and_then(|v| v.as_str()).ok_or("missing path")?);
                let bytes = std::fs::read(&path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
                let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                Ok(json!({ "id": self.doc.add_image(id_of(p, "view_id")?, &bytes, &name, point_of(p.get("point").ok_or("missing point")?)?, p.get("width_mm").and_then(|v| v.as_f64()))? }))
            }
            // the picture itself, for drawing: { mime, data (base64) }
            "image_data" => { let i = self.doc.image(id_of(p, "id")?).ok_or("not an image")?; Ok(json!({ "mime": i.mime, "data": i.data })) }
            "patch_image" => { self.doc.patch_image(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?; Ok(json!({})) }
            "new_symbol_family" => Ok(json!({ "id": self.doc.new_symbol_family(p.get("name").and_then(|v| v.as_str()).ok_or("missing name")?)? })),
            "patch_symbol" => { self.doc.patch_symbol(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?; Ok(json!({})) }
            // View > Legend: { name?, scale? }
            "add_legend_view" => Ok(json!({ "id": self.doc.add_legend_view(p.get("name").and_then(|v| v.as_str()), p.get("scale").and_then(|v| v.as_u64()).unwrap_or(50) as u32)? })),
            // Legend Component: { view_id, type_id, point, length_mm? }
            "add_legend_component" => Ok(json!({ "id": self.doc.add_legend_component(id_of(p, "view_id")?, id_of(p, "type_id")?, point_of(p.get("point").ok_or("missing point")?)?, p.get("length_mm").and_then(|v| v.as_f64()))? })),
            "patch_legend_component" => { self.doc.patch_legend_component(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?; Ok(json!({})) }
            // the types a legend component can show, for the tool's list
            "legend_types" => {
                let d = &self.doc;
                let mut out: Vec<Value> = d.iter().filter(|(id, _)| d.legend_kind(*id).is_some()).map(|(id, _)| json!({ "id": id, "label": d.legend_type_label(id), "kind": format!("{:?}", d.legend_kind(id).unwrap()) })).collect();
                out.sort_by(|a, b| a["label"].as_str().cmp(&b["label"].as_str()));
                Ok(json!({ "types": out }))
            }
            // View > Drafting View: { name?, scale? }
            "add_drafting_view" => Ok(json!({ "id": self.doc.add_drafting_view(p.get("name").and_then(|v| v.as_str()), p.get("scale").and_then(|v| v.as_u64()).unwrap_or(10) as u32)? })),
            // View > 3D View: the default {3D} view, made again if it has been deleted
            // Split Element and Split with Gap on a wall: { id, point, gap_mm? }
            "split_wall" => {
                let nid = self.doc.split_wall(id_of(p, "id")?, point_of(p.get("point").ok_or("missing point")?)?, p.get("gap_mm").and_then(|v| v.as_f64()).unwrap_or(0.0))?;
                Ok(json!({ "id": nid }))
            }
            // Camera: { level_id, eye: [x, y], target: [x, y] } -> { id } of a new perspective 3D view
            "add_camera_view" => {
                let id = self.doc.add_camera_view(id_of(p, "level_id")?, point_of(p.get("eye").ok_or("missing eye")?)?, point_of(p.get("target").ok_or("missing target")?)?)?;
                Ok(json!({ "id": id }))
            }
            "default_3d_view" => {
                use openarch_model::view::ViewKind;
                if let Some((id, _)) = self.doc.views().into_iter().find(|(_, v)| v.view_kind == ViewKind::ThreeD && v.name == "{3D}") {
                    return Ok(json!({ "id": id, "made": false }));
                }
                let id = self.doc.transact("Default 3D view", |tx| Ok(tx.add(Element::View(openarch_model::view::View::three_d("{3D}")))))?;
                Ok(json!({ "id": id, "made": true }))
            }
            "create_plan_views" => {
                let levels: Vec<Id> = p.get("levels").and_then(|v| v.as_array()).ok_or("missing levels")?.iter().filter_map(|v| v.as_u64()).collect();
                let skip = p.get("skip_existing").and_then(|v| v.as_bool()).unwrap_or(true);
                let scale = p.get("scale").and_then(|v| v.as_u64()).map(|s| s as u32);
                Ok(json!({ "ids": self.doc.create_plan_views(id_of(p, "view_type")?, &levels, skip, scale)? }))
            }
            "add_floor_plan" => {
                let name = p.get("name").and_then(|v| v.as_str()).ok_or("missing name")?;
                Ok(json!({ "id": self.doc.add_floor_plan(id_of(p, "level_id")?, name)? }))
            }
            "create_view_template" => {
                let name = p.get("name").and_then(|v| v.as_str()).ok_or("missing name")?;
                Ok(json!({ "id": self.doc.create_view_template(name, id_of(p, "view_id")?)? }))
            }
            "view_template" => self.view_template_info(id_of(p, "id")?),
            "view_graphics" => self.view_graphics(id_of(p, "view_id")?),
            "view_range" => self.view_range(id_of(p, "view_id")?),
            "hide_elements" => {
                let vid = id_of(p, "view_id")?;
                let ids: Vec<Id> = p.get("ids").and_then(|v| v.as_array()).ok_or("missing ids")?.iter().filter_map(|v| v.as_u64()).collect();
                let hide = p.get("hide").and_then(|v| v.as_bool()).unwrap_or(true);
                let mut set = self.doc.view(vid).ok_or("not a view")?.hidden_elements.clone();
                for i in ids {
                    if hide { set.insert(i); } else { set.remove(&i); }
                }
                self.doc.patch_view(vid, &json!({ "hidden_elements": set }))?;
                Ok(json!({}))
            }
            "describe" => {
                let id = id_of(p, "id")?;
                let mut v = self.describe(id)?;
                self.lock_group_member(id, &mut v);
                Ok(v)
            }
            "elevation" => self.elevation_json(id_of(p, "view_id")?),
            "add_level" => {
                let name = p.get("name").and_then(|v| v.as_str());
                let elev = num_of(p, "elevation")?;
                // plans are made when wanted (View > Plan Views), unless the Level tool's Make Plan View asks
                let make_plan = p.get("make_plan").and_then(|v| v.as_bool()).unwrap_or(false);
                Ok(json!({ "id": self.doc.add_level(name, elev, make_plan)? }))
            }
            "patch_level" => {
                self.doc.patch_level(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            "delete_level" => {
                self.doc.delete_level(id_of(p, "id")?)?;
                Ok(json!({}))
            }
            "add_elevation_marker" => {
                let slots: Vec<bool> = p.get("slots").and_then(|v| v.as_array()).map(|a| a.iter().map(|v| v.as_bool().unwrap_or(false)).collect()).unwrap_or_else(|| vec![true, false, false, false]);
                let mut s4 = [false; 4];
                for (k, v) in slots.iter().take(4).enumerate() {
                    s4[k] = *v;
                }
                let rot = p.get("rotation_deg").and_then(|v| v.as_f64()).unwrap_or(0.0);
                Ok(json!({ "id": self.doc.add_elevation_marker(id_of(p, "level_id")?, point_of(p.get("point").ok_or("missing point")?)?, rot, s4)? }))
            }
            "add_section" => {
                // { level_id, start: [x, y], end: [x, y], flipped, reference: view id (a reference section, no view of its own) }
                let flipped = p.get("flipped").and_then(|v| v.as_bool()).unwrap_or(false);
                let (level, start, end) = (id_of(p, "level_id")?, point_of(p.get("start").ok_or("missing start")?)?, point_of(p.get("end").ok_or("missing end")?)?);
                let id = match p.get("reference").and_then(|v| v.as_u64()) {
                    Some(target) => self.doc.add_reference_section(level, start, end, flipped, target)?,
                    None => self.doc.add_section(level, start, end, flipped)?,
                };
                Ok(json!({ "id": id, "view_id": self.doc.section(id).and_then(|s| s.view) }))
            }
            "move_section_end" => {
                self.doc.move_section_end(id_of(p, "id")?, end_of(p)? as usize, point_of(p.get("point").ok_or("missing point")?)?)?;
                Ok(json!({}))
            }
            "patch_section" => {
                // patch: any of start, end ([x, y]), bends ([[x, y], ...]), flipped, far_clip, far_clip_mm, z_range, pinned, family,
                // fold_lines, reference (the view a reference section points at)
                let mut patch = p.get("patch").cloned().ok_or("missing patch")?;
                section_patch_points(&mut patch)?;
                self.doc.patch_section(id_of(p, "id")?, &patch)?;
                Ok(json!({}))
            }
            "section_edit" => {
                // { id, op: "split" (at, to) | "move_run" (index, to) | "move_jog" (index, to), preview } -> { pts }
                use openarch_model::section::SectionEdit;
                let to = point_of(p.get("to").ok_or("missing to")?)?;
                let index = || p.get("index").and_then(|v| v.as_u64()).map(|v| v as usize).ok_or("missing index");
                let edit = match p.get("op").and_then(|v| v.as_str()) {
                    Some("split") => SectionEdit::Split { at: point_of(p.get("at").ok_or("missing at")?)?, to },
                    Some("move_run") => SectionEdit::MoveRun { index: index()?, to },
                    Some("move_jog") => SectionEdit::MoveJog { index: index()?, to },
                    _ => return Err("op must be split, move_run or move_jog".into()),
                };
                let preview = p.get("preview").and_then(|v| v.as_bool()).unwrap_or(false);
                let pts = self.doc.edit_section(id_of(p, "id")?, edit, preview)?;
                Ok(json!({ "pts": pts.iter().map(|q| [q.x, q.y]).collect::<Vec<_>>() }))
            }
            "section_break" => {
                // { id, view_id } breaks the line in that plan or joins it again; { id, view_id, head_mm, tail_mm } sets the ends
                let (id, view) = (id_of(p, "id")?, id_of(p, "view_id")?);
                match (p.get("head_mm").and_then(|v| v.as_f64()), p.get("tail_mm").and_then(|v| v.as_f64())) {
                    (Some(h), Some(t)) => {
                        self.doc.set_section_break(id, view, h, t)?;
                        Ok(json!({ "broken": true }))
                    }
                    _ => Ok(json!({ "broken": self.doc.toggle_section_break(id, view)? })),
                }
            }
            "reference_targets" => Ok(json!(self.doc.reference_targets().iter().map(|(id, v)| json!({ "id": id, "name": v.name, "view_kind": v.view_kind })).collect::<Vec<_>>())),
            "patch_marker" => {
                // { rotation_deg, pinned, point, slot_on: { "0": true } }
                let id = id_of(p, "id")?;
                let patch = p.get("patch").ok_or("missing patch")?;
                let m = self.doc.elevation_marker(id).ok_or("not an elevation marker")?.clone();
                self.doc.grouped("Change elevation marker", |d| {
                    if let Some(on) = patch.get("slot_on").and_then(|v| v.as_object()) {
                        for (k, v) in on {
                            let slot: usize = k.parse().map_err(|_| "bad pointer".to_string())?;
                            d.set_marker_slot(id, slot, v.as_bool().unwrap_or(false))?;
                        }
                    }
                    if d.elevation_marker(id).is_none() {
                        return Ok(());
                    }
                    if let Some(pin) = patch.get("pinned").and_then(|v| v.as_bool()) {
                        d.set_pinned(&[id], pin)?;
                    }
                    let rot = patch.get("rotation_deg").and_then(|v| v.as_f64()).unwrap_or(m.rotation_deg);
                    let pos = match patch.get("point") {
                        Some(v) => point_of(v)?,
                        None => m.position,
                    };
                    if let Some(view_type) = patch.get("view_type") {
                        let view = m.slots.iter().flatten().next().copied().ok_or("the marker has no view")?;
                        d.patch_view(view, &json!({ "view_type": view_type }))?;
                    }
                    if let Some(f) = patch.get("family") {
                        let fam = f.as_u64();
                        if fam.is_some_and(|f| !d.annotation_family(f).is_some_and(|x| x.kind == openarch_model::annotation::AnnotationKind::ElevationMarker)) {
                            return Err("the marker needs an elevation marker family".into());
                        }
                        d.set_marker_family(id, fam)?;
                    }
                    d.set_marker_pose(id, pos, rot)
                })?;
                Ok(json!({}))
            }
            "move_site_point" => {
                let which = match p.get("which").and_then(|v| v.as_str()) {
                    Some("base") => openarch_model::site::SitePoint::Base,
                    Some("survey") => openarch_model::site::SitePoint::Survey,
                    _ => return Err("which is base or survey".into()),
                };
                let to = point_of(p.get("point").ok_or("missing point")?)?;
                let (_, loc) = self.doc.project_location().ok_or("the project has no location")?;
                let z = match which {
                    openarch_model::site::SitePoint::Base => loc.base.z,
                    openarch_model::site::SitePoint::Survey => loc.survey.z,
                };
                self.doc.move_site_point(which, openarch_model::site::P3 { x: to.x, y: to.y, z })?;
                Ok(json!({}))
            }
            "add_grid" => {
                // { curves: [Curve JSON], type_id?, name? }: a line, an arc or a chain of them
                let curves: Vec<Curve> = serde_json::from_value(p.get("curves").cloned().ok_or("missing curves")?).map_err(|e| format!("bad curves: {e}"))?;
                let t = p.get("type_id").and_then(|v| v.as_u64());
                Ok(json!({ "id": self.doc.add_grid(curves, t, p.get("name").and_then(|v| v.as_str()))? }))
            }
            "patch_grid" => {
                self.doc.patch_grid(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            // ---- detail items: detail lines, filled and masking regions (openarch_model::detail) ----
            "set_detail_lines" => {
                let lines: Vec<openarch_model::detail::DetailLineEdit> = serde_json::from_value(p.get("lines").cloned().ok_or("missing lines")?).map_err(|e| format!("bad lines: {e}"))?;
                Ok(json!({ "ids": self.doc.set_detail_lines(id_of(p, "view_id")?, lines)? }))
            }
            "add_model_lines" => {
                let curves: Vec<Curve> = serde_json::from_value(p.get("curves").cloned().ok_or("missing curves")?).map_err(|e| format!("bad curves: {e}"))?;
                Ok(json!({ "ids": self.doc.add_model_lines(id_of(p, "level_id")?, curves, p["style"].as_str().unwrap_or("Thin Lines"))? }))
            }
            "add_ref_plane" => {
                let pt = |k: &str| -> Result<Point, String> { let a = p[k].as_array().ok_or(format!("missing {k}"))?; Ok(Point::new(a[0].as_f64().unwrap_or(f64::NAN), a.get(1).and_then(|v| v.as_f64()).unwrap_or(f64::NAN))) };
                Ok(json!({ "id": self.doc.add_ref_plane(pt("a")?, pt("b")?, p["name"].as_str().unwrap_or(""))? }))
            }
            "patch_ref_plane" => {
                self.doc.patch_ref_plane(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            // Work Plane > Set: { view_id } lists the choices and the current one; set_work_plane { view_id, plane }
            "work_plane" => {
                let vid = id_of(p, "view_id")?;
                Ok(json!({ "current": work_plane_json(&self.doc, vid), "choices": self.doc.work_plane_choices(vid).into_iter().map(|(w, n)| json!({ "plane": w, "name": n })).collect::<Vec<_>>() }))
            }
            "set_work_plane" => {
                let plane: openarch_model::workplane::WorkPlane = serde_json::from_value(p.get("plane").cloned().ok_or("missing plane")?).map_err(|e| format!("bad plane: {e}"))?;
                self.doc.set_work_plane(id_of(p, "view_id")?, plane)?;
                Ok(json!({}))
            }
            "set_model_lines" => {
                let lines: Vec<openarch_model::modelline::ModelLineEdit> = serde_json::from_value(p.get("lines").cloned().ok_or("missing lines")?).map_err(|e| format!("bad lines: {e}"))?;
                Ok(json!({ "ids": self.doc.set_model_lines(id_of(p, "view_id")?, lines)? }))
            }
            "patch_model_line" => {
                self.doc.patch_model_line(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            "patch_detail_line" => {
                self.doc.patch_detail_line(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            "add_detail_region" => {
                let edges: Vec<openarch_model::annotation::RegionEdge> = serde_json::from_value(p.get("edges").cloned().ok_or("missing edges")?).map_err(|e| format!("bad edges: {e}"))?;
                let t = p.get("type_id").and_then(|v| v.as_u64());
                Ok(json!({ "id": self.doc.add_detail_region(id_of(p, "view_id")?, edges, t)? }))
            }
            "set_detail_region_edges" => {
                let edges: Vec<openarch_model::annotation::RegionEdge> = serde_json::from_value(p.get("edges").cloned().ok_or("missing edges")?).map_err(|e| format!("bad edges: {e}"))?;
                self.doc.set_detail_region_edges(id_of(p, "id")?, edges)?;
                Ok(json!({}))
            }
            // a region's edges as a sketch session holds them, for Edit Boundary
            "detail_region_sketch" => {
                let id = id_of(p, "id")?;
                let Some(Element::DetailRegion(r)) = self.doc.get(id) else { return Err("not a region".into()) };
                let edges: Vec<Value> = r.loops.iter().flatten().map(|e| { let mut v = describe_curve(&e.curve); v["style"] = json!(e.subcategory); v }).collect();
                Ok(json!({ "id": id, "masking": r.masking, "region_type": r.region_type, "view_id": r.view, "edges": edges }))
            }
            "patch_detail_region" => {
                self.doc.patch_detail_region(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            "patch_filled_region_type" => {
                self.doc.patch_filled_region_type(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            "duplicate_filled_region_type" => Ok(json!({ "id": self.doc.duplicate_filled_region_type(id_of(p, "id")?, p.get("name").and_then(|v| v.as_str()).ok_or("missing name")?)? })),
            // ---- text notes ----
            "add_text_note" => {
                let t: openarch_model::detail::TextNote = serde_json::from_value(p.get("note").cloned().ok_or("missing note")?).map_err(|e| format!("bad text note: {e}"))?;
                Ok(json!({ "id": self.doc.add_text_note(t)? }))
            }
            "patch_text_note" => {
                self.doc.patch_text_note(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            "patch_text_note_type" => {
                self.doc.patch_text_note_type(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            "patch_dimension_type" => {
                self.doc.patch_dimension_type(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            "duplicate_dimension_type" => Ok(json!({ "id": self.doc.duplicate_dimension_type(id_of(p, "id")?, p.get("name").and_then(|v| v.as_str()).ok_or("missing name")?)? })),
            "duplicate_text_note_type" => Ok(json!({ "id": self.doc.duplicate_text_note_type(id_of(p, "id")?, p.get("name").and_then(|v| v.as_str()).ok_or("missing name")?)? })),
            "patch_grid_type" => {
                self.doc.patch_grid_type(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            "duplicate_grid_type" => Ok(json!({ "id": self.doc.duplicate_grid_type(id_of(p, "id")?, p.get("name").and_then(|v| v.as_str()).ok_or("missing name")?)? })),
            "describe_grid_type" => {
                let id = id_of(p, "id")?;
                Ok(props::grid_type_props(&self.doc, id, self.doc.grid_type(id).ok_or("not a grid type")?))
            }
            "set_grid_end" => {
                self.doc.set_grid_end(id_of(p, "id")?, num_of(p, "end")? as usize, point_of(p.get("point").ok_or("missing point")?)?)?;
                Ok(json!({}))
            }
            // alignment pins on the ends of grids and levels: one undo step each
            "set_level_end" => {
                let (id, end) = (id_of(p, "id")?, num_of(p, "end")? as usize);
                let to = point_of(p.get("point").ok_or("missing point")?)?;
                // a level that fits the view has no extent yet; the view's own ends give it one
                let fallback = match p.get("extent").and_then(|v| v.as_array()) {
                    Some(a) if a.len() == 2 => Some([point_of(&a[0])?, point_of(&a[1])?]),
                    _ => None,
                };
                self.doc.grouped("Move aligned ends", |d| {
                    if let (Some(ext), Some(l)) = (fallback, d.level(id)) {
                        if l.extent.is_none() {
                            d.patch_level(id, &json!({ "extent": ext }))?;
                        }
                    }
                    d.move_datum_end(id, end, to)
                })?;
                Ok(json!({}))
            }
            "lock_ends" | "unlock_ends" => {
                let end_ref = |k: &str| -> Result<openarch_model::datum::EndRef, String> {
                    let v = p.get(k).ok_or(format!("missing {k}"))?;
                    Ok(openarch_model::datum::EndRef { id: id_of(v, "id")?, end: num_of(v, "end")? as usize })
                };
                let (a, b) = (end_ref("a")?, end_ref("b")?);
                if method == "lock_ends" {
                    self.doc.lock_datum_ends(a, b)?;
                } else {
                    self.doc.unlock_datum_ends(a, b)?;
                }
                Ok(json!({}))
            }
            "grid_from_line" => Ok(json!({ "id": self.doc.grid_from_line(id_of(p, "source")?, p.get("offset").and_then(|v| v.as_f64()).unwrap_or(0.0), point_of(p.get("point").ok_or("missing point")?)?)? })),
            "patch_project_location" => {
                self.doc.patch_project_location_ui(p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            "describe_multi" => {
                let ids = ids_of(p, "ids")?;
                let mut props = props::multi_props(&self.doc, &ids)?;
                self.add_phase_properties(&ids, &mut props);
                self.add_option_properties(&ids, &mut props);
                self.add_key_properties(&ids, &mut props);
                Ok(props)
            },
            "patch_multi" => {
                // one patch to every selected element, as one undo step
                let (ids, patch) = (ids_of(p, "ids")?, p.get("patch").ok_or("missing patch")?);
                self.doc.grouped("Change properties", |d| {
                    for id in ids {
                        match d.get(id) {
                            Some(Element::Wall(_)) => d.patch_wall(id, patch)?,
                            Some(Element::FamilyInstance(_)) => d.patch_instance(id, patch)?,
                            Some(Element::Grid(_)) => d.patch_grid(id, patch)?,
                            Some(Element::Roof(_)) => d.patch_roof(id, patch)?,
                            Some(Element::Floor(_)) => d.patch_floor(id, patch)?,
                            _ => return Err("those properties cannot be changed for this kind of element".into()),
                        }
                    }
                    Ok(())
                })?;
                Ok(json!({}))
            }
            // a toposolid's or floor's shape points for the 3D view: { kind, base (absolute top they are measured from),
            // points: [[x, y, height above base]], corners: [[x, y]] (boundary corners with no point) }
            "shape_points" => {
                let id = id_of(p, "id")?;
                let (kind, base, pts, rings) = match self.doc.get(id) {
                    Some(Element::Toposolid(t)) if t.host.is_none() => ("toposolid", self.doc.toposolid_base_z(t), t.points.clone(), t.polygons(20.0)),
                    Some(Element::Floor(f)) if f.slope.is_none() => ("floor", self.doc.floor_base_z(f), f.points.clone(), f.polygons(20.0)),
                    Some(Element::Roof(r)) if !r.has_slope_edges() => ("roof", self.doc.roof_base_z(r), r.points.clone(), r.polygons(2.0)),
                    _ => return Ok(json!({ "kind": null })),
                };
                let corners: Vec<[f64; 2]> = rings.concat().into_iter().filter(|c| !pts.iter().any(|q| (q.x - c.x).hypot(q.y - c.y) <= 1.0)).map(|c| [c.x, c.y]).collect();
                Ok(json!({ "kind": kind, "base": base, "points": pts.iter().map(|q| [q.x, q.y, q.z]).collect::<Vec<_>>(), "corners": corners }))
            }
            // Select All Instances: every element of the same type as `id` (in the project; the view filters for itself)
            "same_type_ids" => {
                let t = self.doc.get(id_of(p, "id")?).and_then(|e| e.type_id()).ok_or("This element has no type to match.")?;
                let ids: Vec<Id> = self.doc.iter().filter(|(_, e)| e.type_id() == Some(t)).map(|(i, _)| i).collect();
                Ok(json!({ "ids": ids, "type_id": t }))
            }
            "set_type_multi" => {
                // give every selected wall, floor or door/window the type
                let (ids, type_id) = (ids_of(p, "ids")?, id_of(p, "type_id")?);
                self.doc.grouped("Change type", |d| {
                    for id in ids {
                        match d.get(id) {
                            Some(Element::Wall(_)) => d.set_wall_type(id, type_id)?,
                            Some(Element::Floor(_)) => d.set_floor_type(id, type_id)?,
                            Some(Element::Roof(_)) => d.set_roof_type(id, type_id)?,
                            Some(Element::FamilyInstance(_)) => d.patch_instance(id, &json!({ "type_id": type_id }))?,
                            Some(Element::Grid(_)) => d.patch_grid(id, &json!({ "grid_type": type_id }))?,
                            _ => return Err("not an element with a type".into()),
                        }
                    }
                    Ok(())
                })?;
                Ok(json!({}))
            }
            "set_floor_type" => {
                self.doc.set_floor_type(id_of(p, "id")?, id_of(p, "type_id")?)?;
                Ok(json!({}))
            }
            "describe_type" => self.describe_type(id_of(p, "id")?),
            "describe_any_type" => self.describe_any_type(id_of(p, "id")?),
            // floor shape editing: { id, points: [[x, y, height above the unmodified top]], lines?: [[i, j]] };
            // Add Point { id, point: [x, y], z }; Add Split Line { id, a, b }; Reset Shape { id }
            "set_floor_points" => {
                let pts: Vec<[f64; 3]> = serde_json::from_value(p["points"].clone()).map_err(|e| format!("bad points: {e}"))?;
                let lines: Option<Vec<[usize; 2]>> = match p.get("lines").filter(|v| !v.is_null()) { Some(v) => Some(serde_json::from_value(v.clone()).map_err(|e| format!("bad lines: {e}"))?), None => None };
                self.doc.set_floor_points(id_of(p, "id")?, pts.into_iter().map(|q| openarch_model::site::P3 { x: q[0], y: q[1], z: q[2] }).collect(), lines)?;
                Ok(json!({}))
            }
            "add_floor_point" => { self.doc.add_floor_point(id_of(p, "id")?, point_of(&p["point"])?, p["z"].as_f64().unwrap_or(0.0))?; Ok(json!({})) }
            "add_floor_split_line" => { self.doc.add_floor_split_line(id_of(p, "id")?, point_of(&p["a"])?, point_of(&p["b"])?)?; Ok(json!({})) }
            "reset_floor_shape" => { self.doc.reset_floor_shape(id_of(p, "id")?)?; Ok(json!({})) }
            // shape editing of a flat roof, as for floors (heights above the roof's base)
            "set_roof_points" => {
                let pts: Vec<[f64; 3]> = serde_json::from_value(p["points"].clone()).map_err(|e| format!("bad points: {e}"))?;
                let lines: Option<Vec<[usize; 2]>> = match p.get("lines").filter(|v| !v.is_null()) { Some(v) => Some(serde_json::from_value(v.clone()).map_err(|e| format!("bad lines: {e}"))?), None => None };
                self.doc.set_roof_points(id_of(p, "id")?, pts.into_iter().map(|q| openarch_model::site::P3 { x: q[0], y: q[1], z: q[2] }).collect(), lines)?;
                Ok(json!({}))
            }
            "add_roof_point" => { self.doc.add_roof_point(id_of(p, "id")?, point_of(&p["point"])?, p["z"].as_f64().unwrap_or(0.0))?; Ok(json!({})) }
            "add_roof_split_line" => { self.doc.add_roof_split_line(id_of(p, "id")?, point_of(&p["a"])?, point_of(&p["b"])?)?; Ok(json!({})) }
            "reset_roof_shape" => { self.doc.reset_roof_shape(id_of(p, "id")?)?; Ok(json!({})) }
            "patch_floor" => {
                self.doc.patch_floor(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            "patch_system_type" => {
                self.doc.patch_system_type(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            "duplicate_system_type" => Ok(json!({ "id": self.doc.duplicate_system_type(id_of(p, "id")?, p.get("name").and_then(|v| v.as_str()).ok_or("missing name")?)? })),
            "rename_type" => {
                self.doc.rename_type(id_of(p, "id")?, p.get("name").and_then(|v| v.as_str()).ok_or("missing name")?)?;
                Ok(json!({}))
            }
            "assembly_info" => self.assembly_info(p),
            // Type Properties edits the model as it goes so it can show what follows; Apply and OK keep
            // the edits as one undo step, Cancel drops everything since the last Apply
            "edit_begin" => Ok(json!({ "mark": self.doc.edit_mark() })),
            "edit_commit" => {
                let mark = p.get("mark").and_then(|v| v.as_u64()).ok_or("missing mark")? as usize;
                self.doc.fold_since(mark, p.get("name").and_then(|v| v.as_str()).unwrap_or("Type Properties"));
                Ok(json!({ "mark": self.doc.edit_mark() }))
            }
            "edit_cancel" => {
                let mark = p.get("mark").and_then(|v| v.as_u64()).ok_or("missing mark")? as usize;
                self.doc.roll_back_to(mark);
                Ok(json!({}))
            }
            "place_free_instance" => {
                let pt = point_of(p.get("point").ok_or("missing point")?)?;
                let rot = p.get("rotation").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let off = p.get("offset").and_then(|v| v.as_f64()).unwrap_or(0.0);
                Ok(json!({ "id": self.doc.place_free(id_of(p, "type_id")?, id_of(p, "level_id")?, pt, rot, off)? }))
            }
            "type_plan_preview" => {
                // what a type looks like in plan, in its own axes, for the placing ghost: placed once in a copy
                let tid = id_of(p, "type_id")?;
                let detail: openarch_model::view::DetailLevel = serde_json::from_value(p.get("detail").cloned().unwrap_or(json!("medium"))).unwrap_or_default();
                let mut d2 = self.doc.clone();
                // a ceiling-hosted family previews as if free standing: its plan shape is the same
                if let Some((fid, f)) = d2.family_type(tid).and_then(|t| d2.family(t.family).map(|f| (t.family, f.clone()))).filter(|(_, f)| f.host == openarch_model::family::HostKind::Ceiling) {
                    d2.transact("Preview", |tx| tx.update(fid, Element::Family(openarch_model::family::Family { host: openarch_model::family::HostKind::None, ..f })))?;
                }
                let lvl = d2.levels().first().map(|(id, _)| *id).ok_or("no level")?;
                let id = d2.place_free(tid, lvl, Point::new(0.0, 0.0), 0.0, 0.0)?;
                let sym = symbol::plan_symbol_at(&d2, id, detail, None).ok_or("nothing to draw in plan")?;
                let pt = |q: &Point| [q.x, q.y];
                Ok(json!({
                    "parts": sym.parts.iter().map(|p| json!({ "sub": p.subcategory, "rings": p.rings.iter().map(|r| r.iter().map(pt).collect::<Vec<_>>()).collect::<Vec<_>>(), "closed": p.closed, "filled": p.filled })).collect::<Vec<_>>(),
                    "footprint": sym.footprint.iter().map(pt).collect::<Vec<_>>(),
                }))
            }
            "place_instance" => {
                let flag = |k: &str| p.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
                let id = self.doc.place_on_wall_flipped(id_of(p, "type_id")?, id_of(p, "host_id")?, point_of(p.get("point").ok_or("missing point")?)?, flag("flip_hand"), flag("flip_facing"))?;
                Ok(json!({ "id": id }))
            }
            "place_in_elevation" => {
                // a door or window from a click in an elevation or section: { view_id, type_id, u, z, flip_hand? }
                let id = self.doc.place_in_elevation(id_of(p, "view_id")?, id_of(p, "type_id")?, num_of(p, "u")?, num_of(p, "z")?, p.get("flip_hand").and_then(|v| v.as_bool()).unwrap_or(false))?;
                Ok(json!({ "id": id }))
            }
            "add_catalog_type" => {
                let name = p.get("name").and_then(|v| v.as_str()).ok_or("missing name")?;
                Ok(json!({ "id": self.doc.add_catalog_type(id_of(p, "family_id")?, name)? }))
            }
            "patch_instance" => {
                refuse_global_held(&self.doc, id_of(p, "id")?, p.get("patch"))?;
                self.doc.patch_instance(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            "patch_family_type" => {
                refuse_global_held(&self.doc, id_of(p, "id")?, p.get("patch"))?;
                self.doc.patch_family_type(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            "new_family" => {
                let name = p.get("name").and_then(|v| v.as_str()).ok_or("missing name")?;
                // the Door, Window and Curtain Wall Door templates; anything else starts from Generic Model
                if let Some(t) = p.get("template").filter(|v| !v.is_null()) {
                    let t: openarch_model::famtemplate::Template = serde_json::from_value(t.clone()).map_err(|e| format!("bad template: {e}"))?;
                    return Ok(json!({ "id": self.doc.new_family_from(name, t)? }));
                }
                let category = serde_json::from_value(p.get("category").cloned().unwrap_or(json!("generic_models"))).map_err(|e| format!("bad category: {e}"))?;
                let host = serde_json::from_value(p.get("host").cloned().unwrap_or(json!("none"))).map_err(|e| format!("bad host: {e}"))?;
                Ok(json!({ "id": self.doc.new_family(name, category, host)? }))
            }
            "family_def" => {
                let id = id_of(p, "id")?;
                let f = self.doc.family(id).ok_or("no such family")?;
                let mut body = f.body.clone();
                body.fix_dim_ids();
                let types: Vec<Value> = self.doc.family_types().into_iter().filter(|(_, t)| t.family == id).map(|(tid, t)| json!({ "id": tid, "name": t.name, "values": t.values })).collect();
                Ok(json!({ "id": id, "name": f.name, "category": f.category, "category_label": f.category.label(), "host": f.host, "built_in": f.built_in, "source_path": f.source_path, "loaded_at": f.loaded_at, "params": f.params, "body": body, "settings": f.settings, "types": types,
                    "categories": openarch_model::family::FamilyCategory::all().iter().map(|c| json!({ "id": c, "label": c.label(), "discipline": c.discipline() })).collect::<Vec<_>>() }))
            }
            "set_family_def" => {
                let id = id_of(p, "id")?;
                let params = match p.get("params").filter(|v| !v.is_null()) {
                    Some(v) => Some(serde_json::from_value(v.clone()).map_err(|e| format!("bad params: {e}"))?),
                    None => None,
                };
                let body = match p.get("body").filter(|v| !v.is_null()) {
                    Some(v) => Some(serde_json::from_value(v.clone()).map_err(|e| format!("bad body: {e}"))?),
                    None => None,
                };
                let settings: Option<openarch_model::family::FamilySettings> = match p.get("settings").filter(|v| !v.is_null()) {
                    Some(v) => Some(serde_json::from_value(v.clone()).map_err(|e| format!("bad settings: {e}"))?),
                    None => None,
                };
                let renames: Vec<(String, String)> = match p.get("renames").filter(|v| !v.is_null()) {
                    Some(v) => serde_json::from_value(v.clone()).map_err(|e| format!("bad renames: {e}"))?,
                    None => vec![],
                };
                self.doc.set_family_def_full(id, params, body, settings, &renames)?;
                Ok(json!({}))
            }
            "family_rename_param" => {
                // stateless: the editor's parameters, body and type values in, the renamed ones back
                use openarch_model::famgeom::FamilyBody;
                let mut params: Vec<openarch_model::family::ParamDef> = serde_json::from_value(p.get("params").cloned().ok_or("missing params")?).map_err(|e| format!("bad params: {e}"))?;
                let mut body: FamilyBody = serde_json::from_value(p.get("body").cloned().ok_or("missing body")?).map_err(|e| format!("bad body: {e}"))?;
                let old = p.get("old").and_then(|v| v.as_str()).ok_or("missing old")?;
                let new = p.get("new").and_then(|v| v.as_str()).ok_or("missing new")?;
                openarch_model::faminst::rename_family_param(&mut params, &mut body, old, new.trim())?;
                Ok(json!({ "params": params, "body": body }))
            }
            "family_param_uses" => {
                use openarch_model::famgeom::FamilyBody;
                let params: Vec<openarch_model::family::ParamDef> = serde_json::from_value(p.get("params").cloned().ok_or("missing params")?).map_err(|e| format!("bad params: {e}"))?;
                let body: FamilyBody = serde_json::from_value(p.get("body").cloned().ok_or("missing body")?).map_err(|e| format!("bad body: {e}"))?;
                let name = p.get("name").and_then(|v| v.as_str()).ok_or("missing name")?;
                let mut uses = body.param_users(name);
                for q in params.iter().filter(|q| q.name != name) {
                    if q.formula.as_deref().map_or(false, |f| openarch_model::famgeom::expr_names(f).iter().any(|n| n == name)) {
                        uses.push(format!("the formula of '{}'", q.name));
                    }
                }
                Ok(json!({ "uses": uses }))
            }
            "family_param_values" => {
                let id = id_of(p, "id")?;
                let tid = p.get("type").and_then(|v| v.as_u64());
                let over: std::collections::BTreeMap<String, openarch_model::family::ParamValue> = match p.get("values").filter(|v| !v.is_null()) {
                    Some(v) => serde_json::from_value(v.clone()).map_err(|e| format!("bad values: {e}"))?,
                    None => Default::default(),
                };
                let mut d2 = self.doc.clone();
                let body = match p.get("body").filter(|v| !v.is_null()) {
                    Some(v) => Some(serde_json::from_value::<openarch_model::famgeom::FamilyBody>(v.clone()).map_err(|e| format!("bad body: {e}"))?),
                    None => None,
                };
                let params: Option<Vec<openarch_model::family::ParamDef>> = match p.get("params").filter(|v| !v.is_null()) {
                    Some(v) => Some(serde_json::from_value(v.clone()).map_err(|e| format!("bad params: {e}"))?),
                    None => None,
                };
                if params.is_some() || body.is_some() {
                    d2.set_family_def(id, params, body)?;
                }
                let vals = d2.family_param_values(id, tid, &over)?;
                Ok(json!({ "values": vals.into_iter().map(|(n, v)| json!({ "name": n, "value": v })).collect::<Vec<_>>() }))
            }
            "family_preview" => {
                let id = id_of(p, "id")?;
                let tid = p.get("type").and_then(|v| v.as_u64());
                let over: std::collections::BTreeMap<String, openarch_model::family::ParamValue> = match p.get("values").filter(|v| !v.is_null()) {
                    Some(v) => serde_json::from_value(v.clone()).map_err(|e| format!("bad values: {e}"))?,
                    None => Default::default(),
                };
                let body = match p.get("body").filter(|v| !v.is_null()) {
                    Some(v) => Some(serde_json::from_value::<openarch_model::famgeom::FamilyBody>(v.clone()).map_err(|e| format!("bad body: {e}"))?),
                    None => None,
                };
                let params: Option<Vec<openarch_model::family::ParamDef>> = match p.get("params").filter(|v| !v.is_null()) {
                    Some(v) => Some(serde_json::from_value(v.clone()).map_err(|e| format!("bad params: {e}"))?),
                    None => None,
                };
                // an unsaved body (and unsaved parameters) in the editor are solved as they stand
                let solved = match (body, params) {
                    (None, None) => self.doc.family_preview(id, tid, &over),
                    (body, params) => {
                        let mut d2 = self.doc.clone();
                        d2.set_family_def(id, params, body)?;
                        d2.family_preview(id, tid, &over)
                    }
                };
                Ok(family_preview_json(solved))
            }
            "family_components" => {
                // the families that can be placed inside the one being edited: the project's other
                // families, minus any that already hold this one (that would nest a family in itself)
                let id = id_of(p, "id")?;
                let me = self.doc.family(id).ok_or("no such family")?.name.clone();
                let all = self.doc.families();
                let holds = |start: &str| -> bool {
                    let mut todo = vec![start.to_string()];
                    let mut seen: Vec<String> = Vec::new();
                    while let Some(n) = todo.pop() {
                        if n == me {
                            return true;
                        }
                        if seen.contains(&n) {
                            continue;
                        }
                        if let Some((fid, _)) = all.iter().find(|(_, f)| f.name == n) {
                            todo.extend(self.doc.family_uses(*fid));
                        }
                        seen.push(n);
                    }
                    false
                };
                let mut out = Vec::new();
                for (fid, f) in &all {
                    if *fid == id || holds(&f.name) {
                        continue;
                    }
                    let mut types: Vec<String> = self.doc.family_types().into_iter().filter(|(_, t)| t.family == *fid).map(|(_, t)| t.name.clone()).collect();
                    types.sort();
                    out.push(json!({
                        "name": f.name, "category": f.category, "host": f.host, "built_in": f.built_in, "types": types,
                        "params": f.params.iter().filter(|q| !q.reporting).map(|q| json!({ "name": q.name, "kind": q.param_kind, "instance": q.instance, "group": q.group })).collect::<Vec<_>>(),
                    }));
                }
                Ok(json!({ "families": out }))
            }
            "family_edit" => {
                // edits that depend on where the planes stand: dimensions and plane moves. The body
                // and parameters come from the editor as they stand, unsaved; the new body goes back.
                use openarch_model::famgeom::{DimPatch, FamilyBody, SymView};
                let id = id_of(p, "id")?;
                let tid = p.get("type").and_then(|v| v.as_u64());
                let over: std::collections::BTreeMap<String, openarch_model::family::ParamValue> = match p.get("values").filter(|v| !v.is_null()) {
                    Some(v) => serde_json::from_value(v.clone()).map_err(|e| format!("bad values: {e}"))?,
                    None => Default::default(),
                };
                let body: FamilyBody = match p.get("body").filter(|v| !v.is_null()) {
                    Some(v) => serde_json::from_value(v.clone()).map_err(|e| format!("bad body: {e}"))?,
                    None => self.doc.family(id).ok_or("no such family")?.body.clone(),
                };
                let params: Option<Vec<openarch_model::family::ParamDef>> = match p.get("params").filter(|v| !v.is_null()) {
                    Some(v) => Some(serde_json::from_value(v.clone()).map_err(|e| format!("bad params: {e}"))?),
                    None => None,
                };
                let mut d2 = self.doc.clone();
                if params.is_some() {
                    d2.set_family_def(id, params, None)?;
                }
                let op = p.get("op").and_then(|v| v.as_str()).ok_or("missing op")?.to_string();
                let num = |k: &str| p.get(k).and_then(|v| v.as_f64()).ok_or(format!("missing {k}"));
                let mut made: Option<u32> = None;
                let mut picked: Vec<openarch_model::famedit::FamItem> = vec![];
                let view_of = |k: &str| -> Result<SymView, String> { serde_json::from_value(p.get(k).cloned().ok_or(format!("missing {k}"))?).map_err(|e| format!("bad {k}: {e}")) };
                let body = d2.family_body_edit(id, tid, &over, body, |b, env| match op.as_str() {
                    "add_dim" => {
                        let refs: Vec<u32> = serde_json::from_value(p.get("refs").cloned().ok_or("missing refs")?).map_err(|e| format!("bad refs: {e}"))?;
                        let view: Option<SymView> = match p.get("view").filter(|v| !v.is_null()) {
                            Some(v) => Some(serde_json::from_value(v.clone()).map_err(|e| format!("bad view: {e}"))?),
                            None => None,
                        };
                        let id = b.add_dim(&refs, view, env)?;
                        if let (Some(at), Some(d)) = (p.get("at").and_then(|v| v.as_f64()), b.dims.iter_mut().find(|d| d.id == id)) {
                            d.at = Some(at);
                        }
                        made = Some(id);
                        Ok(())
                    }
                    "patch_dim" => {
                        let patch: DimPatch = serde_json::from_value(p.get("patch").cloned().ok_or("missing patch")?).map_err(|e| format!("bad patch: {e}"))?;
                        b.patch_dim(num("dim")? as u32, &patch, env)
                    }
                    "remove_dim" => b.remove_dim(num("dim")? as u32, env),
                    // `move` is the plane the person has selected: it is the one that moves when it can
                    "dim_value" => b.set_dim_value_moving(num("dim")? as u32, p.get("seg").and_then(|v| v.as_u64()).unwrap_or(0) as usize, num("value")?, p.get("move").and_then(|v| v.as_u64()).map(|v| v as u32), env),
                    "move_plane" => b.move_plane(num("plane")? as u32, num("to")?, env),
                    "remove_plane" => b.remove_plane(num("plane")? as u32),
                    // the Modify tools: Move, Copy, Rotate and Mirror of the picked items, in the view's coordinates
                    "transform" => {
                        let items: Vec<openarch_model::famedit::FamItem> = serde_json::from_value(p.get("items").cloned().ok_or("missing items")?).map_err(|e| format!("bad items: {e}"))?;
                        let x: openarch_model::famedit::FamXform = serde_json::from_value(p.get("xf").cloned().ok_or("missing xf")?).map_err(|e| format!("bad xf: {e}"))?;
                        picked = b.transform_items(&items, view_of("view")?, x, p.get("copy").and_then(|v| v.as_bool()).unwrap_or(false), env)?;
                        Ok(())
                    }
                    "offset" => {
                        let item: openarch_model::famedit::FamItem = serde_json::from_value(p.get("item").cloned().ok_or("missing item")?).map_err(|e| format!("bad item: {e}"))?;
                        let toward: [f64; 2] = serde_json::from_value(p.get("toward").cloned().ok_or("missing toward")?).map_err(|e| format!("bad toward: {e}"))?;
                        picked = vec![b.offset_item(item, view_of("view")?, num("dist")?, toward, p.get("copy").and_then(|v| v.as_bool()).unwrap_or(false), env)?];
                        Ok(())
                    }
                    other => Err(format!("unknown family edit '{other}'")),
                })?;
                Ok(json!({ "body": body, "dim": made, "items": picked }))
            }
            "export_family" => {
                let f = self.doc.export_family(id_of(p, "id")?)?;
                Ok(serde_json::to_value(f).map_err(|e| e.to_string())?)
            }
            "duplicate_family" => {
                let name = p.get("name").and_then(|v| v.as_str()).ok_or("missing name")?.to_string();
                Ok(json!({ "id": self.doc.duplicate_family(id_of(p, "id")?, &name)? }))
            }
            "import_family" => {
                let f = serde_json::from_value(p.get("file").cloned().ok_or("missing file")?).map_err(|e| format!("not a family file: {e}"))?;
                Ok(json!({ "id": self.doc.import_family(f)? }))
            }
            // ---- family files (.oaf): the file and the project copy are separate; nothing stays linked ----
            "shared_params" => {
                // one call for every operation on a shared parameter file: it is read, changed and written back each time
                use openarch_model::sharedparams::{decode, SharedParamFile};
                let mut path = PathBuf::from(p.get("path").and_then(|v| v.as_str()).ok_or("missing path")?);
                let op = p.get("op").and_then(|v| v.as_str()).unwrap_or("read");
                let text = |k: &str| p.get(k).and_then(|v| v.as_str());
                let mut file = if op == "create" {
                    if path.extension().is_none() {
                        path.set_extension("txt");
                    }
                    if path.exists() {
                        return Err(format!("{} already exists", path.display()));
                    }
                    SharedParamFile::default()
                } else {
                    let bytes = std::fs::read(&path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
                    SharedParamFile::parse(&decode(&bytes)?)?
                };
                let gid = || p.get("group").and_then(|v| v.as_u64()).map(|g| g as u32).ok_or("missing group");
                let mut made: Option<Value> = None;
                match op {
                    "read" | "create" => {}
                    "add_group" => made = Some(json!(file.add_group(text("name").ok_or("missing name")?)?)),
                    "rename_group" => file.rename_group(gid()?, text("name").ok_or("missing name")?)?,
                    "remove_group" => file.remove_group(gid()?)?,
                    "add_param" => {
                        let datatype = match (text("datatype"), p.get("kind")) {
                            (Some(d), _) => d.to_string(),
                            (None, Some(k)) => openarch_model::sharedparams::datatype_of(serde_json::from_value(k.clone()).map_err(|_| "unknown kind")?).to_string(),
                            _ => return Err("missing type".into()),
                        };
                        made = Some(json!(file.add_param(gid()?, text("name").ok_or("missing name")?, &datatype, text("description").unwrap_or(""))?));
                    }
                    "edit_param" => file.edit_param(text("guid").ok_or("missing guid")?, text("name"), p.get("group").and_then(|v| v.as_u64()).map(|g| g as u32), text("description"))?,
                    "remove_param" => file.remove_param(text("guid").ok_or("missing guid")?)?,
                    other => return Err(format!("unknown shared parameter operation '{other}'")),
                }
                if op != "read" {
                    std::fs::write(&path, file.to_text()).map_err(|e| format!("could not write {}: {e}", path.display()))?;
                }
                Ok(json!({
                    "path": path.to_string_lossy(),
                    "made": made,
                    "groups": file.groups,
                    "params": file.params.iter().map(|q| json!({ "guid": q.guid, "name": q.name, "datatype": q.datatype, "kind": q.kind(), "group": q.group, "description": q.description, "visible": q.visible, "user_modifiable": q.user_modifiable })).collect::<Vec<_>>(),
                }))
            }
            "read_lookup_csv" => {
                // a lookup table from a CSV file; the editor adds it to the family's body
                let path = PathBuf::from(p.get("path").and_then(|v| v.as_str()).ok_or("missing path")?);
                let text = std::fs::read_to_string(&path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
                let name = match p.get("name").and_then(|v| v.as_str()).filter(|n| !n.trim().is_empty()) {
                    Some(n) => n.to_string(),
                    None => path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
                };
                let table = openarch_params::lookup::LookupTable::from_csv(&name, &text)?;
                Ok(json!({ "table": table }))
            }
            "write_lookup_csv" => {
                let mut path = PathBuf::from(p.get("path").and_then(|v| v.as_str()).ok_or("missing path")?);
                if path.extension().is_none() {
                    path.set_extension("csv");
                }
                let table: openarch_params::lookup::LookupTable = serde_json::from_value(p.get("table").cloned().ok_or("missing table")?).map_err(|e| format!("bad table: {e}"))?;
                std::fs::write(&path, table.to_csv()).map_err(|e| format!("could not write {}: {e}", path.display()))?;
                Ok(json!({ "path": path.to_string_lossy() }))
            }
            "save_family_file" => {
                let id = id_of(p, "id")?;
                let mut path = PathBuf::from(p.get("path").and_then(|v| v.as_str()).ok_or("missing path")?);
                if path.extension().is_none() {
                    path.set_extension("oaf");
                }
                let params = match p.get("params").filter(|v| !v.is_null()) {
                    Some(v) => Some(serde_json::from_value(v.clone()).map_err(|e| format!("bad params: {e}"))?),
                    None => None,
                };
                let body = match p.get("body").filter(|v| !v.is_null()) {
                    Some(v) => Some(serde_json::from_value(v.clone()).map_err(|e| format!("bad body: {e}"))?),
                    None => None,
                };
                let settings = match p.get("settings").filter(|v| !v.is_null()) {
                    Some(v) => Some(serde_json::from_value(v.clone()).map_err(|e| format!("bad settings: {e}"))?),
                    None => None,
                };
                let values: std::collections::BTreeMap<Id, std::collections::BTreeMap<String, openarch_model::ParamValue>> = match p.get("values").filter(|v| !v.is_null()) {
                    Some(v) => {
                        let m: std::collections::BTreeMap<String, std::collections::BTreeMap<String, openarch_model::ParamValue>> = serde_json::from_value(v.clone()).map_err(|e| format!("bad values: {e}"))?;
                        m.into_iter().map(|(k, v)| k.parse::<Id>().map(|k| (k, v)).map_err(|_| format!("bad type id '{k}'"))).collect::<Result<_, _>>()?
                    }
                    None => Default::default(),
                };
                let file = self.doc.export_family_with(id, params, body, settings, &values)?;
                let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
                // write beside the target first so a failed write never leaves half a family file
                let tmp = path.with_extension("oaf.tmp");
                std::fs::write(&tmp, text).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
                std::fs::rename(&tmp, &path).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
                let at = p.get("loaded_at").and_then(|v| v.as_str()).map(String::from);
                self.doc.set_family_source(id, Some(path.to_string_lossy().into_owned()), at)?;
                Ok(json!({ "path": path.to_string_lossy() }))
            }
            "save_annotation_family_file" => {
                let id = id_of(p, "id")?;
                let family: openarch_model::annotation::AnnotationFamily = match p.get("family") {
                    Some(f) => serde_json::from_value(f.clone()).map_err(|e| format!("bad annotation family: {e}"))?,
                    None => self.doc.annotation_family(id).ok_or("not an annotation family")?.clone(),
                };
                let mut check = self.doc.clone();
                check.set_annotation_family(id, family.clone())?;
                let mut path = PathBuf::from(p.get("path").and_then(|v| v.as_str()).ok_or("missing path")?);
                if path.extension().is_none() { path.set_extension("oaf"); }
                let subcategories = self.doc.object_styles().and_then(|(_, o)| o.annotation.get(family.kind.category())).map(|s| s.subcategories.clone()).unwrap_or_default();
                let line_patterns: Vec<_> = self.doc.line_patterns().into_iter().filter(|(_, p)| subcategories.values().any(|s| s.pattern == p.name)).map(|(_, p)| p.clone()).collect();
                let fill_patterns: Vec<_> = self.doc.fill_patterns().into_iter().filter(|(_, p)| family.region_types.iter().any(|r| r.foreground.as_ref() == Some(&p.name) || r.background.as_ref() == Some(&p.name))).map(|(_, p)| p.clone()).collect();
                let file = json!({ "format": "openarch-annotation", "version": 1, "family": family, "subcategories": subcategories, "line_patterns": line_patterns, "fill_patterns": fill_patterns });
                let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
                let tmp = path.with_extension("oaf.tmp");
                std::fs::write(&tmp, text).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
                std::fs::rename(&tmp, &path).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
                Ok(json!({ "path": path.to_string_lossy() }))
            }
            "family_file_info" => {
                let path = PathBuf::from(p.get("path").and_then(|v| v.as_str()).ok_or("missing path")?);
                if let Some((family, _)) = read_annotation_file(&path)? {
                    let exists = self.doc.annotation_families().into_iter().find(|(_, f)| f.name == family.name).map(|(id, _)| id);
                    return Ok(json!({ "name": family.name, "annotation": true, "category_label": family.kind.category(), "types": [], "exists": exists }));
                }
                let revit = read_revit_family(&path, None)?;
                let file = match &revit {
                    Some(r) => r.file.clone(),
                    None => read_family_file(&path)?,
                };
                let exists = self.doc.families().into_iter().find(|(_, f)| f.name == file.family.name).map(|(id, _)| id);
                Ok(json!({
                    "name": file.family.name, "category": file.family.category, "category_label": file.family.category.label(),
                    "types": file.types.iter().map(|t| t.name.clone()).collect::<Vec<_>>(), "exists": exists,
                    // a Revit family: what Revit called its category and host, its version and what will be left out
                    "revit": revit.map(|r| json!({ "category": r.info.category, "host": r.info.host, "version": r.info.revit_version, "notes": r.notes })),
                }))
            }
            "import_family_file" => {
                let path = PathBuf::from(p.get("path").and_then(|v| v.as_str()).ok_or("missing path")?);
                let mode = match p.get("mode").filter(|v| !v.is_null()) {
                    Some(v) => serde_json::from_value(v.clone()).map_err(|e| format!("bad mode: {e}"))?,
                    None => openarch_model::faminst::ImportMode::Refuse,
                };
                if let Some((family, file)) = read_annotation_file(&path)? {
                    let replace = p.get("mode").and_then(|v| v.as_str()).is_some_and(|m| m != "refuse");
                    let (id, replaced) = self.doc.grouped("Load annotation family", |d| {
                        for (field, kind) in [("line_patterns", "line_pattern"), ("fill_patterns", "fill_pattern")] {
                            for pattern in file.get(field).and_then(|v| v.as_array()).into_iter().flatten() {
                                let name = pattern.get("name").and_then(|v| v.as_str()).ok_or("a pattern needs a name")?;
                                let exists = if kind == "line_pattern" { d.line_pattern(name).is_some() } else { d.fill_pattern(name).is_some() };
                                if !exists {
                                    let mut item = pattern.clone(); item["kind"] = json!(kind);
                                    graphics::add_style_item(d, &json!({ "item": item }))?;
                                }
                            }
                        }
                        if let Some(subs) = file.get("subcategories").and_then(|v| v.as_object()) {
                            let have = d.symbol_subcategories(family.kind);
                            let missing: serde_json::Map<String, Value> = subs.iter().filter(|(name, _)| !have.contains(name)).map(|(n, v)| (n.clone(), v.clone())).collect();
                            if !missing.is_empty() {
                                let mut patch = json!({ "annotation": {} });
                                patch["annotation"][family.kind.category()] = json!({ "subcategories": missing });
                                d.patch_object_styles(&patch)?;
                            }
                        }
                        d.import_annotation_family(family, replace)
                    })?;
                    return Ok(json!({ "id": id, "replaced": replaced, "annotation": true }));
                }
                let revit = read_revit_family(&path, p.get("face").and_then(|v| v.as_str()))?;
                let notes = revit.as_ref().map(|r| r.notes.clone()).unwrap_or_default();
                let file = match revit {
                    Some(r) => r.file,
                    None => read_family_file(&path)?,
                };
                let at = p.get("loaded_at").and_then(|v| v.as_str()).map(String::from);
                let (id, replaced) = self.doc.import_family_with(file, mode, Some((path.to_string_lossy().into_owned(), at)))?;
                Ok(json!({ "id": id, "replaced": replaced, "notes": notes }))
            }
            "family_file_status" => {
                let f = self.doc.family(id_of(p, "id")?).ok_or("no such family")?;
                let found = f.source_path.as_ref().map_or(false, |s| std::path::Path::new(s).is_file());
                Ok(json!({ "source_path": f.source_path, "found": found, "loaded_at": f.loaded_at }))
            }
            "delete_family_type" => {
                self.doc.delete_family_type(id_of(p, "id")?)?;
                Ok(json!({}))
            }
            "set_family_meta" => {
                let category = match p.get("category").filter(|v| !v.is_null()) {
                    Some(v) => Some(serde_json::from_value(v.clone()).map_err(|e| format!("bad category: {e}"))?),
                    None => None,
                };
                let host = match p.get("host").filter(|v| !v.is_null()) {
                    Some(v) => Some(serde_json::from_value(v.clone()).map_err(|e| format!("bad host: {e}"))?),
                    None => None,
                };
                self.doc.set_family_meta(id_of(p, "id")?, category, host)?;
                Ok(json!({}))
            }
            "duplicate_family_type" => {
                let name = p.get("name").and_then(|v| v.as_str()).ok_or("missing name")?;
                Ok(json!({ "id": self.doc.duplicate_family_type(id_of(p, "id")?, name)? }))
            }
            "add_wall" => {
                // a curved wall gives its curve; the ends are the curve's ends
                let curve: Option<Curve> = match p.get("curve").filter(|c| !c.is_null()) {
                    Some(c) => Some(serde_json::from_value(c.clone()).map_err(|e| format!("bad curve: {e}"))?),
                    None => None,
                };
                let (start, end) = match &curve {
                    Some(c) => (c.start(), c.end()),
                    None => (point_of(p.get("start").ok_or("missing start")?)?, point_of(p.get("end").ok_or("missing end")?)?),
                };
                let mut w = Wall::new(id_of(p, "type_id")?, id_of(p, "level_id")?, start, end, p.get("height_mm").and_then(|v| v.as_f64()).unwrap_or(2700.0));
                w.curve = curve;
                set_top(&mut w, p)?;
                w.flipped = p.get("flipped").and_then(|v| v.as_bool()).unwrap_or(false);
                if let Some(ll) = p.get("location_line") {
                    w.location_line = serde_json::from_value(ll.clone()).map_err(|_| "unknown location line".to_string())?;
                }
                // an end that stops close to another wall joins it, unless the caller says otherwise
                let (w, moves) = if p.get("join").and_then(|v| v.as_bool()).unwrap_or(true) { self.doc.wall_with_joined_ends(w, &[]) } else { (w, vec![]) };
                let id = if moves.is_empty() { self.doc.add_wall_with(w)? } else {
                    self.doc.grouped("Wall", |d| { let id = d.add_wall_with(w)?; for (o, k, x) in moves { d.move_wall_end(o, k, x)?; } Ok(id) })?
                };
                Ok(json!({ "id": id, "warning": self.doc.walls_overlap_warning(&[id]) }))
            }
            "move_wall_end" => {
                let end = p.get("end").and_then(|v| v.as_u64()).ok_or("missing end")?;
                if end > 1 {
                    return Err("end is 0 (start) or 1 (end)".into());
                }
                let (id, to) = (id_of(p, "id")?, point_of(p.get("point").ok_or("missing point")?)?);
                // dropped close to another wall, the end joins it
                let joined = match self.doc.get(id) {
                    Some(Element::Wall(w)) if w.curve.is_none() && p.get("join").and_then(|v| v.as_bool()).unwrap_or(true) && (if end == 0 { w.start_join.allowed } else { w.end_join.allowed }) => {
                        let (l, r) = self.doc.wall_extents(w);
                        self.doc.wall_end_join(w.base_level, to, if end == 0 { w.end } else { w.start }, l.max(r), &[id])
                    }
                    _ => None,
                };
                match joined {
                    Some((x, other)) => self.doc.grouped("Move wall end", |d| { d.move_wall_end(id, end as u8, x)?; if let Some((o, k)) = other { d.move_wall_end(o, k, x)?; } Ok(()) })?,
                    None => self.doc.move_wall_end(id, end as u8, to)?,
                }
                Ok(json!({ "warning": self.doc.walls_overlap_warning(&[id]) }))
            }
            "move_wall_ends" => {
                let ends: Vec<(Id, u8)> = p.get("ends").and_then(|v| v.as_array()).ok_or("missing ends")?.iter().map(|e| Ok((id_of(e, "id")?, e.get("end").and_then(|v| v.as_u64()).ok_or("missing end")? as u8))).collect::<Result<_, String>>()?;
                self.doc.move_wall_ends(&ends, point_of(p.get("point").ok_or("missing point")?)?)?;
                let ids: Vec<Id> = ends.iter().map(|e| e.0).collect();
                Ok(json!({ "warning": self.doc.walls_overlap_warning(&ids) }))
            }
            "reshape_wall" => {
                // drag point `k` of a curved wall (see `Document::wall_grips`); with `preview` only the new location line comes back
                let (id, k) = (id_of(p, "id")?, p.get("k").and_then(|v| v.as_u64()).ok_or("missing k")? as usize);
                let to = point_of(p.get("point").ok_or("missing point")?)?;
                if p.get("preview").and_then(|v| v.as_bool()).unwrap_or(false) {
                    let nw = self.doc.reshaped_wall(id, k, to)?;
                    let line: Vec<[f64; 2]> = nw.path().pts.iter().map(|q| [q.x, q.y]).collect();
                    return Ok(json!({ "poly": line }));
                }
                self.doc.reshape_wall(id, k, to)?;
                Ok(json!({}))
            }
            "add_walls" => {
                // a run of walls drawn as one shape (rectangle, polygon): one undo step
                let (type_id, level) = (id_of(p, "type_id")?, id_of(p, "level_id")?);
                let height = p.get("height_mm").and_then(|v| v.as_f64()).unwrap_or(2700.0);
                let flipped = p.get("flipped").and_then(|v| v.as_bool()).unwrap_or(false);
                let line = match p.get("location_line") {
                    Some(ll) => Some(serde_json::from_value(ll.clone()).map_err(|_| "unknown location line".to_string())?),
                    None => None,
                };
                let mut walls = vec![];
                for s in p.get("segments").and_then(|v| v.as_array()).ok_or("missing segments")? {
                    // a segment is two points (a straight wall) or { "curve": ... } (an arc, ellipse or spline)
                    let mut ws: Vec<Wall> = vec![];
                    if let Some(a) = s.as_array() {
                        if a.len() != 2 {
                            return Err("a segment is two points".into());
                        }
                        ws.push(Wall::new(type_id, level, point_of(&a[0])?, point_of(&a[1])?, height));
                    } else {
                        let c: Curve = serde_json::from_value(s.get("curve").ok_or("a segment is two points or a curve")?.clone()).map_err(|e| format!("bad curve: {e}"))?;
                        // a closed shape goes round in two walls
                        let parts: Vec<Curve> = if c.is_closed() { c.halves().ok_or("that closed curve cannot be a wall: draw it open")?.to_vec() } else { vec![c] };
                        for c in parts {
                            let mut w = Wall::new(type_id, level, c.start(), c.end(), height);
                            w.curve = Some(c);
                            ws.push(w);
                        }
                    }
                    for mut w in ws {
                        set_top(&mut w, p)?;
                        w.flipped = flipped;
                        if let Some(l) = line {
                            w.location_line = l;
                        }
                        walls.push(w);
                    }
                }
                let ids = self.doc.add_walls_with(walls)?;
                Ok(json!({ "ids": ids, "warning": self.doc.walls_overlap_warning(&ids) }))
            }
            "add_floor" => {
                let pts = p
                    .get("points")
                    .and_then(|v| v.as_array())
                    .ok_or("missing points")?
                    .iter()
                    .map(point_of)
                    .collect::<Result<Vec<_>, _>>()?;
                let id = self.doc.add_floor(id_of(p, "type_id")?, id_of(p, "level_id")?, pts)?;
                Ok(json!({ "id": id }))
            }
            // Purge Unused: what nothing uses -> { items: [{ id, group, name, family }] }; purge { ids } -> { count }
            "purgeable" => Ok(json!({ "items": self.doc.purgeable() })),
            "purge" => {
                let ids: Vec<Id> = p.get("ids").and_then(|v| v.as_array()).ok_or("missing ids")?.iter().filter_map(|v| v.as_u64()).collect();
                Ok(json!({ "count": self.doc.purge(&ids)? }))
            }
            "delete" => {
                let ids: Vec<Id> = p
                    .get("ids")
                    .and_then(|v| v.as_array())
                    .ok_or("missing ids")?
                    .iter()
                    .filter_map(|v| v.as_u64())
                    .collect();
                if ids.iter().any(|i| *i == SITE_BASE_ID || *i == SITE_SURVEY_ID) {
                    return Err("the project base point and survey point cannot be deleted".into());
                }
                // Delete in a model view removes a room from the model only: it stays in the project, unplaced, with
                // its data (a room schedule's Delete Row removes it for good)
                // areas too: Delete in an area plan unplaces them
                let spatial = |d: &openarch_model::Document, i: Id| d.room(i).is_some() || d.area(i).is_some();
                if p["unplace_rooms"].as_bool().unwrap_or(false) && ids.iter().any(|i| spatial(&self.doc, *i)) {
                    let (rooms, rest): (Vec<Id>, Vec<Id>) = ids.into_iter().partition(|i| spatial(&self.doc, *i));
                    self.doc.grouped("Delete", |d| {
                        for id in &rooms {
                            if d.room(*id).is_some_and(|r| r.at.is_some()) { d.unplace_room(*id)?; }
                            if d.area(*id).is_some_and(|a| a.at.is_some()) { d.unplace_area(*id)?; }
                        }
                        if rest.is_empty() { Ok(()) } else { d.delete_items(&rest) }
                    })?;
                    return Ok(json!({ "unplaced": rooms.len() }));
                }
                // grid lines and mullions of curtain walls go one by one, highest first so the rest keep their places
                let (mut parts, rest): (Vec<Id>, Vec<Id>) = ids.into_iter().partition(|i| openarch_model::curtain::part_of(*i).is_some());
                if parts.is_empty() {
                    self.doc.delete_items(&rest)?;
                    return Ok(json!({}));
                }
                parts.sort_unstable_by(|a, b| b.cmp(a));
                self.doc.grouped("Delete", |d| {
                    use openarch_model::curtain::{part_of, CurtainRef};
                    for id in parts {
                        let Some((wall, r)) = part_of(id) else { continue };
                        match r {
                            CurtainRef::Line { vertical, k } => d.remove_curtain_line(wall, vertical, k)?,
                            CurtainRef::Mullion { vertical, k, s } => d.delete_curtain_mullion(wall, vertical, k, s)?,
                            CurtainRef::Panel { .. } => return Err("A curtain panel cannot be deleted: unpin it and change it to an Empty panel instead.".into()),
                        }
                    }
                    if !rest.is_empty() {
                        d.delete_items(&rest)?;
                    }
                    Ok(())
                })?;
                Ok(json!({}))
            }
            // ---- curtain walls: their own grid lines, segments, panels and mullions (openarch_model::curtain) ----
            "add_curtain_line" => {
                let vertical = p.get("vertical").and_then(|v| v.as_bool()).ok_or("missing vertical")?;
                let only = p.get("only").and_then(|v| v.as_f64());
                self.doc.add_curtain_line(id_of(p, "wall")?, vertical, num_of(p, "at")?, only)?;
                Ok(json!({}))
            }
            "toggle_curtain_segment" => {
                use openarch_model::curtain::{part_of, CurtainRef};
                let Some((wall, CurtainRef::Line { vertical, k })) = part_of(id_of(p, "id")?) else { return Err("not a curtain grid line".into()) };
                let s = p.get("s").and_then(|v| v.as_u64()).ok_or("missing s")? as usize;
                Ok(json!({ "on": self.doc.toggle_curtain_segment(wall, vertical, k, s)? }))
            }
            "set_curtain_panel" => {
                use openarch_model::curtain::{part_of, CurtainRef, PanelChoice, PanelKind};
                let Some((wall, CurtainRef::Panel { i, j })) = part_of(id_of(p, "id")?) else { return Err("not a curtain panel".into()) };
                // the system panels by number, or a basic wall type or a door type
                let choice = match p.get("type_id").or_else(|| p.get("kind")).and_then(|v| v.as_u64()) {
                    Some(0) => PanelChoice::System(PanelKind::Glazed),
                    Some(1) => PanelChoice::System(PanelKind::Solid),
                    Some(2) => PanelChoice::System(PanelKind::Empty),
                    Some(t) if matches!(self.doc.get(t), Some(Element::WallType(_))) => PanelChoice::Wall(t),
                    Some(t) if matches!(self.doc.get(t), Some(Element::FamilyType(_))) => PanelChoice::Door(t),
                    _ => return Err("type_id is 0 (glazed), 1 (solid), 2 (empty), a basic wall type or a door type".into()),
                };
                self.doc.set_curtain_panel(wall, i, j, choice)?;
                Ok(json!({}))
            }
            "toggle_curtain_join" => {
                let k = p.get("k").and_then(|v| v.as_u64()).ok_or("missing k")? as usize;
                let j = p.get("j").and_then(|v| v.as_u64()).ok_or("missing j")? as usize;
                Ok(json!({ "vertical": self.doc.toggle_curtain_join(id_of(p, "wall")?, k, j)? }))
            }
            "set_mullion_continuous" => {
                use openarch_model::curtain::{part_of, CurtainRef};
                let Some((wall, CurtainRef::Mullion { vertical, k, s })) = part_of(id_of(p, "id")?) else { return Err("not a mullion".into()) };
                let continuous = p.get("continuous").and_then(|v| v.as_bool()).ok_or("missing continuous")?;
                self.doc.set_curtain_mullion_continuous(wall, vertical, k, s, continuous)?;
                Ok(json!({}))
            }
            "patch_curtain_part" => {
                use openarch_model::curtain::{part_of, CurtainRef};
                let id = id_of(p, "id")?;
                let patch = p.get("patch").ok_or("missing patch")?;
                if let Some(pinned) = patch.get("pinned").and_then(|v| v.as_bool()) {
                    pin_curtain_part(&mut self.doc, id, pinned)?;
                }
                if let Some(at) = patch.get("at").and_then(|v| v.as_f64()) {
                    let Some((wall, CurtainRef::Line { vertical, k })) = part_of(id) else { return Err("only a grid line has a position".into()) };
                    self.doc.move_curtain_line(wall, vertical, k, at)?;
                }
                Ok(json!({}))
            }
            "set_wall_type" => {
                self.doc.set_wall_type(id_of(p, "id")?, id_of(p, "type_id")?)?;
                Ok(json!({}))
            }
            // ---- model groups (openarch_model::group) ----
            "create_group" => {
                let level = p.get("level_id").and_then(|v| v.as_u64());
                let (id, notes) = self.doc.create_group(&ids_of(p, "ids")?, p.get("name").and_then(|v| v.as_str()), level)?;
                Ok(json!({ "id": id, "notes": notes }))
            }
            "place_group" => {
                // a model group goes on a level, a detail group in a view
                let target = id_of(p, "view_id").or_else(|_| id_of(p, "level_id"))?;
                let (id, notes) = self.doc.place_group(id_of(p, "type_id")?, point_of(p.get("at").ok_or("missing at")?)?, target, num_of(p, "angle_deg").unwrap_or(0.0))?;
                Ok(json!({ "id": id, "notes": notes }))
            }
            "ungroup" => Ok(json!({ "ids": self.doc.ungroup(&ids_of(p, "ids")?)? })),
            "exclude_members" => {
                self.doc.exclude_members(&ids_of(p, "ids")?)?;
                Ok(json!({}))
            }
            "restore_excluded" => Ok(json!({ "ids": self.doc.restore_excluded(&ids_of(p, "ids")?)? })),
            // Edit Group runs between edit_begin and edit_commit (Finish) or edit_cancel (Cancel)
            "add_to_group" => {
                self.doc.add_to_group(id_of(p, "id")?, &ids_of(p, "ids")?)?;
                Ok(json!({}))
            }
            "remove_from_group" => {
                self.doc.remove_from_group(id_of(p, "id")?, &ids_of(p, "ids")?)?;
                Ok(json!({}))
            }
            // Finish Group: { id, resolve?: "fix" | "ungroup" }. Without resolve, instances that cannot take the
            // change are listed and nothing is applied (applied: false)
            "finish_group" => {
                let resolve = match p.get("resolve").and_then(|v| v.as_str()) {
                    Some("fix") => Some(openarch_model::group::Resolve::Fix),
                    Some("ungroup") => Some(openarch_model::group::Resolve::Ungroup),
                    Some(other) => return Err(format!("resolve must be fix or ungroup, not {other}")),
                    None => None,
                };
                let f = self.doc.finish_group_edit(id_of(p, "id")?, resolve)?;
                Ok(json!({ "notes": f.notes, "applied": f.applied, "conflicts": f.conflicts.iter().map(|(id, why)| json!({ "id": id, "reason": why })).collect::<Vec<_>>() }))
            }
            // the group open in Edit Group (or null): outside it, a member's properties are locked but for Comments and Mark
            "group_edit_state" => {
                self.group_editing = p.get("id").and_then(|v| v.as_u64());
                Ok(json!({}))
            }
            // Attached Detail Groups: which attached detail groups a model group instance shows in a plan view
            "attached_choices" => {
                let c = self.doc.attached_choices(id_of(p, "id")?, id_of(p, "view_id")?)?;
                Ok(json!(c.into_iter().map(|(id, name, shown)| json!({ "type_id": id, "name": name, "shown": shown })).collect::<Vec<_>>()))
            }
            "show_attached" => {
                let show = p.get("show").and_then(|v| v.as_bool()).unwrap_or(true);
                Ok(json!({ "id": self.doc.show_attached(id_of(p, "id")?, id_of(p, "view_id")?, id_of(p, "type_id")?, show)? }))
            }
            "rename_group_type" => {
                self.doc.rename_group_type(id_of(p, "id")?, p.get("name").and_then(|v| v.as_str()).ok_or("missing name")?)?;
                Ok(json!({}))
            }
            "patch_group" => {
                let id = id_of(p, "id")?;
                let patch = p.get("patch").ok_or("missing patch")?;
                if let Some(b) = patch.get("pinned").and_then(|v| v.as_bool()) {
                    self.doc.set_pinned(&[id], b)?;
                }
                Ok(json!({}))
            }
            "array" => {
                // { ids, kind: linear (dx, dy, dz?) | radial (cx, cy, angle_deg), count, move_to: second | last }
                let ids = ids_of(p, "ids")?;
                let kind = match p.get("kind").and_then(|v| v.as_str()) {
                    Some("linear") => openarch_model::array::ArrayKind::Linear { dx: num_of(p, "dx")?, dy: num_of(p, "dy")?, dz: num_of(p, "dz").unwrap_or(0.0) },
                    Some("radial") => openarch_model::array::ArrayKind::Radial { cx: num_of(p, "cx")?, cy: num_of(p, "cy")?, angle_deg: num_of(p, "angle_deg")? },
                    _ => return Err("kind must be linear or radial".into()),
                };
                let count = p.get("count").and_then(|v| v.as_u64()).ok_or("missing count")? as usize;
                let to_last = p.get("move_to").and_then(|v| v.as_str()) == Some("last");
                // Group and Associate: the members are instances of one group, kept as an array
                let associate = p.get("associate").and_then(|v| v.as_bool()).unwrap_or(false);
                let (ids, array) = self.doc.array_with(&ids, kind, count, to_last, associate)?;
                Ok(json!({ "ids": ids, "array": array }))
            }
            "set_array_count" => {
                let n = p.get("count").and_then(|v| v.as_u64()).ok_or("missing count")? as usize;
                self.doc.set_array_count(id_of(p, "id")?, n)?;
                Ok(json!({}))
            }
            "remove_array" => {
                self.doc.remove_array(id_of(p, "id")?)?;
                Ok(json!({}))
            }
            "transform" => {
                // Move, Copy, Rotate and Mirror: { ids, kind, copy, disjoin, dx, dy | cx, cy, angle_deg | a, b }
                let ids: Vec<Id> = p.get("ids").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_u64()).collect()).unwrap_or_default();
                let x = match p.get("kind").and_then(|v| v.as_str()) {
                    Some("move") => Xform::Move { dx: num_of(p, "dx")?, dy: num_of(p, "dy")? },
                    Some("rotate") => Xform::Rotate { cx: num_of(p, "cx")?, cy: num_of(p, "cy")?, angle_deg: num_of(p, "angle_deg")? },
                    Some("mirror") => {
                        let (a, b) = (point_of(p.get("a").ok_or("missing a")?)?, point_of(p.get("b").ok_or("missing b")?)?);
                        Xform::Mirror { ax: a.x, ay: a.y, bx: b.x, by: b.y }
                    }
                    _ => return Err("kind must be move, rotate or mirror".into()),
                };
                let flag = |k: &str| p.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
                // elevation markers and the base and survey points move and turn with the rest
                let is_site = |i: &Id| *i == SITE_BASE_ID || *i == SITE_SURVEY_ID;
                let is_section = |i: &Id| self.doc.section(*i).is_some();
                let (marks, rest): (Vec<Id>, Vec<Id>) = ids.iter().copied().partition(|i| is_site(i) || is_section(i) || self.doc.elevation_marker(*i).is_some());
                if marks.is_empty() {
                    let out = self.doc.transform_elements(&ids, x, EditOptions { copy: flag("copy"), disjoin: flag("disjoin") })?;
                    return Ok(json!({ "ids": out, "warning": self.doc.walls_overlap_warning(&out) }));
                }
                let (copy, mirror) = (flag("copy"), matches!(x, Xform::Mirror { .. }));
                if marks.iter().any(|m| !is_section(m)) {
                    if copy {
                        return Err("elevation markers and the project points cannot be copied".into());
                    }
                    if mirror {
                        return Err("elevation markers and the project points cannot be mirrored".into());
                    }
                }
                let mut made: Vec<Id> = vec![];
                let out = self.doc.grouped(if copy { "Copy" } else { "Move" }, |d| {
                    for &m in &marks {
                        if let Some(sec) = d.section(m).cloned() {
                            // a mirrored section keeps looking at the same side of the model
                            let mut n = sec.clone();
                            n.start = x.apply(sec.start);
                            n.end = x.apply(sec.end);
                            n.bends = sec.bends.iter().map(|b| x.apply(*b)).collect();
                            n.flipped = sec.flipped != mirror;
                            n.pinned = false;
                            let mut patch = serde_json::to_value(&n).map_err(|e| e.to_string())?;
                            // Geometry transforms must not write legacy instance symbols into a shared marker type.
                            if let Some(fields) = patch.as_object_mut() { fields.remove("family"); fields.remove("tail_family"); }
                            if copy {
                                // a copy of a reference section points at the same view; any other copy makes its own
                                let nid = match sec.reference {
                                    Some(target) => d.add_reference_section(sec.level, n.start, n.end, n.flipped, target)?,
                                    None => d.add_section(sec.level, n.start, n.end, n.flipped)?,
                                };
                                if let Some(view_type) = sec.view.and_then(|view| d.view(view)).and_then(|view| d.view_type_of(view)) {
                                    if let Some(view) = d.section(nid).and_then(|s| s.view) { d.patch_view(view, &json!({ "view_type": view_type }))?; }
                                }
                                d.patch_section(nid, &patch)?;
                                made.push(nid);
                            } else {
                                patch["pinned"] = json!(sec.pinned);
                                d.patch_section(m, &patch)?;
                            }
                        } else if is_site(&m) {
                            let which = if m == SITE_BASE_ID { openarch_model::site::SitePoint::Base } else { openarch_model::site::SitePoint::Survey };
                            let Some((_, loc)) = d.project_location() else { return Err("the project has no location".to_string()) };
                            let cur = if m == SITE_BASE_ID { loc.base } else { loc.survey };
                            let np = x.apply(Point::new(cur.x, cur.y));
                            d.move_site_point(which, openarch_model::site::P3 { x: np.x, y: np.y, z: cur.z })?;
                        } else if let Some(mk) = d.elevation_marker(m).cloned() {
                            let turn = if let Xform::Rotate { angle_deg, .. } = x { angle_deg } else { 0.0 };
                            d.set_marker_pose(m, x.apply(mk.position), mk.rotation_deg + turn)?;
                        }
                    }
                    if rest.is_empty() { Ok(vec![]) } else { d.transform_elements(&rest, x, EditOptions { copy, disjoin: flag("disjoin") }) }
                })?;
                let mut all: Vec<Id> = if copy { vec![] } else { marks.clone() };
                all.extend(made);
                all.extend(out);
                Ok(json!({ "ids": all, "warning": self.doc.walls_overlap_warning(&all) }))
            }
            "annotation_family" => {
                let id = id_of(p, "id")?;
                let f = self.doc.annotation_family(id).ok_or("not an annotation family")?;
                let mut v = serde_json::to_value(f).map_err(|e| e.to_string())?;
                v["id"] = json!(id);
                v["params"] = json!(f.kind.params());
                v["kind"] = json!(f.kind);
                v["in_use"] = json!(self.doc.annotation_family_in_use(id));
                v["category"] = json!(f.kind.category());
                v["subcategories"] = json!(self.doc.symbol_subcategories(f.kind));
                v["fill_patterns"] = graphics::fill_pattern_defs(&self.doc);
                v["drawing"] = json!(self.doc.symbol_drawing(f, true));
                v["annotation_widths"] = json!(self.doc.line_weights().map(|(_, w)| w.annotation.clone()).unwrap_or_default());
                Ok(v)
            }
            // the family editor's drawing of a family it is changing, as paths (hidden lines and regions marked)
            "annotation_paths" => {
                let mut f: openarch_model::annotation::AnnotationFamily = serde_json::from_value(p.get("family").cloned().ok_or("missing family")?).map_err(|e| format!("bad family: {e}"))?;
                f.read_old_drawing();
                Ok(json!(self.doc.symbol_drawing(&f, true)))
            }
            // a filled or masking region's sketch: its edges grouped into closed loops
            "annotation_region_loops" => {
                let edges: Vec<openarch_model::annotation::RegionEdge> = serde_json::from_value(p.get("edges").cloned().ok_or("missing edges")?).map_err(|e| format!("bad edges: {e}"))?;
                match openarch_model::annotation::region_loops(&edges) {
                    Ok(loops) => Ok(json!({ "ok": true, "loops": loops })),
                    Err(e) => Ok(json!({ "ok": false, "error": { "message": e.message, "at": e.at } })),
                }
            }
            "set_annotation_family" => {
                let f: openarch_model::annotation::AnnotationFamily = serde_json::from_value(p.get("family").cloned().ok_or("missing family")?).map_err(|e| format!("bad family: {e}"))?;
                self.doc.set_annotation_family(id_of(p, "id")?, f)?;
                Ok(json!({}))
            }
            "duplicate_annotation_family" => Ok(json!({ "id": self.doc.duplicate_annotation_family(id_of(p, "id")?, p.get("name").and_then(|v| v.as_str()).ok_or("missing name")?)? })),
            "delete_annotation_family" => {
                self.doc.delete_annotation_family(id_of(p, "id")?)?;
                Ok(json!({}))
            }
            "patch_spot_type" => {
                self.doc.patch_spot_type(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            "duplicate_spot_type" => Ok(json!({ "id": self.doc.duplicate_spot_type(id_of(p, "id")?, p.get("name").and_then(|v| v.as_str()).ok_or("missing name")?)? })),
            "patch_level_type" => {
                self.doc.patch_level_type(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            "patch_view_type" => {
                self.doc.patch_view_type(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            "patch_view_marker_type" => {
                self.doc.patch_view_marker_type(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            "duplicate_view_marker_type" => Ok(json!({ "id": self.doc.duplicate_view_marker_type(id_of(p, "id")?, p.get("name").and_then(|v| v.as_str()).ok_or("missing name")?)? })),
            "duplicate_view_type" => Ok(json!({ "id": self.doc.duplicate_view_type(id_of(p, "id")?, p.get("name").and_then(|v| v.as_str()).ok_or("missing name")?)? })),
            "duplicate_level_type" => Ok(json!({ "id": self.doc.duplicate_level_type(id_of(p, "id")?, p.get("name").and_then(|v| v.as_str()).ok_or("missing name")?)? })),
            "describe_level_type" => {
                let id = id_of(p, "id")?;
                Ok(props::level_type_props(&self.doc, id, self.doc.level_type(id).ok_or("not a level type")?))
            }
            "move_vertical" => {
                // elevation views: { ids, dz, copy? }. A copy is made first (sideways by dx, dy when given), then lifted.
                let ids = ids_of(p, "ids")?;
                let dz = num_of(p, "dz").unwrap_or(0.0);
                let (dx, dy) = (p.get("dx").and_then(|v| v.as_f64()).unwrap_or(0.0), p.get("dy").and_then(|v| v.as_f64()).unwrap_or(0.0));
                let copy = p.get("copy").and_then(|v| v.as_bool()).unwrap_or(false);
                // levels only move up and down, grids only sideways
                let is_level = |d: &Document, i: &Id| d.level(*i).is_some();
                let is_grid = |d: &Document, i: &Id| d.grid(*i).is_some();
                let out = self.doc.grouped(if copy { "Copy" } else { "Move" }, |d| {
                    // a copied level is made at its new height here; the rest are copied, then lifted
                    let (levels, rest): (Vec<Id>, Vec<Id>) = ids.iter().copied().partition(|i| copy && is_level(d, i));
                    let mut copies = vec![];
                    for l in levels {
                        copies.push(d.copy_level(l, dz)?);
                    }
                    let lateral: Vec<Id> = rest.iter().copied().filter(|i| !is_level(d, i)).collect();
                    let mut target = rest.clone();
                    if !lateral.is_empty() && (copy || dx != 0.0 || dy != 0.0) {
                        let moved = d.transform_elements(&lateral, Xform::Move { dx, dy }, EditOptions { copy, disjoin: false })?;
                        if copy {
                            target = moved;
                        }
                    }
                    if dz != 0.0 {
                        let lift: Vec<Id> = target.iter().copied().filter(|i| !is_grid(d, i)).collect();
                        if !lift.is_empty() {
                            d.move_vertical(&lift, dz)?;
                        }
                    }
                    target.extend(copies);
                    Ok(target)
                })?;
                Ok(json!({ "ids": out }))
            }
            "offset" => {
                let ids: Vec<Id> = p.get("ids").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_u64()).collect()).unwrap_or_default();
                let out = self.doc.offset_walls(&ids, num_of(p, "dist")?, p.get("copy").and_then(|v| v.as_bool()).unwrap_or(false))?;
                Ok(json!({ "ids": out }))
            }
            "trim" => {
                match p.get("mode").and_then(|v| v.as_str()) {
                    Some("corner") => self.doc.trim_corner(id_of(p, "a")?, point_of(p.get("pick_a").ok_or("missing pick_a")?)?, id_of(p, "b")?, point_of(p.get("pick_b").ok_or("missing pick_b")?)?)?,
                    Some("single") => self.doc.trim_extend(id_of(p, "wall")?, point_of(p.get("pick").ok_or("missing pick")?)?, id_of(p, "boundary")?)?,
                    _ => return Err("mode must be corner or single".into()),
                }
                Ok(json!({}))
            }
            "align" => {
                let ids: Vec<Id> = p.get("ids").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_u64()).collect()).unwrap_or_default();
                let pair = |k: &str| -> Result<(Point, Point), String> {
                    let a = p.get(k).and_then(|v| v.as_array()).filter(|a| a.len() == 2).ok_or_else(|| format!("{k} must be two points"))?;
                    Ok((point_of(&a[0])?, point_of(&a[1])?))
                };
                let out = self.doc.align_elements(&ids, pair("reference")?, pair("target")?)?;
                Ok(json!({ "ids": out }))
            }
            "temp_dimensions" => {
                // dimensions for one selected element, or for a door or window about to be placed
                let settings: TempDimSettings = p.get("settings").map(|v| serde_json::from_value(v.clone()).unwrap_or_default()).unwrap_or_default();
                let refs: BTreeMap<String, Id> = p.get("refs").and_then(|v| v.as_object()).map(|o| o.iter().filter_map(|(k, v)| v.as_u64().map(|i| (k.clone(), i))).collect()).unwrap_or_default();
                let dims = if let Some(t) = p.get("type_id").and_then(|v| v.as_u64()) {
                    let host = id_of(p, "host_id")?;
                    match self.doc.placement_at(t, host, point_of(p.get("point").ok_or("missing point")?)?) {
                        Some((u, width)) => self.doc.opening_dims(None, host, u, width, settings, &refs, false),
                        None => vec![],
                    }
                } else {
                    let pins: Pins = p.get("pins").map(|v| serde_json::from_value(v.clone()).unwrap_or_default()).unwrap_or_default();
                    self.doc.temp_dimensions_pinned(id_of(p, "id")?, settings, &refs, &pins)
                };
                Ok(json!({ "dims": dims }))
            }
            "temp_dim_lines" => {
                // the reference lines the selected element's dimensions can be dragged to (a component's differ by
                // which of its dimensions, so the key names it)
                let id = id_of(p, "id")?;
                let lines = match p.get("key").and_then(|v| v.as_str()) {
                    Some(k) => self.doc.dim_lines_for(id, k),
                    None => self.doc.dim_lines(id),
                }
                .ok_or("that element has no dimensions")?;
                Ok(serde_json::to_value(lines).map_err(|e| e.to_string())?)
            }
            "set_temp_dimension" => {
                let edit: DimEdit = serde_json::from_value(p.get("edit").cloned().ok_or("missing edit")?).map_err(|e| format!("bad edit: {e}"))?;
                self.doc.apply_temp_dimension(&edit, num_of(p, "current")?, num_of(p, "value")?)?;
                Ok(json!({}))
            }
            // ---- permanent dimensions ----
            "dimension_candidates" => {
                let settings: TempDimSettings = p.get("settings").map(|v| serde_json::from_value(v.clone()).unwrap_or_default()).unwrap_or_default();
                let want = if p.get("want").and_then(|v| v.as_str()) == Some("arc") { DimWant::Arc } else { DimWant::Line };
                let c = self.doc.dim_candidates_for(id_of(p, "view_id")?, point_of(p.get("point").ok_or("missing point")?)?, num_of(p, "tol")?, settings, want);
                Ok(json!({ "candidates": c }))
            }
            "preview_dimension" => {
                // a dimension as it would look, without storing it: new (view_id, kind, refs, line_point) or an existing one with its line moved (id, line_point)
                let line_point = point_of(p.get("line_point").ok_or("missing line_point")?)?;
                let draw = if let Some(id) = p.get("id").and_then(|v| v.as_u64()) {
                    self.doc.preview_dimension_line(id, line_point)?
                } else {
                    let kind: DimKind = serde_json::from_value(p.get("kind").cloned().unwrap_or(json!("aligned"))).map_err(|_| "unknown dimension kind".to_string())?;
                    let refs: Vec<DimRef> = serde_json::from_value(p.get("refs").cloned().ok_or("missing refs")?).map_err(|e| format!("bad refs: {e}"))?;
                    let axis = p.get("axis").filter(|v| !v.is_null()).map(|v| serde_json::from_value::<[f64; 2]>(v.clone())).transpose().map_err(|_| "bad axis".to_string())?;
                    self.doc.preview_dimension(id_of(p, "view_id")?, kind, refs, line_point, axis, p.get("type_id").and_then(|v| v.as_u64()), p.get("reflex").and_then(|v| v.as_bool()).unwrap_or(false))?
                };
                let ty = self.doc.dimension_type(draw.type_id).cloned().unwrap_or_else(openarch_model::dimension::DimensionType::standard);
                let mut v = serde_json::to_value(&draw).map_err(|e| e.to_string())?;
                v["type"] = dimension_type_json(&ty);
                Ok(json!({ "dimension": v }))
            }
            "global_params" => {
                let d = &self.doc;
                let list: Vec<Value> = d
                    .global_params()
                    .into_iter()
                    .map(|(id, g)| {
                        json!({
                            "id": id, "name": g.name, "kind": g.kind, "value": g.value, "formula": g.formula, "reporting": g.reporting, "group": g.group,
                            "error": d.global_formula_error(id), "labels": d.labelled_by(id), "associated": d.associated_with(id).len(),
                        })
                    })
                    .collect();
                Ok(json!({ "params": list }))
            }
            "add_global_param" => {
                use openarch_model::family::{ParamKind, ParamValue};
                let kind: ParamKind = serde_json::from_value(p.get("kind").cloned().unwrap_or(json!("length"))).map_err(|_| "unknown kind".to_string())?;
                let value = match p.get("value") {
                    Some(Value::Bool(b)) => ParamValue::Bool(*b),
                    Some(Value::String(t)) => ParamValue::Text(t.clone()),
                    Some(v) if v.is_number() => ParamValue::Number(v.as_f64().unwrap_or(0.0)),
                    _ => match kind {
                        ParamKind::YesNo => ParamValue::Bool(false),
                        ParamKind::Text | ParamKind::Material | ParamKind::FamilyType => ParamValue::Text(String::new()),
                        ParamKind::Length => ParamValue::Number(1000.0),
                        _ => ParamValue::Number(0.0),
                    },
                };
                let g = openarch_model::globalparam::GlobalParam {
                    name: p.get("name").and_then(|v| v.as_str()).ok_or("missing name")?.to_string(),
                    kind,
                    value,
                    formula: p.get("formula").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()).map(String::from),
                    reporting: p.get("reporting").and_then(|v| v.as_bool()).unwrap_or(false),
                    group: p.get("group").and_then(|v| v.as_str()).unwrap_or("Dimensions").to_string(),
                };
                let id = self.doc.add_global_param(g)?;
                Ok(json!({ "id": id }))
            }
            "patch_global_param" => {
                self.doc.patch_global_param(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            "delete_global_param" => {
                self.doc.delete_global_param(id_of(p, "id")?)?;
                Ok(json!({}))
            }
            "label_dimension" => {
                let seg = p.get("segment").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                self.doc.label_dimension(id_of(p, "id")?, seg, p.get("param").and_then(|v| v.as_u64()))?;
                Ok(json!({}))
            }
            "associate_global" => {
                let name = p.get("param").and_then(|v| v.as_str()).ok_or("missing param")?;
                self.doc.associate_global(id_of(p, "id")?, name, p.get("global").and_then(|v| v.as_u64()))?;
                Ok(json!({}))
            }
            "add_dimension" => {
                let kind: DimKind = serde_json::from_value(p.get("kind").cloned().unwrap_or(json!("aligned"))).map_err(|_| "unknown dimension kind".to_string())?;
                let refs: Vec<DimRef> = serde_json::from_value(p.get("refs").cloned().ok_or("missing refs")?).map_err(|e| format!("bad refs: {e}"))?;
                let axis = p.get("axis").filter(|v| !v.is_null()).map(|v| serde_json::from_value::<[f64; 2]>(v.clone())).transpose().map_err(|_| "bad axis".to_string())?;
                let id = self.doc.add_dimension(id_of(p, "view_id")?, kind, refs, point_of(p.get("line_point").ok_or("missing line_point")?)?, axis, p.get("type_id").and_then(|v| v.as_u64()))?;
                Ok(json!({ "id": id }))
            }
            "patch_dimension" => {
                // labels and the type's label display go to their own commands; the rest is the dimension's own
                let id = id_of(p, "id")?;
                let mut patch = p.get("patch").ok_or("missing patch")?.clone();
                if let Some(obj) = patch.as_object_mut() {
                    if let Some(ls) = obj.remove("labels") {
                        for l in ls.as_array().cloned().unwrap_or_default() {
                            let k = l.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                            self.doc.label_dimension(id, k, l.get("param").and_then(|v| v.as_u64()))?;
                        }
                    }
                    if let Some(b) = obj.remove("show_label_value").and_then(|v| v.as_bool()) {
                        let tid = self.doc.dimension(id).ok_or("not a dimension")?.dim_type;
                        self.doc.set_dimension_type_label_value(tid, b)?;
                    }
                }
                if patch.as_object().is_some_and(|o| !o.is_empty()) {
                    self.doc.patch_dimension(id, &patch)?;
                }
                Ok(json!({}))
            }
            "set_dimension_value" => {
                let seg = p.get("segment").and_then(|v| v.as_u64()).ok_or("missing segment")? as usize;
                self.doc.set_dimension_value(id_of(p, "id")?, seg, num_of(p, "value")?)?;
                Ok(json!({}))
            }
            "edit_dimension_refs" => {
                let insert = match p.get("insert").filter(|v| !v.is_null()) {
                    Some(v) => {
                        let at = v.get("index").and_then(|x| x.as_u64()).ok_or("missing index")? as usize;
                        let r: DimRef = serde_json::from_value(v.get("ref").cloned().ok_or("missing ref")?).map_err(|e| format!("bad ref: {e}"))?;
                        Some((at, r))
                    }
                    None => None,
                };
                let remove = p.get("remove").and_then(|v| v.as_u64()).map(|v| v as usize);
                self.doc.edit_dimension_refs(id_of(p, "id")?, insert, remove)?;
                Ok(json!({}))
            }
            "promote_temp_dimension" => {
                let settings: TempDimSettings = p.get("settings").map(|v| serde_json::from_value(v.clone()).unwrap_or_default()).unwrap_or_default();
                let refs: BTreeMap<String, Id> = p.get("refs").and_then(|v| v.as_object()).map(|o| o.iter().filter_map(|(k, v)| v.as_u64().map(|i| (k.clone(), i))).collect()).unwrap_or_default();
                let pins: Pins = p.get("pins").map(|v| serde_json::from_value(v.clone()).unwrap_or_default()).unwrap_or_default();
                let key = p.get("key").and_then(|v| v.as_str()).ok_or("missing key")?;
                let id = self.doc.promote_temp_dimension(id_of(p, "view_id")?, id_of(p, "id")?, key, settings, &refs, &pins, num_of(p, "offset_mm")?)?;
                Ok(json!({ "id": id }))
            }
            // ---- spot elevations, coordinates and slopes ----
            "spot_surfaces" => {
                // an elevation or section takes a pick tolerance (mm), as its lines have no inside to click in
                let (vid, pt) = (id_of(p, "view_id")?, point_of(p.get("point").ok_or("missing point")?)?);
                let hits = match p.get("tol").and_then(|v| v.as_f64()) {
                    Some(tol) if self.doc.is_elevation_like(vid) => self.doc.elevation_spot_hits(vid, pt, tol),
                    _ => self.doc.surfaces_at(vid, pt),
                };
                Ok(json!({ "surfaces": hits }))
            }
            "add_spot" => {
                let (view, kind, target, host, surface, shoulder, leader) = spot_args(p)?;
                let id = self.doc.add_spot(view, kind, target, host, surface, shoulder, leader, p.get("type_id").and_then(|v| v.as_u64()))?;
                Ok(json!({ "id": id }))
            }
            "preview_spot" => {
                let (view, kind, target, host, surface, shoulder, leader) = spot_args(p)?;
                let draw = self.doc.preview_spot(view, kind, target, host, surface, shoulder, leader, p.get("type_id").and_then(|v| v.as_u64()))?;
                let ty = self.doc.spot_type(draw.type_id).cloned().unwrap_or_else(|| openarch_model::spot::SpotType::new("Spot", kind));
                let mut v = serde_json::to_value(&draw).map_err(|e| e.to_string())?;
                v["type"] = spot_type_json(&ty);
                Ok(json!({ "spot": v }))
            }
            "patch_spot" => {
                self.doc.patch_spot(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            // ---- sketch mode (floors now; roofs, ceilings and openings reuse these) ----
            "sketch_make" => sketch_make(p),
            // curves as a sketch session holds them (shape, flattened points, snap points)
            "sketch_describe" => Ok(json!({ "curves": curves_of(p, "curves")?.iter().map(describe_curve).collect::<Vec<_>>() })),
            "sketch_edit" => sketch_edit(p),
            "sketch_check" => {
                let curves = curves_of(p, "curves")?;
                match self.doc.check_floor_sketch(&curves) {
                    Ok(loops) => {
                        let polys: Vec<Vec<[f64; 2]>> = loops.iter().map(|l| curve::loop_polygon(l, 0.5).iter().map(|q| [q.x, q.y]).collect()).collect();
                        Ok(json!({ "ok": true, "loops": loops.len(), "polys": polys }))
                    }
                    Err(message) => {
                        let at = curve::sketch_loops(&curves).err().and_then(|e| e.at);
                        Ok(json!({ "ok": false, "error": { "message": message, "at": at } }))
                    }
                }
            }
            "pick_walls" => {
                let ids: Vec<Id> = p.get("ids").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_u64()).collect()).unwrap_or_default();
                let offset = p.get("offset").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let core = p.get("to_core").and_then(|v| v.as_bool()).unwrap_or(false);
                let face = match p.get("face").and_then(|v| v.as_str()) {
                    Some(f) => openarch_model::sketch::PickFace::parse(f).ok_or("face must be exterior, interior, centre or cursor")?,
                    None => openarch_model::sketch::PickFace::default(),
                };
                let curves = self.doc.pick_wall_lines(&ids, point_of(p.get("pick").ok_or("missing pick")?)?, offset, core, face)?;
                Ok(json!({ "curves": curves.iter().map(describe_curve).collect::<Vec<_>>() }))
            }
            "add_floor_sketch" => {
                let (slope, span) = slope_span(p)?;
                let id = self.doc.add_floor_sketch(id_of(p, "type_id")?, id_of(p, "level_id")?, curves_of(p, "curves")?, slope, span)?;
                Ok(json!({ "id": id }))
            }
            "set_floor_sketch" => {
                let (slope, span) = slope_span(p)?;
                self.doc.set_floor_sketch(id_of(p, "id")?, curves_of(p, "curves")?, slope, span)?;
                Ok(json!({}))
            }
            // ---- family form sketches: loops to sketch curves and back (openarch_model::famsketch) ----
            "family_sketch_of" => {
                use openarch_model::famgeom::{Loop, PlaneId};
                let loops: Vec<Loop> = serde_json::from_value(p.get("loops").cloned().ok_or("missing loops")?).map_err(|e| format!("bad loops: {e}"))?;
                let planes: std::collections::BTreeMap<PlaneId, f64> = serde_json::from_value(p.get("planes").cloned().unwrap_or(json!({}))).map_err(|e| format!("bad planes: {e}"))?;
                let (curves, locks, kept) = openarch_model::famsketch::curves_from_loops(&loops, &planes)?;
                Ok(json!({ "curves": curves.iter().map(describe_curve).collect::<Vec<_>>(), "locks": locks, "kept": kept }))
            }
            "family_sketch_loops" => {
                use openarch_model::famgeom::PlaneId;
                use openarch_model::famsketch::{Kept, SketchLock};
                let curves = curves_of(p, "curves")?;
                let locks: Vec<SketchLock> = serde_json::from_value(p.get("locks").cloned().unwrap_or(json!([]))).map_err(|e| format!("bad locks: {e}"))?;
                let kept: Vec<Kept> = serde_json::from_value(p.get("kept").cloned().unwrap_or(json!([]))).map_err(|e| format!("bad kept: {e}"))?;
                let planes: std::collections::BTreeMap<PlaneId, f64> = serde_json::from_value(p.get("planes").cloned().unwrap_or(json!({}))).map_err(|e| format!("bad planes: {e}"))?;
                match openarch_model::famsketch::loops_from_curves(&curves, &locks, &kept, &planes) {
                    Ok(loops) => Ok(json!({ "ok": true, "loops": loops })),
                    Err(e) => Ok(json!({ "ok": false, "error": { "message": e.message, "at": e.at } })),
                }
            }
            // a sweep's path from its sketch: one chain of the curves, open or closed
            "family_sketch_path" => {
                use openarch_model::famgeom::PlaneId;
                use openarch_model::famsketch::{Kept, SketchLock};
                let curves = curves_of(p, "curves")?;
                let locks: Vec<SketchLock> = serde_json::from_value(p.get("locks").cloned().unwrap_or(json!([]))).map_err(|e| format!("bad locks: {e}"))?;
                let kept: Vec<Kept> = serde_json::from_value(p.get("kept").cloned().unwrap_or(json!([]))).map_err(|e| format!("bad kept: {e}"))?;
                let planes: std::collections::BTreeMap<PlaneId, f64> = serde_json::from_value(p.get("planes").cloned().unwrap_or(json!({}))).map_err(|e| format!("bad planes: {e}"))?;
                match openarch_model::famsketch::path_from_curves(&curves, &locks, &kept, &planes) {
                    Ok(path) => Ok(json!({ "ok": true, "path": path })),
                    Err(e) => Ok(json!({ "ok": false, "error": { "message": e } })),
                }
            }
            // ---- Edit Profile: a wall's outline sketched in an elevation or section (openarch_model::wallprofile) ----
            "wall_profile_sketch" => {
                let (curves, base, top) = self.doc.wall_profile_sketch(id_of(p, "id")?, id_of(p, "view_id")?)?;
                Ok(json!({ "curves": curves.iter().map(describe_curve).collect::<Vec<_>>(), "base": base, "top": top }))
            }
            "set_wall_profile" => {
                self.doc.set_wall_profile(id_of(p, "id")?, id_of(p, "view_id")?, &curves_of(p, "curves")?)?;
                Ok(json!({}))
            }
            "reset_wall_profile" => {
                self.doc.reset_wall_profile(id_of(p, "id")?)?;
                Ok(json!({}))
            }
            // the Wall Opening tool's type, the family added first in a project made before it existed
            "wall_opening_type" => {
                use openarch_model::family::{wall_opening_family, WALL_OPENING};
                let fam = self.doc.families().into_iter().find(|(_, f)| f.name == WALL_OPENING).map(|(id, _)| id);
                let fam = match fam {
                    Some(f) => f,
                    None => { let sf = wall_opening_family(); self.doc.add_family(sf.family, sf.types)?.0 }
                };
                let t = self.doc.family_types().into_iter().find(|(_, t)| t.family == fam).map(|(id, _)| id).ok_or("the Wall Opening family has no type")?;
                Ok(json!({ "type_id": t, "family_id": fam }))
            }
            // Attach Top: { ids, point } the roof under a plan point takes the walls' tops; Detach Top: { ids }
            "attach_top" => {
                let ids: Vec<Id> = p.get("ids").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_u64()).collect()).unwrap_or_default();
                let roof = match p.get("roof_id").and_then(|v| v.as_u64()) {
                    Some(r) => r,
                    None => self.doc.roof_at(point_of(p.get("point").ok_or("missing point")?)?).ok_or("Click a roof to attach the walls to.")?,
                };
                self.doc.attach_wall_tops(&ids, Some(roof))?;
                Ok(json!({ "roof_id": roof }))
            }
            "detach_top" => {
                let ids: Vec<Id> = p.get("ids").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_u64()).collect()).unwrap_or_default();
                self.doc.attach_wall_tops(&ids, None)?;
                Ok(json!({}))
            }
            // ---- export: files the page writes (PDF, DXF, settings), and where they go by default ----
            "write_file" => {
                let path = PathBuf::from(p.get("path").and_then(|v| v.as_str()).ok_or("missing path")?);
                let bytes = match (p.get("base64").and_then(|v| v.as_str()), p.get("text").and_then(|v| v.as_str())) {
                    (Some(b), _) => base64_decode(b).ok_or("bad base64")?,
                    (None, Some(t)) => t.as_bytes().to_vec(),
                    _ => return Err("missing base64 or text".into()),
                };
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| format!("could not make {}: {e}", dir.display()))?;
                }
                std::fs::write(&path, &bytes).map_err(|e| format!("could not write {}: {e}", path.display()))?;
                Ok(json!({ "path": path.to_string_lossy(), "bytes": bytes.len() }))
            }
            "read_file" => {
                let path = PathBuf::from(p.get("path").and_then(|v| v.as_str()).ok_or("missing path")?);
                Ok(json!({ "text": std::fs::read_to_string(&path).map_err(|e| format!("could not read {}: {e}", path.display()))? }))
            }
            "default_dir" => {
                let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
                let docs = home.join("Documents");
                Ok(json!({ "path": if docs.is_dir() { docs } else { home }.to_string_lossy() }))
            }
            "view_print" => {
                let (v, paper) = self.doc.print_view(id_of(p, "view_id")?).ok_or("this view cannot be printed yet")?;
                Ok(json!({ "paper": paper, "views": [v], "title_block": null }))
            }
            // ---- sheets (openarch_model::sheet) ----
            "project_units" => Ok(json!(self.doc.project_units())),
            "set_project_units" => {
                let u = serde_json::from_value(p.get("units").cloned().ok_or("missing units")?).map_err(|e| format!("bad units: {e}"))?;
                self.doc.set_project_units(u)?;
                Ok(json!({}))
            }
            "set_project_info" => {
                let info = serde_json::from_value(p.get("info").cloned().ok_or("missing info")?).map_err(|e| format!("bad project information: {e}"))?;
                self.doc.set_project_info(info)?;
                Ok(json!({}))
            }
            "add_sheet" => {
                let collection = p.get("collection").and_then(|v| v.as_u64());
                let number = p.get("number").and_then(|v| v.as_str()).map(str::to_string).unwrap_or_else(|| self.doc.next_sheet_number(collection));
                let name = p.get("name").and_then(|v| v.as_str()).unwrap_or("Unnamed");
                let tb = p.get("title_block").and_then(|v| v.as_u64());
                let placeholder = p.get("placeholder").and_then(|v| v.as_bool()).unwrap_or(false);
                Ok(json!({ "id": self.doc.add_sheet_to(&number, name, tb, collection, placeholder)? }))
            }
            // { id, how: "empty" | "with_views" | "with_detailing" }
            "duplicate_sheet" => {
                let how = serde_json::from_value(p.get("how").cloned().unwrap_or(json!("empty"))).map_err(|e| format!("bad duplicate option: {e}"))?;
                Ok(json!({ "id": self.doc.duplicate_sheet(id_of(p, "id")?, how)? }))
            }
            // ---- schedules (schedule.rs)
            // the categories a schedule can list, with how many elements each has now
            "schedule_categories" => {
                let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
                for (id, _) in self.doc.iter() {
                    if let Some(c) = self.schedule_category(id) {
                        *counts.entry(c).or_default() += 1;
                    }
                }
                // Multi-Category first, with every model element
                use openarch_model::schedule::{MULTI_CATEGORY, TAKEOFF_CATEGORIES};
                let all: usize = counts.values().sum();
                let mut out = vec![json!({ "name": MULTI_CATEGORY, "count": all, "takeoff": true })];
                out.extend(schedule::model_categories().iter().map(|c| json!({ "name": c, "count": counts.get(c).copied().unwrap_or(0), "takeoff": TAKEOFF_CATEGORIES.contains(&c.as_str()) })));
                // area schedules, one category per area scheme
                for (_, s) in self.doc.area_schemes() {
                    let c = format!("Areas ({})", s.name);
                    out.push(json!({ "name": c, "count": counts.get(&c).copied().unwrap_or(0), "takeoff": false }));
                }
                Ok(json!(out))
            }
            "add_keynote_legend" => Ok(json!({ "id": self.doc.add_keynote_legend(p["name"].as_str().unwrap_or("Keynote Legend"))? })),
            "add_schedule" => {
                if p["key"].as_bool().unwrap_or(false) { return self.create_key_schedule(p); }
                let category = p.get("category").and_then(|v| v.as_str()).ok_or("missing category")?;
                let takeoff = p.get("takeoff").and_then(|v| v.as_bool()).unwrap_or(false);
                let name = p.get("name").and_then(|v| v.as_str()).map(str::to_string).unwrap_or_else(|| match category {
                    openarch_model::schedule::SHEETS => "Sheet List".into(),
                    openarch_model::schedule::VIEWS => "View List".into(),
                    c if takeoff => format!("{} Material Takeoff", c.trim_end_matches('s')),
                    c => format!("{} Schedule", c.trim_end_matches('s')),
                });
                Ok(json!({ "id": self.doc.add_schedule(category, &name, takeoff)? }))
            }
            "schedule_table" => self.schedule_table(id_of(p, "id")?),
            // the ends of walls' location lines and the height of their bases (their work plane), for grips in 3D
            "wall_ends" => {
                let ids: Vec<Id> = p.get("ids").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
                let d = &self.doc;
                let walls: Vec<Value> = ids
                    .iter()
                    .filter_map(|id| match d.get(*id) {
                        Some(Element::Wall(w)) if w.curve.is_none() => {
                            let z = d.level(w.base_level).map_or(0.0, |l| l.elevation_mm) + w.base_offset_mm;
                            Some(json!({ "id": id, "start": [w.start.x, w.start.y], "end": [w.end.x, w.end.y], "z_mm": z }))
                        }
                        _ => None,
                    })
                    .collect();
                Ok(json!({ "walls": walls }))
            }
            // a few of a schedule's settings at once (Filter by Sheet from a placed schedule's properties)
            "patch_schedule" => {
                let id = id_of(p, "id")?;
                let def = self.doc.schedule(id).ok_or("not a schedule")?.clone();
                let def = openarch_model::doc::apply_patch(&def, p.get("patch").ok_or("missing patch")?)?;
                let def = self.prepare_key_definition(id, def)?;
                let units = self.schedule_param_units(&def.category);
                self.doc.set_schedule(id, def, &|f| units.get(&f.name).copied().unwrap_or(openarch_model::schedule::Unit::Text))?;
                Ok(json!({}))
            }
            "place_schedule" => {
                let at = p.get("at").and_then(|v| serde_json::from_value::<[f64; 2]>(v.clone()).ok()).ok_or("missing at")?;
                Ok(json!({ "id": self.doc.place_schedule(id_of(p, "sheet")?, id_of(p, "schedule")?, at)? }))
            }
            "patch_sheet_schedule" => {
                let id = id_of(p, "id")?;
                let Some(Element::SheetSchedule(s)) = self.doc.get(id).cloned() else { return Err("not a schedule on a sheet".into()) };
                let s = openarch_model::doc::apply_patch(&s, p.get("patch").ok_or("missing patch")?)?;
                self.doc.set_sheet_schedule(id, s)?;
                Ok(json!({}))
            }
            "schedule_fields" => {
                let category = p["category"].as_str().ok_or("missing category")?;
                if p["key"].as_bool().unwrap_or(false) { Ok(json!(self.key_fields(category, p["id"].as_u64()))) }
                else { Ok(self.schedule_fields(category, p["takeoff"].as_bool().unwrap_or(false))) }
            },
            "set_schedule" => {
                let id = id_of(p, "id")?;
                let def: openarch_model::schedule::ScheduleDef = serde_json::from_value(p.get("def").cloned().ok_or("missing def")?).map_err(|e| format!("bad schedule: {e}"))?;
                let def = self.prepare_key_definition(id, def)?;
                let units = self.schedule_param_units(&def.category);
                self.doc.set_schedule(id, def, &|f| units.get(&f.name).copied().unwrap_or(openarch_model::schedule::Unit::Text))?;
                Ok(json!({}))
            }
            "next_sheet_number" => Ok(json!({ "number": self.doc.next_sheet_number(p.get("collection").and_then(|v| v.as_u64())) })),
            "add_sheet_collection" => Ok(json!({ "id": self.doc.add_sheet_collection(p.get("name").and_then(|v| v.as_str()).unwrap_or(""))? })),
            "patch_sheet_collection" => {
                let id = id_of(p, "id")?;
                let Some(Element::SheetCollection(c)) = self.doc.get(id).cloned() else { return Err("not a sheet collection".into()) };
                let c = openarch_model::doc::apply_patch(&c, p.get("patch").ok_or("missing patch")?)?;
                self.doc.set_sheet_collection(id, c)?;
                Ok(json!({}))
            }
            "patch_sheet" => {
                let id = id_of(p, "id")?;
                let s = self.doc.sheet(id).ok_or("not a sheet")?.clone();
                let s = openarch_model::doc::apply_patch(&s, p.get("patch").ok_or("missing patch")?)?;
                self.doc.set_sheet(id, s)?;
                Ok(json!({}))
            }
            "place_view" => {
                let c = p.get("centre").and_then(|v| serde_json::from_value::<[f64; 2]>(v.clone()).ok()).ok_or("missing centre")?;
                Ok(json!({ "id": self.doc.place_view(id_of(p, "sheet")?, id_of(p, "view")?, c)? }))
            }
            "patch_viewport" => {
                let id = id_of(p, "id")?;
                let Some(Element::Viewport(vp)) = self.doc.get(id).cloned() else { return Err("not a viewport".into()) };
                let vp = openarch_model::doc::apply_patch(&vp, p.get("patch").ok_or("missing patch")?)?;
                self.doc.set_viewport(id, vp)?;
                Ok(json!({}))
            }
            "sheet" => {
                // the paper, its title block drawn with the sheet's values, and the views on it
                let id = id_of(p, "id")?;
                let d = &self.doc;
                let s = d.sheet(id).ok_or("not a sheet")?;
                let tb = s.title_block.and_then(|t| match d.get(t) {
                    Some(Element::AnnotationFamily(f)) => Some(f),
                    _ => None,
                });
                // each label says the parameters it shows, so a double-click on it can edit them
                let title_block = tb.map(|f| {
                    let mut labels = serde_json::to_value(d.symbol_texts(f, &|q| d.sheet_param(id, q), false)).unwrap_or_default();
                    for l in labels.as_array_mut().into_iter().flatten() {
                        if let Some(lb) = l["label"].as_u64().and_then(|i| f.labels.get(i as usize)) {
                            l["params"] = json!(lb.params.iter().map(|p| p.param.clone()).collect::<Vec<_>>());
                        }
                    }
                    json!({ "name": f.name, "paths": d.symbol_drawing(f, false).body, "labels": labels })
                });
                // its schedules, each as a table (only what the sheet's views show, for Filter by Sheet)
                let mut visible = None;
                let mut schedules = vec![];
                for (sid, p) in d.sheet_schedules(id) {
                    let by_sheet = d.schedule(p.schedule).is_some_and(|x| x.filter_by_sheet);
                    if by_sheet && visible.is_none() {
                        visible = Some(self.sheet_visible_ids(id));
                    }
                    let table = self.schedule_table_for(p.schedule, if by_sheet { visible.as_ref() } else { None }).unwrap_or(Value::Null);
                    schedules.push(json!({ "id": sid, "schedule": p.schedule, "segments": p.segments, "repeat_headers": p.repeat_headers, "table": table }));
                }
                Ok(json!({ "id": id, "number": s.number, "name": s.name, "paper": d.sheet_paper(id), "title_block": title_block, "views": d.sheet_views(id), "schedules": schedules, "revision_table":self.revision_table(id), "revision_clouds":revisions::drawing(d,id)["revision_clouds"], "revision_tags":revisions::drawing(d,id)["revision_tags"], "additional_revisions":s.additional_revisions, "applicable_revisions":d.sheet_revisions(id),
                    "detail": d.detail_paths(id, 1.0, true, true), "text_notes": d.text_note_draws(id, 1.0), "symbols": symbols_json(d, id), "images": images_json(d, id),
                    "detail_lines": d.detail_lines(id).iter().map(|(i, l)| json!({ "id": i, "style": l.style, "pinned": l.pinned, "entry": describe_curve(&l.curve) })).collect::<Vec<_>>(),
                    "regions": d.detail_regions(id).iter().map(|(i, r)| json!({ "id": i, "masking": r.masking, "region_type": r.region_type })).collect::<Vec<_>>(),
                    "fill_patterns": graphics::fill_pattern_defs(d), "line_styles": d.line_styles() }))
            }
            "floor_sketch" => {
                let id = id_of(p, "id")?;
                let Some(Element::Floor(f)) = self.doc.get(id) else { return Err("not a floor".into()) };
                let curves: Vec<Curve> = f.loops().into_iter().flatten().collect();
                Ok(json!({
                    "id": id, "level_id": f.level, "type_id": f.floor_type,
                    "curves": curves.iter().map(describe_curve).collect::<Vec<_>>(),
                    "slope": f.slope, "span": f.span,
                }))
            }
            // ---- roofs: the footprint is a sketch with per-edge slope settings ----
            "add_roof_sketch" => {
                let id = self.doc.add_roof_sketch(id_of(p, "type_id")?, id_of(p, "level_id")?, roof_edges_of(p, "edges")?)?;
                Ok(json!({ "id": id }))
            }
            // Roof by Extrusion: { type_id, level_id, offset_mm?, view_id, curves (the view's terms), start_mm?, end_mm? }
            "add_roof_extrusion" => {
                let extent = match (p["start_mm"].as_f64(), p["end_mm"].as_f64()) { (Some(a), Some(b)) => Some((a, b)), _ => None };
                let id = self.doc.add_roof_extrusion(id_of(p, "type_id")?, id_of(p, "level_id")?, p["offset_mm"].as_f64().unwrap_or(0.0), id_of(p, "view_id")?, &curves_of(p, "curves")?, extent)?;
                Ok(json!({ "id": id }))
            }
            "roof_extrusion_sketch" => {
                let curves = self.doc.roof_extrusion_sketch(id_of(p, "id")?, id_of(p, "view_id")?)?;
                Ok(json!({ "curves": curves.iter().map(describe_curve).collect::<Vec<_>>() }))
            }
            "set_roof_extrusion_sketch" => {
                self.doc.set_roof_extrusion_sketch(id_of(p, "id")?, id_of(p, "view_id")?, &curves_of(p, "curves")?)?;
                Ok(json!({}))
            }
            "set_roof_sketch" => {
                self.doc.set_roof_sketch(id_of(p, "id")?, roof_edges_of(p, "edges")?)?;
                Ok(json!({}))
            }
            "roof_sketch" => {
                let id = id_of(p, "id")?;
                let Some(r) = self.doc.roof(id) else { return Err("not a roof".into()) };
                let entries: Vec<Value> = r
                    .edges()
                    .into_iter()
                    .map(|e| {
                        let mut v = describe_curve(&e.curve);
                        v["attr"] = json!({ "defines_slope": e.defines_slope, "slope_deg": e.slope_deg, "overhang_mm": e.overhang_mm });
                        v
                    })
                    .collect();
                Ok(json!({ "id": id, "level_id": r.level, "type_id": r.roof_type, "curves": entries }))
            }
            "patch_roof" => {
                self.doc.patch_roof(id_of(p, "id")?, p.get("patch").ok_or("missing patch")?)?;
                Ok(json!({}))
            }
            "set_roof_type" => {
                self.doc.set_roof_type(id_of(p, "id")?, id_of(p, "type_id")?)?;
                Ok(json!({}))
            }
            "pin" => {
                let ids: Vec<Id> = p.get("ids").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_u64()).collect()).unwrap_or_default();
                let pinned = p.get("pinned").and_then(|v| v.as_bool()).unwrap_or(true);
                self.doc.grouped(if pinned { "Pin" } else { "Unpin" }, |d| {
                    for id in &ids {
                        if openarch_model::curtain::part_of(*id).is_some() {
                            pin_curtain_part(d, *id, pinned)?;
                        }
                    }
                    let rest: Vec<Id> = ids.iter().copied().filter(|i| *i != SITE_BASE_ID && *i != SITE_SURVEY_ID && openarch_model::curtain::part_of(*i).is_none()).collect();
                    d.set_pinned(&rest, pinned)?;
                    if ids.contains(&SITE_BASE_ID) {
                        d.patch_project_location(&json!({ "base_pinned": pinned }))?;
                    }
                    if ids.contains(&SITE_SURVEY_ID) {
                        d.patch_project_location(&json!({ "survey_pinned": pinned }))?;
                    }
                    Ok(())
                })?;
                Ok(json!({}))
            }
            // Join Geometry: `a` is the element picked first (it cuts), `b` the second
            "join_geometry" | "unjoin_geometry" | "switch_join_order" => {
                let id = |k: &str| p.get(k).and_then(|v| v.as_u64()).ok_or_else(|| format!("{k} is required"));
                let (a, b) = (id("a")?, id("b")?);
                match method {
                    "join_geometry" => Ok(json!({ "id": self.doc.join_geometry(a, b)? })),
                    "unjoin_geometry" => self.doc.unjoin_geometry(a, b).map(|_| json!({})),
                    _ => self.doc.switch_join_order(a, b).map(|_| json!({})),
                }
            }
            // Selection Box: the view's section box made round the elements given, and turned on
            "section_box_selection" => {
                let view = id_of(p, "view_id")?;
                let ids: Vec<Id> = p.get("ids").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_u64()).collect()).unwrap_or_default();
                let b = self.doc.section_box_around(&ids).ok_or("pick walls, floors, roofs, ceilings or components to box")?;
                self.doc.patch_view(view, &json!({ "section_box": b }))?;
                Ok(json!({}))
            }
            "flip_walls" => {
                let ids: Vec<Id> = p.get("ids").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_u64()).collect()).unwrap_or_default();
                self.doc.flip_walls(&ids)?;
                Ok(json!({}))
            }
            "flip_instances" => {
                let ids: Vec<Id> = p.get("ids").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_u64()).collect()).unwrap_or_default();
                self.doc.flip_instances(&ids)?;
                Ok(json!({}))
            }
            "set_wall_height" => {
                self.doc.set_wall_height(id_of(p, "id")?, num_of(p, "height_mm")?)?;
                Ok(json!({}))
            }
            "set_wall_join" => {
                let kind = match p.get("kind").and_then(|v| v.as_str()) {
                    None => None,
                    Some("butt") => Some(JoinKind::Butt),
                    Some("miter") => Some(JoinKind::Miter),
                    Some("square_off") => Some(JoinKind::SquareOff),
                    Some(o) => return Err(format!("unknown join kind '{o}'")),
                };
                let cleanup = match p.get("cleanup").and_then(|v| v.as_str()) {
                    None => None,
                    Some("use_view") => Some(JoinCleanup::UseView),
                    Some("clean") => Some(JoinCleanup::Clean),
                    Some("dont_clean") => Some(JoinCleanup::DontClean),
                    Some(o) => return Err(format!("unknown cleanup '{o}'")),
                };
                let change = JoinChange {
                    allowed: p.get("allowed").and_then(|v| v.as_bool()),
                    kind,
                    through: p.get("through").and_then(|v| v.as_u64()),
                    cleanup,
                };
                self.doc.set_wall_join(id_of(p, "id")?, end_of(p)?, change)?;
                Ok(json!({}))
            }
            "wall_join_info" => self.wall_join_info(id_of(p, "id")?, end_of(p)?),
            "undo" => Ok(json!({ "done": self.doc.undo() })),
            "redo" => Ok(json!({ "done": self.doc.redo() })),
            "schedule" => Ok(self.schedule(
                p.get("wall_rate").and_then(|v| v.as_f64()).unwrap_or(0.0),
                p.get("floor_rate").and_then(|v| v.as_f64()).unwrap_or(0.0),
            )),
            "new_project" => {
                // the clipboard stays, marked as another project's
                let (clip, serial) = (self.clipboard.take(), self.doc_serial + 1);
                *self = Session::new();
                self.clipboard = clip;
                self.doc_serial = serial;
                Ok(json!({}))
            }
            // IFC4 export: { path, name? } (the name defaults to the file's stem)
            "ifc_schedule_properties" => Ok(json!(self.ifc_schedule_properties(p)?)),
            "export_ifc" => {
                let path = PathBuf::from(p.get("path").and_then(|v| v.as_str()).ok_or("missing path")?);
                let name = p.get("name").and_then(|v| v.as_str()).map(str::to_string).or_else(|| path.file_stem().map(|s| s.to_string_lossy().to_string())).unwrap_or_else(|| "OpenArch project".into());
                let properties = self.ifc_schedule_properties(p)?;
                // the phase exported: the one asked for, else the active view's
                let phase = p.get("phase").and_then(|v| v.as_u64()).or_else(|| self.doc.active_spatial_phase());
                let text = self.doc.export_ifc_phase(&name, &properties, phase);
                std::fs::write(&path, &text).map_err(|e| format!("could not write {}: {e}", path.display()))?;
                Ok(json!({ "path": path.to_string_lossy(), "bytes": text.len(), "schedule_sets": properties.len() }))
            }
            "save" => {
                let path = match p.get("path").and_then(|v| v.as_str()) {
                    Some(s) => PathBuf::from(s),
                    None => self.path.clone().ok_or("no file name yet")?,
                };
                // generated materials keep their maps in the file
                materials::fill_generated(&self.doc)?;
                // the file as it was is kept as a numbered backup; one that cannot be made does not stop the save
                use openarch_model::store::Backup;
                let (backup, backup_error) = match self.doc.save_keeping_backups(&path)? {
                    Backup::None => (None, None),
                    Backup::Made(to) => (Some(to.to_string_lossy().to_string()), None),
                    Backup::Failed(why) => (None, Some(why)),
                };
                self.path = Some(path.clone());
                self.saved_revision = self.doc.revision();
                Ok(json!({ "path": path.to_string_lossy(), "backup": backup, "backup_error": backup_error, "backups": openarch_model::store::backups_of(&path).len() }))
            }
            // File > Options: how many numbered backups of this project a save keeps (kept in the project file)
            "set_max_backups" => {
                let count = p.get("count").and_then(|v| v.as_u64()).ok_or("missing count")?;
                self.doc.set_max_backups(u32::try_from(count).map_err(|_| "too many backups")?)?;
                Ok(json!({ "max_backups": self.doc.max_backups() }))
            }
            // Open IFC: a new, unsaved project from an IFC file; what came in and what was left out
            "open_ifc" => {
                let path = PathBuf::from(p.get("path").and_then(|v| v.as_str()).ok_or("missing path")?);
                let bytes = std::fs::read(&path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
                let (doc, report) = Document::from_ifc(&bytes)?;
                self.doc = doc;
                self.doc_serial += 1;
                self.path = None;
                // unsaved until it is saved as a project
                self.saved_revision = u64::MAX;
                Ok(json!({
                    "schema": report.schema, "project": report.project, "counts": report.counts, "skipped": report.skipped,
                    "moved": report.moved.map(|m| [m.x, m.y]),
                }))
            }
            // Insert > Import IFC: the file's elements added to the open project, one undo step
            "import_ifc" => {
                let path = PathBuf::from(p.get("path").and_then(|v| v.as_str()).ok_or("missing path")?);
                let bytes = std::fs::read(&path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
                let report = self.doc.import_ifc(&bytes)?;
                Ok(json!({
                    "schema": report.schema, "project": report.project, "counts": report.counts, "skipped": report.skipped,
                    "moved": report.moved.map(|m| [m.x, m.y]),
                }))
            }
            "open" => {
                let path = PathBuf::from(p.get("path").and_then(|v| v.as_str()).ok_or("missing path")?);
                let doc = Document::open(&path)?;
                // the generated materials' 3D maps, made in the background where the cache lacks them
                materials::warm_cache(&doc);
                self.saved_revision = doc.revision();
                self.doc = doc;
                self.doc_serial += 1;
                self.path = Some(path);
                Ok(json!({}))
            }
            other => Err(format!("unknown method '{other}'")),
        }
    }

    /// An elevation or section view's drawing. Cut items of a section carry the style their category and material give
    /// them (cut line, cut pattern), and the hatch definitions come with the data.
    fn elevation_json(&self, vid: Id) -> Res {
        let d = &self.doc;
        let _drawing = d.drawing(vid);
        let data = d.elevation_data(vid)?;
        let mut v = serde_json::to_value(&data).map_err(|e| e.to_string())?;
        let settings = d.effective_settings(vid).ok_or("not a view")?;
        // detail lines, regions and text notes drawn in the view, in its own frame (along the view, and height)
        if let Some(o) = v.as_object_mut() {
            o.extend(detail_json(d, vid, &settings));
            if let Some(revisions)=revisions::drawing(d,vid).as_object(){o.extend(revisions.clone());}
            if let Some(tags) = self.tag_drawing(vid).as_object() { o.extend(tags.clone()); } o.insert("symbols".into(), symbols_json(d, vid)); o.insert("images".into(), images_json(d, vid));
            if let Some(t) = callouts::drawing(d, vid).as_object() { o.extend(t.clone()); }
            // a callout view is cropped by its callout: its crop grips belong to the callout in the parent view
            o.insert("callout_of".into(), json!(d.callout_of_view(vid).map(|(id, c)| json!({ "id": id, "parent": c.parent }))));
        }
        // permanent dimensions, measured in the view's own frame
        let hidden_here = d.view(vid).map(|x| x.hidden_elements.clone()).unwrap_or_default();
        let overrides = d.view(vid).map(|x| x.element_overrides.clone()).unwrap_or_default();
        v["dimensions"] = Value::Array(
            d.dimensions_in(vid)
                .into_iter()
                .filter(|(id, _)| !hidden_here.contains(id))
                .filter_map(|(id, dm)| {
                    let style = style_for(d, &settings, "Dimensions", None, overrides.get(&id), "normal", &Hint::default())?;
                    let draw = d.dimension_draw(id)?;
                    let ty = d.dimension_type(dm.dim_type).cloned().unwrap_or_else(openarch_model::dimension::DimensionType::standard);
                    let mut j = serde_json::to_value(&draw).ok()?;
                    j["style"] = style;
                    j["type"] = dimension_type_json(&ty);
                    Some(j)
                })
                .collect(),
        );
        // spot elevations, standing on the lines the view names
        v["spots"] = Value::Array(
            d.spots_in(vid)
                .into_iter()
                .filter(|(id, _)| !hidden_here.contains(id))
                .filter_map(|(id, sp)| {
                    let style = style_for(d, &settings, "Spot Elevations", None, overrides.get(&id), "normal", &Hint::default())?;
                    let draw = d.spot_draw(id)?;
                    let ty = d.spot_type(sp.spot_type).cloned().unwrap_or_else(|| openarch_model::spot::SpotType::new("Spot", sp.kind));
                    let mut j = serde_json::to_value(&draw).ok()?;
                    j["style"] = style;
                    j["type"] = spot_type_json(&ty);
                    j["category"] = json!("Spot Elevations");
                    Some(j)
                })
                .collect(),
        );
        let Some(view) = d.view(vid) else { return Ok(v) };
        let mut items: Vec<Value> = vec![];
        for (it, mut j) in data.items.iter().zip(v["items"].as_array().cloned().unwrap_or_default()) {
            let hint = it.material.as_deref().and_then(|m| d.material(m)).map(Hint::from_material).unwrap_or_default();
            if it.cut {
                // a category switched off in the view leaves its cut out
                let Some(style) = style_for(d, &settings, it.category, it.sub.as_deref(), d.graphics_of(view, &it.id).as_ref(), "cut", &hint) else { continue };
                j["style"] = style;
            } else if let Some(style) = style_for(d, &settings, it.category, it.sub.as_deref(), d.graphics_of(view, &it.id).as_ref(), "projection", &hint) {
                // the projection pen its lines are drawn with
                j["style"] = style;
                // a surface colour override (by element, or a filter) is the face's shaded colour too
                if let Some(c) = d.graphics_of(view, &it.id).and_then(|o| o.surface_foreground.color.filter(|_| o.surface_foreground.visible)) { j["fill"] = json!(c); }
            }
            items.push(j);
        }
        v["items"] = Value::Array(items);
        v["fill_patterns"] = graphics::fill_pattern_defs(d);
        v["line_patterns"] = graphics::line_pattern_defs(d);
        // grids in the Grids object style (and the view's overrides), as plans draw them
        for g in v["grids"].as_array_mut().into_iter().flatten() {
            let Some(id) = g["id"].as_u64() else { continue };
            if let Some(style) = style_for(d, &settings, "Grids", None, d.graphics_of(view, &id).as_ref(), "normal", &Hint::default()) { g["style"] = style; }
        }
        v["crop"] = json!({ "enabled": view.crop.enabled, "visible": view.crop.region_visible });
        if view.section.is_none() {
            return Ok(v);
        }
        v["section_id"] = json!(view.section);
        v["section"] = view.section.and_then(|sid| d.section(sid).map(|s| json!({ "id": sid, "flipped": s.flipped, "pinned": s.pinned, "length": s.length(), "far_clip": s.far_clip, "runs": s.view_runs().map(|(_, r)| r) }))).unwrap_or(Value::Null);
        Ok(v)
    }

    fn doc_info(&self) -> Value {
        let d = &self.doc;
        json!({
            "revision": d.revision(),
            "dirty": d.revision() != self.saved_revision,
            "max_backups": d.max_backups(),
            "most_backups": openarch_model::store::MOST_BACKUPS,
            "path": self.path.as_ref().map(|p| p.to_string_lossy().to_string()),
            "views": d.views().iter().map(|(id, v)| json!({
                "id": id, "name": v.name, "view_kind": v.view_kind, "level_id": v.level, "area_scheme": v.area_scheme, "template_id": v.template, "type_id": d.view_type_of(v),
                "marker_id": v.elevation.as_ref().map(|e| e.marker), "slot": v.elevation.as_ref().map(|e| e.slot), "section_id": v.section, "view_type_id": v.view_type, "orbit": v.orbit,
                "parent": d.primary_of(*id),
            })).collect::<Vec<_>>(),
            "arrays": d.group_arrays().iter().map(|(id, a)| json!({ "id": id, "members": a.members, "count": a.members.len(), "move_to": if a.to_last { "last" } else { "second" }, "kind": if matches!(a.step, openarch_model::array::ArrayKind::Radial { .. }) { "radial" } else { "linear" } })).collect::<Vec<_>>(),
            "group_types": d.group_types().iter().map(|(id, t)| json!({ "id": id, "name": t.name, "kind": t.kind, "attached_to": t.attached_to, "view_kind": t.view_kind, "count": d.group_instances().iter().filter(|(_, g)| g.group_type == *id).count() })).collect::<Vec<_>>(),
            "groups": d.group_instances().iter().map(|(id, g)| json!({
                "id": id, "type_id": g.group_type, "name": d.group_type(g.group_type).map(|t| t.name.clone()), "kind": d.group_type(g.group_type).map(|t| t.kind), "view_id": g.frame.view, "parent": g.parent,
                "origin": g.frame.origin, "angle_deg": g.frame.angle_deg, "mirrored": g.frame.mirrored, "level_id": g.frame.level, "pinned": g.pinned,
                "members": g.live(d).into_iter().map(|(_, m)| m).collect::<Vec<_>>(),
                "excluded": d.group_type(g.group_type).map_or(0, |t| t.members.len()).saturating_sub(g.live(d).len()),
            })).collect::<Vec<_>>(),
            "grid_types": d.grid_types().iter().map(|(id, t)| json!({ "id": id, "name": t.name, "label": t.name })).collect::<Vec<_>>(),
            "view_types": d.view_types().iter().map(|(id, t)| json!({ "id": id, "name": t.name, "label": t.name, "view_kind": t.view_kind, "template_for_new": t.template_for_new, "default": d.default_view_type(t.view_kind) == Some(*id) })).collect::<Vec<_>>(),
            "level_types": d.level_types().iter().map(|(id, t)| json!({ "id": id, "name": t.name, "label": t.name, "head": t.head })).collect::<Vec<_>>(),
            "line_styles": d.line_styles(),
            "filled_region_types": d.filled_region_types().iter().map(|(id, t)| json!({ "id": id, "name": t.name, "label": t.name })).collect::<Vec<_>>(),
            "dimension_types": d.dimension_types().iter().map(|(id, t)| json!({ "id": id, "name": t.name, "label": t.name })).collect::<Vec<_>>(),
            "text_note_types": d.text_note_types().iter().map(|(id, t)| json!({ "id": id, "name": t.name, "label": t.name, "style": d.text_style(Some(t)) })).collect::<Vec<_>>(),
            "sheets": d.sheets().iter().map(|(id, s)| json!({ "id": id, "number": s.number, "name": s.name, "appears_in_list": s.appears_in_list, "title_block": s.title_block, "placeholder": s.placeholder, "collection": s.collection })).collect::<Vec<_>>(),
            "sheet_collections": d.sheet_collections().iter().map(|(id, c)| json!({ "id": id, "name": c.name })).collect::<Vec<_>>(),
            "title_blocks": d.annotation_families().iter().filter(|(_, f)| f.kind == openarch_model::annotation::AnnotationKind::TitleBlock).map(|(id, f)| json!({ "id": id, "name": f.name, "paper": f.paper_mm })).collect::<Vec<_>>(),
            "placed_views": d.viewports().iter().map(|(_, v)| json!([v.view, v.sheet])).collect::<Vec<_>>(),
            "project": d.project_info(),
            "annotation_families": d.annotation_families().iter().map(|(id, f)| json!({ "id": id, "name": f.name, "label": f.name, "kind": f.kind, "category": f.kind.category(), "in_use": d.annotation_family_in_use(*id) })).collect::<Vec<_>>(),
            "view_templates": d.view_templates().iter().map(|(id, t)| json!({ "id": id, "name": t.name, "view_kind": t.view_kind })).collect::<Vec<_>>(),
            "model_categories": MODEL_CATEGORIES,
            "annotation_categories": ANNOTATION_CATEGORIES,
            "levels": d.levels().iter().map(|(id, l)| json!({ "id": id, "name": l.name, "elevation_mm": l.elevation_mm, "elevation": d.level_display_elevation(l), "building_story": l.building_story })).collect::<Vec<_>>(),
            "site_ids": { "base": SITE_BASE_ID, "survey": SITE_SURVEY_ID },
            "extruded_roofs": d.roofs().into_iter().filter(|(_, r)| matches!(r.shape, openarch_model::roof::RoofShape::Extrusion(_))).map(|(id, _)| id).collect::<Vec<_>>(),
            "profiled_walls": d.iter().filter(|(_, e)| matches!(e, Element::Wall(w) if w.profile.is_some())).map(|(id, _)| id).collect::<Vec<_>>(),
            "attached_walls": d.iter().filter(|(_, e)| matches!(e, Element::Wall(w) if !w.top_attach.is_empty())).map(|(id, _)| id).collect::<Vec<_>>(),
            "wall_types": d.wall_types().iter().map(|(id, t)| json!({
                "id": id, "name": t.name, "thickness_mm": t.thickness_mm(),
                // reach left/right of each location line, for the plan preview
                "extents": LOCATION_LINES.iter().map(|ll| (ll.0.to_string(), t.extents(ll.1))).collect::<std::collections::BTreeMap<_, _>>(),
            })).chain(d.stacked_wall_types().iter().map(|(id, t)| {
                // a stacked type previews as its Variable member
                let v = t.members.iter().find(|m| m.variable).and_then(|m| d.wall_type(m.wall_type));
                json!({
                    "id": id, "name": t.name, "stacked": true, "family": "Stacked Wall", "thickness_mm": t.thickness_mm(d),
                    "extents": LOCATION_LINES.iter().map(|ll| (ll.0.to_string(), v.map_or((50.0, 50.0), |v| v.extents(ll.1)))).collect::<std::collections::BTreeMap<_, _>>(),
                })
            })).collect::<Vec<_>>(),
            "location_lines": LOCATION_LINES.iter().map(|ll| json!({ "value": ll.0, "label": ll.2 })).collect::<Vec<_>>(),
            "families": d.families().iter().map(|(id, f)| json!({
                "id": id, "name": f.name, "category": f.category.label(), "host": f.host, "plan_symbol": f.plan_symbol,
                "built_in": f.built_in, "has_body": !f.body.is_empty(), "source_path": f.source_path,
                "catalog": f.catalog.iter().map(|r| r.name.clone()).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "family_types": d.family_types().iter().filter_map(|(id, t)| {
                let f = d.family(t.family)?;
                let num = |n: &str| d.type_param(t, n).and_then(|v| v.as_f64()).unwrap_or(0.0);
                Some(json!({
                    "id": id, "name": t.name, "family_id": t.family, "family": f.name, "category": f.category.label(),
                    "label": format!("{}: {}", f.name, t.name), "width": num("Width"), "height": num("Height"),
                }))
            }).collect::<Vec<_>>(),
            "floor_types": d.floor_types().iter().map(|(id, t)| json!({ "id": id, "name": t.name, "thickness_mm": t.thickness_mm() })).collect::<Vec<_>>(),
            "area_schemes": d.area_schemes().iter().map(|(id, s)| json!({ "id": id, "name": s.name, "description": s.description, "rules": s.rules, "built_in": s.built_in, "has_areas": d.areas().iter().any(|(_, a)| d.scheme_of_area(a) == Some(*id)) })).collect::<Vec<_>>(),
            "soffit_types": d.soffit_types().iter().map(|(id, t)| json!({ "id": id, "name": t.name, "thickness_mm": t.thickness_mm() })).collect::<Vec<_>>(),
            "ceiling_types": d.ceiling_types().iter().map(|(id, t)| json!({ "id": id, "name": t.name, "thickness_mm": t.thickness_mm(), "grid": t.grid })).collect::<Vec<_>>(),
            "structural_types": structural::types(d),
            "toposolid_types": d.toposolid_types().iter().map(|(id, t)| json!({ "id": id, "name": t.name, "thickness_mm": t.thickness_mm() })).collect::<Vec<_>>(),
            "stair_types": d.stair_types().iter().map(|(id, t)| json!({ "id": id, "name": t.name, "width_mm": t.rules.min_run_width_mm, "family": "Stair" })).collect::<Vec<_>>(),
            "railing_types": d.railing_types().iter().map(|(id, t)| json!({ "id": id, "name": t.name, "family": "Railing" })).collect::<Vec<_>>(),
            "ramp_types": d.ramp_types().iter().map(|(id, t)| json!({ "id": id, "name": t.name, "family": "Ramp", "max_slope_ratio": t.max_slope_ratio })).collect::<Vec<_>>(),
            "roof_types": d.roof_types().iter().map(|(id, t)| json!({ "id": id, "name": t.name, "thickness_mm": t.thickness_mm() })).collect::<Vec<_>>(),
            "undo": d.undo_name(),
            "redo": d.redo_name(),
        })
    }

    /// Everything the Wall Joins tool needs for one wall end: the walls in the
    /// join with their settings, the configurations to step through with
    /// Next / Previous, and which one is current.
    fn wall_join_info(&self, id: Id, which: u8) -> Res {
        let d = &self.doc;
        let at = d.walls_at_end(id, which);
        if at.is_empty() {
            return Err("not a wall".into());
        }
        let mut walls = vec![];
        let mut ends: Vec<(Id, EndJoin)> = vec![];
        for (wid, end) in &at {
            if let Some(Element::Wall(w)) = d.get(*wid) {
                let j = if *end == 0 { w.start_join } else { w.end_join };
                ends.push((*wid, j));
                walls.push(json!({
                    "id": wid, "end": end, "allowed": j.allowed, "kind": kind_name(j.kind),
                    "through": j.through, "cleanup": cleanup_name(j.cleanup),
                }));
            }
        }
        let joined: Vec<&(Id, EndJoin)> = ends.iter().filter(|(_, j)| j.allowed).collect();
        let mut options = vec![];
        let mut current = None;
        if joined.len() == 2 {
            let (a, b) = (joined[0], joined[1]);
            let (lo, hi) = if a.0 <= b.0 { (a, b) } else { (b, a) };
            // same rule as the geometry: explicit choice wins, else the older wall runs through
            let through = match (lo.1.through, hi.1.through) {
                (Some(true), _) | (_, Some(false)) => lo.0,
                (_, Some(true)) | (Some(false), _) => hi.0,
                _ => lo.0,
            };
            let kind = lo.1.kind;
            for (k, t) in [
                (JoinKind::Butt, Some(lo.0)),
                (JoinKind::Butt, Some(hi.0)),
                (JoinKind::Miter, None),
                (JoinKind::SquareOff, Some(lo.0)),
                (JoinKind::SquareOff, Some(hi.0)),
            ] {
                if k == kind && (k == JoinKind::Miter || t == Some(through)) {
                    current = Some(options.len());
                }
                options.push(json!({ "kind": kind_name(k), "through": t }));
            }
        }
        // a wall meeting the body of another (T join): always a butt into the host, so the
        // configuration is shown but cannot change (Miter and Square off are greyed out)
        let hosts = d.mid_join_hosts();
        let mid = at.iter().find_map(|(wid, end)| hosts.get(&(*wid, *end)).copied());
        let two = joined.len() == 2 && mid.is_none();
        let cur_kind: Option<String> = if mid.is_some() { Some("butt".into()) } else if two { current.and_then(|c| options[c]["kind"].as_str().map(String::from)) } else { None };
        let kinds: Vec<Value> = ["butt", "miter", "square_off"].iter().map(|k| json!({ "kind": k, "enabled": two || (mid.is_some() && *k == "butt") })).collect();
        Ok(json!({ "walls": walls, "options": options, "current": current,
                   "editable": two, "mid": mid, "kind": cur_kind, "kinds": kinds,
                   "steps": if two && cur_kind.as_deref() != Some("miter") { 2 } else { 0 },
                   "too_complex": at.len() > 4 }))
    }

    fn view_template_info(&self, id: Id) -> Res {
        let t = self.doc.view_template(id).ok_or("not a view template")?;
        Ok(json!({ "id": id, "name": t.name, "view_kind": t.view_kind, "included": t.included, "all_properties": TemplateProp::ALL }))
    }

    /// Data for the Visibility/Graphics dialog: every category with the
    /// override in effect, and whether a view template controls the tab.
    fn view_graphics(&self, view_id: Id) -> Res {
        let d = &self.doc;
        let v = d.view(view_id).ok_or("not a view")?;
        let eff = d.effective_settings(view_id).ok_or("not a view")?;
        let tpl = v.template.and_then(|t| d.view_template(t));
        let inc = |p: TemplateProp| tpl.is_some_and(|t| t.included.contains(&p));
        let list = |names: &[&str], map: &std::collections::BTreeMap<String, CategoryOverride>| {
            let mut all: Vec<String> = names.iter().map(|s| s.to_string()).collect();
            for k in map.keys() {
                if !all.contains(k) {
                    all.push(k.clone());
                }
            }
            all.into_iter()
                .map(|n| {
                    let o = map.get(&n).cloned().unwrap_or_default();
                    json!({ "name": n, "override": o })
                })
                .collect::<Vec<_>>()
        };
        Ok(json!({
            "view_id": view_id, "name": v.name,
            "model": list(MODEL_CATEGORIES, &eff.overrides.model), "model_locked": inc(TemplateProp::VgModel),
            "annotation": list(ANNOTATION_CATEGORIES, &eff.overrides.annotation), "annotation_locked": inc(TemplateProp::VgAnnotation),
            "imported": list(&[], &eff.overrides.imported), "imported_locked": inc(TemplateProp::VgImport),
            "filters": eff.overrides.filters, "filters_locked": inc(TemplateProp::VgFilters),
            "detail_level": eff.detail_level,
        }))
    }

    /// Data for the View Range dialog.
    fn view_range(&self, view_id: Id) -> Res {
        let d = &self.doc;
        let v = d.view(view_id).ok_or("not a view")?;
        let eff = d.effective_settings(view_id).ok_or("not a view")?;
        let r = d.resolve_view_range(v, &eff).ok_or("not a plan view")?;
        let tpl = v.template.and_then(|t| d.view_template(t));
        let finite = |x: f64| if x.is_finite() { json!(x) } else { Value::Null };
        Ok(json!({
            "view_id": view_id, "name": v.name, "range": eff.view_range,
            "locked": tpl.is_some_and(|t| t.included.contains(&TemplateProp::ViewRange)),
            "resolved": { "top": finite(r.top), "cut": r.cut, "bottom": finite(r.bottom), "depth": finite(r.depth) },
        }))
    }

    /// The first plan view of a level (for callers that only know the level).
    fn plan_view_of_level(&self, level: Id) -> Result<Id, String> {
        self.doc
            .views()
            .iter()
            .find(|(_, v)| v.view_kind.is_plan() && v.level == Some(level))
            .map(|(id, _)| *id)
            .ok_or_else(|| "no plan view for that level".to_string())
    }

    /// 2D drawing data for a plan view (millimetres): elements inside the view
    /// range, each classified cut / projection / beyond / underlay, with the
    /// style that the view's graphics overrides give them.
    fn plan(&self, p: &Value) -> Res {
        let d = &self.doc;
        let vid = match p.get("view_id").and_then(|v| v.as_u64()) {
            Some(v) => v,
            None => self.plan_view_of_level(id_of(p, "level_id")?)?,
        };
        if d.view(vid).is_some_and(|v| matches!(v.view_kind, openarch_model::view::ViewKind::Drafting | openarch_model::view::ViewKind::Legend)) {
            return Ok(self.drafting_json(vid));
        }
        // a dependent view draws its primary through its own crop
        let own_id = vid;
        let own = d.view(vid).filter(|v| v.view_kind.is_plan()).ok_or("not a plan view")?;
        let vid = d.annotation_view(vid);
        let view = d.view(vid).filter(|v| v.view_kind.is_plan()).ok_or("not a plan view")?;
        // openings follow the view's phase while it is drawn
        let _drawing = d.drawing(vid);
        let settings = d.effective_settings(vid).ok_or("not a view")?;
        let range = d.resolve_view_range(view, &settings).ok_or("view has no level")?;
        let polygons = d.wall_polygons();
        let outlines = d.wall_outlines();

        // underlay: other levels from base (inclusive) up to top (exclusive)
        let level_elev = |l: Id| d.level(l).map_or(0.0, |l| l.elevation_mm);
        let underlay = view.underlay.base_level.map(|b| {
            let lo = level_elev(b);
            let hi = match view.underlay.top_level {
                Some(t) => level_elev(t),
                None => d.levels().iter().map(|(_, l)| l.elevation_mm).filter(|e| *e > lo + 1e-6).fold(f64::INFINITY, f64::min),
            };
            (lo, hi)
        });
        let in_underlay = |l: Id| underlay.is_some_and(|(lo, hi)| view.level != Some(l) && level_elev(l) >= lo - 1e-6 && level_elev(l) < hi - 1e-6);

        let model_hidden = settings.display_model == DisplayModel::DoNotDisplay;
        // walls draw layer by layer above coarse detail (a category override can change it)
        let wall_detail = settings.overrides.model.get("Walls").and_then(|c| c.detail_level).unwrap_or(settings.detail_level);
        let layer_geo = if wall_detail == DetailLevel::Coarse { Default::default() } else { d.wall_layer_geometry() };
        let mut layered: Vec<LayeredWall> = vec![];
        let mut walls = vec![];
        let mut curtains = vec![];
        let mut floors = vec![];
        let mut roofs = vec![];
        let mut roof_sweeps = vec![];
        let mut inserts = vec![];
        for (id, e) in d.iter() {
            if view.hidden_elements.contains(&id) || model_hidden {
                continue;
            }
            match e {
                Element::Wall(w) => {
                    let Some(poly) = polygons.get(&id) else { continue };
                    // a wall with an edited profile is where its outline reaches
                    let (z0, z1) = d.wall_z_range(w);
                    let display = match range.classify(z0, z1) {
                        PlanDisplay::Hidden if in_underlay(w.base_level) => "underlay",
                        PlanDisplay::Hidden => continue,
                        PlanDisplay::Cut => "cut",
                        PlanDisplay::Projection => "projection",
                        PlanDisplay::Beyond => "beyond",
                    };
                    let t = d.wall_type(w.wall_type);
                    let hint = t.map(|t| layers_hint(d, &t.layers, &t.coarse_fill, settings.detail_level, true)).unwrap_or_default();
                    let Some(style) = style_for(d, &settings, "Walls", None, d.graphics_of(view, &id).as_ref(), display, &hint) else { continue };
                    // a curtain wall draws its panels and mullions: where the plane cuts them (the transoms below it seen
                    // from above), or all of them seen from above; at coarse detail just the line of its glass, at fine
                    // its glazing units
                    if let Some(spec) = d.curtain_of(w) {
                        let solids = if wall_detail == DetailLevel::Fine { d.curtain_solids_fine(id) } else { d.curtain_solids(id) };
                        let cut = (display == "cut").then_some(range.cut);
                        let rings = |mullion: bool| -> Vec<Vec<Value>> {
                            solids.iter().filter(|s| matches!(s.part, openarch_model::curtain::CurtainPart::Mullion { .. }) == mullion).flat_map(|s| s.plan_rings(w, cut)).map(|r| r.iter().map(pt).collect()).collect()
                        };
                        let below: Vec<Vec<Value>> = if display == "cut" {
                            solids.iter().filter(|s| s.face.is_none() && s.part == openarch_model::curtain::CurtainPart::Mullion { vertical: false } && s.z1 < range.cut - 1e-6 && s.z1 >= range.bottom - 1e-6).map(|s| s.ring.iter().map(pt).collect()).collect()
                        } else {
                            vec![]
                        };
                        let path = w.path();
                        let off = spec.panel.offset_mm;
                        let line: Vec<Value> = path
                            .pts
                            .iter()
                            .enumerate()
                            .map(|(i, p)| {
                                let (a, b) = if i + 1 < path.pts.len() { (path.pts[i], path.pts[i + 1]) } else { (path.pts[i - 1], path.pts[i]) };
                                let l = a.dist(&b).max(1e-9);
                                json!([p.x - (b.y - a.y) / l * off, p.y + (b.x - a.x) / l * off])
                            })
                            .collect();
                        curtains.push(json!({
                            "id": id, "display": display, "style": style.clone(),
                            "coarse": wall_detail == DetailLevel::Coarse,
                            "line": line, "panels": rings(false), "mullions": rings(true), "below": below,
                        }));
                        let extents = d.wall_extents(w);
                        walls.push(json!({
                            "layered": false, "curtain": true, "id": id,
                            "corners": poly.iter().map(pt).collect::<Vec<_>>(),
                            "curve": w.curve,
                            "grips": Document::wall_grips(w).iter().map(|q| [q.x, q.y]).collect::<Vec<_>>(),
                            "length": w.length(),
                            "pieces": [poly.iter().map(pt).collect::<Vec<_>>()],
                            "shape": [],
                            "start": pt(&w.start), "end": pt(&w.end),
                            "extents": [extents.0, extents.1],
                            "thickness": t.map_or(100.0, |t| t.thickness_mm()),
                            "type": t.map(|t| t.name.clone()),
                            "display": display, "style": style,
                            "pinned": w.pinned,
                            "faces": [{ "off": 0.0, "kind": "centre" }, { "off": extents.0, "kind": "face" }, { "off": -extents.1, "kind": "face" }],
                            "dont_clean": false,
                        }));
                        continue;
                    }
                    // doors and windows break the wall where they span the cut plane
                    let pieces: Vec<Vec<openarch_model::geom::Point>> = match outlines.get(&id) {
                        Some(o) => d.wall_plan_pieces(id, o, (display == "cut").then_some(range.cut)).into_iter().map(|q| q.to_vec()).collect(),
                        None => vec![poly.clone()], // a curved wall draws whole; its layers carry the openings
                    };
                    let layers = layer_geo.get(&id).map(|wl| d.wall_plan_layers(id, wl, (display == "cut").then_some(range.cut)));
                    let is_layered = layers.is_some();
                    // the wall as drawn: the outline of all its layers, which is what selecting it highlights
                    let shape: Vec<Vec<Value>> = layers
                        .as_ref()
                        .map(|ls| openarch_model::layers::union_rings(ls.iter().flat_map(|l| l.shapes.iter()).filter_map(|s| s.first())).into_iter().filter_map(|s| s.into_iter().next()).map(|r| r.iter().map(pt).collect()).collect())
                        .unwrap_or_default();
                    if let Some(layers) = layers {
                        layered.push(LayeredWall {
                            id,
                            display: match display { "cut" => "cut", "projection" => "projection", "beyond" => "beyond", _ => "underlay" },
                            wall_type: w.wall_type,
                            dont_clean: w.start_join.cleanup == JoinCleanup::DontClean || w.end_join.cleanup == JoinCleanup::DontClean,
                            layers,
                        });
                    }
                    // every face across the wall (offset from the location line, left positive), for Align and Mirror
                    let faces: Vec<Value> = {
                        let mut v = vec![json!({ "off": 0.0, "kind": "centre" })];
                        if let Some(wt) = d.wall_type_for(w) {
                            let n = wt.layers.len();
                            let core: Vec<usize> = wt.layers.iter().enumerate().filter(|(_, l)| l.core).map(|(i, _)| i).collect();
                            let mut off = d.wall_extents(w).0;
                            for i in 0..=n {
                                let kind = if i == 0 || i == n { "face" } else if core.first() == Some(&i) || core.last().map(|c| c + 1) == Some(i) { "core" } else { "layer" };
                                v.push(json!({ "off": off, "kind": kind }));
                                if i < n {
                                    off -= wt.layers[i].thickness_mm;
                                }
                            }
                        }
                        v
                    };
                    let extents = d.wall_extents(w);
                    // the wall's sweeps where the cut plane passes through them
                    let sweeps: Vec<Vec<Value>> = if display == "cut" {
                        d.wall_sweep_pieces(id, outlines.get(&id)).iter().flat_map(|pc| openarch_model::wallsweep::sweep_plan_cut(pc, range.cut)).map(|q| q.iter().map(pt).collect()).collect()
                    } else {
                        vec![]
                    };
                    walls.push(json!({
                        "layered": is_layered,
                        "sweeps": sweeps,
                        "id": id,
                        "corners": poly.iter().map(pt).collect::<Vec<_>>(),
                        "curve": w.curve,
                        "grips": Document::wall_grips(w).iter().map(|q| [q.x, q.y]).collect::<Vec<_>>(),
                        "length": w.length(),
                        "pieces": pieces.iter().map(|q| q.iter().map(pt).collect::<Vec<_>>()).collect::<Vec<_>>(),
                        "shape": shape,
                        "start": pt(&w.start), "end": pt(&w.end),
                        // how far the wall body reaches left and right of its location line
                        "extents": [extents.0, extents.1],
                        "thickness": t.map_or(100.0, |t| t.thickness_mm()),
                        "type": t.map(|t| t.name.clone()),
                        "display": display, "style": style,
                        "pinned": w.pinned,
                        "stack": w.stack.map(|s| s.parent),
                        "faces": faces,
                        "dont_clean": w.start_join.cleanup == JoinCleanup::DontClean || w.end_join.cleanup == JoinCleanup::DontClean,
                    }));
                }
                Element::FamilyInstance(inst) => {
                    let Some((fam, typ)) = d.instance_family(inst) else { continue };
                    let door_detail = settings.overrides.model.get(fam.category.label()).and_then(|c| c.detail_level).unwrap_or(settings.detail_level);
                    let Some(frame) = d.instance_frame(id) else { continue };
                    // a reflected ceiling plan looks up from its cut plane
                    let looked_at = if view.view_kind == openarch_model::view::ViewKind::CeilingPlan { range.classify_up(frame.z0, frame.z1) } else { range.classify_category(fam.category.label(), frame.z0, frame.z1) };
                    let ceiling = view.view_kind == openarch_model::view::ViewKind::CeilingPlan;
                    // wholly above a floor plan's cut plane (a high window, a wall cupboard): the family says whether
                    // that draws dashed in the Overhead style
                    let above = !ceiling && frame.z0 > range.cut;
                    let display = match looked_at {
                        PlanDisplay::Hidden if in_underlay(inst.level) => "underlay",
                        PlanDisplay::Hidden => continue,
                        PlanDisplay::Cut => "cut",
                        PlanDisplay::Projection if above && fam.settings.dashed_above => "overhead",
                        PlanDisplay::Projection => "projection",
                        PlanDisplay::Beyond => "beyond",
                    };
                    let look = if display == "cut" { symbol::PlanLook::Cut(range.cut) } else if above { symbol::PlanLook::Above } else { symbol::PlanLook::Below };
                    let Some(sym) = symbol::plan_symbol_look(d, id, door_detail, look) else { continue };
                    let cat = fam.category.label();
                    let hint = Hint::default();
                    let eo_held = d.graphics_of(view, &id);
        let eo = eo_held.as_ref();
                    let Some(style) = style_for(d, &settings, cat, None, eo, display, &hint) else { continue };
                    // each part of the symbol draws in its subcategory's style
                    let mut subs = serde_json::Map::new();
                    let part_subs: Vec<String> = sym.parts.iter().map(|p| p.subcategory.clone()).collect();
                    for sub in ["Frame/Mullion", "Plan Swing", "Panel", "Glass"].into_iter().chain(part_subs.iter().map(|x| x.as_str())) {
                        if sub.is_empty() || subs.contains_key(sub) {
                            continue;
                        }
                        if let Some(st) = style_for(d, &settings, cat, Some(sub), eo, display, &hint) {
                            subs.insert(sub.to_string(), st);
                        }
                    }
                    inserts.push(json!({
                        "id": id, "category": cat, "display": display, "style": style, "sub_styles": subs, "mark": inst.mark, "pinned": inst.pinned,
                        // the family and type, and the frame it is drawn in (a block in CAD export)
                        "name": format!("{} - {}", fam.name, typ.name), "at": pt(&frame.origin), "dir": [frame.dir.x, frame.dir.y],
                        "parts": sym.parts.iter().map(|p| json!({ "sub": p.subcategory, "rings": p.rings.iter().map(|r| r.iter().map(pt).collect::<Vec<_>>()).collect::<Vec<_>>(), "closed": p.closed, "filled": p.filled, "cut": p.cut, "masking": p.masking })).collect::<Vec<_>>(),
                        "glass": sym.glass.iter().map(|l| json!([pt(&l[0]), pt(&l[1])])).collect::<Vec<_>>(),
                        "footprint": sym.footprint.iter().map(pt).collect::<Vec<_>>(),
                        "lines": sym.lines.iter().map(|l| json!([pt(&l[0]), pt(&l[1])])).collect::<Vec<_>>(),
                        "arcs": sym.arcs.iter().map(|a| json!({ "c": pt(&a.centre), "r": a.radius, "from": a.from, "to": a.to })).collect::<Vec<_>>(),
                        "polys": sym.polys.iter().map(|q| q.iter().map(pt).collect::<Vec<_>>()).collect::<Vec<_>>(),
                        "frame": sym.frame.iter().map(|q| q.iter().map(pt).collect::<Vec<_>>()).collect::<Vec<_>>(),
                        // at Fine detail the frame is the steel itself, drawn solid
                        "frame_solid": door_detail == DetailLevel::Fine,
                        // a hosted door or window: where its flip controls go, on the wall's face on the family's
                        // exterior side, with that side's direction and the wall's
                        "flip": inst.host.is_some().then(|| {
                            let swing = if frame.flip_facing { -1.0 } else { 1.0 };
                            let face = frame.fam_world(0.0, (frame.wall_left + frame.wall_right) / 2.0);
                            json!({ "at": pt(&face), "out": [frame.left.x * swing, frame.left.y * swing], "along": [frame.dir.x, frame.dir.y], "hand": frame.flip_hand, "facing": frame.flip_facing })
                        }),
                    }));
                }
                Element::Floor(f) => {
                    let top = level_elev(f.level) + f.offset_mm;
                    let thick = d.floor_type(f.floor_type).map_or(0.0, |t| t.thickness_mm());
                    let display = match range.classify(top - thick, top) {
                        PlanDisplay::Hidden if in_underlay(f.level) => "underlay",
                        PlanDisplay::Hidden => continue,
                        PlanDisplay::Cut => "cut",
                        PlanDisplay::Projection => "projection",
                        PlanDisplay::Beyond => "beyond",
                    };
                    let hint = d.floor_type(f.floor_type).map(|t| layers_hint(d, &t.layers, &t.coarse_fill, settings.detail_level, true)).unwrap_or_default();
                    let Some(style) = style_for(d, &settings, "Floors", None, d.graphics_of(view, &id).as_ref(), display, &hint) else { continue };
                    floors.push(json!({ "id": id, "shape_points": f.points.iter().map(|q| [q.x, q.y, q.z]).collect::<Vec<_>>(), "lines": f.split_lines, "sloped": f.slope.is_some(), "curves": f.loops().concat(), "points": f.outline().iter().map(pt).collect::<Vec<_>>(), "rings": f.polygons(1.0).iter().map(|r| r.iter().map(pt).collect::<Vec<_>>()).collect::<Vec<_>>(), "display": display, "style": style, "pinned": f.pinned }));
                }
                // fascias and gutters: each piece's outline in plan, as roofs are seen
                Element::RoofSweep(_) => {
                    let pieces = d.roof_sweep_pieces(id);
                    let zs: Vec<f64> = pieces.iter().flat_map(|pc| pc.rings.iter().flat_map(|(a, b)| a.iter().chain(b.iter()).map(|q| q[2]))).collect();
                    if zs.is_empty() {
                        continue;
                    }
                    let (z0, z1) = zs.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), z| (a.min(*z), b.max(*z)));
                    let display = match range.classify(z0, z1) {
                        PlanDisplay::Hidden => continue,
                        PlanDisplay::Cut => "cut",
                        PlanDisplay::Projection => "projection",
                        PlanDisplay::Beyond => "beyond",
                    };
                    let Some(style) = style_for(d, &settings, "Roofs", None, d.graphics_of(view, &id).as_ref(), display, &Default::default()) else { continue };
                    let polys: Vec<Vec<[f64; 2]>> = pieces
                        .iter()
                        .map(|pc| openarch_model::site::convex_hull_2d(pc.rings.iter().flat_map(|(a, b)| a.iter().chain(b.iter()).map(|q| [q[0], q[1]])).collect()))
                        .filter(|h| h.len() >= 3)
                        .collect();
                    roof_sweeps.push(json!({ "id": id, "display": display, "style": style, "polys": polys }));
                }
                Element::Roof(r) => {
                    let Some(g) = d.roof_geometry(r) else { continue };
                    let rt = d.roof_type(r.roof_type);
                    let thick = rt.map_or(0.0, |t| t.thickness_mm());
                    // from the underside at the eave to the ridge
                    let display = match range.classify(g.base_z - thick * 1.2, g.top_z) {
                        PlanDisplay::Hidden if in_underlay(r.level) => "underlay",
                        PlanDisplay::Hidden => continue,
                        PlanDisplay::Cut => "cut",
                        PlanDisplay::Projection => "projection",
                        PlanDisplay::Beyond => "beyond",
                    };
                    let hint = rt.map(|t| layers_hint(d, &t.layers, &t.coarse_fill, settings.detail_level, true)).unwrap_or_default();
                    let Some(style) = style_for(d, &settings, "Roofs", None, d.graphics_of(view, &id).as_ref(), display, &hint) else { continue };
                    let rings: Vec<Vec<Value>> = g.regions.iter().flat_map(|reg| std::iter::once(&reg.outer).chain(reg.holes.iter())).map(|ring| ring.iter().map(pt).collect()).collect();
                    roofs.push(json!({
                        "id": id, "display": display, "style": style, "pinned": r.pinned,
                        "points": g.regions.first().map(|reg| reg.outer.iter().map(pt).collect::<Vec<_>>()).unwrap_or_default(),
                        "regions": g.regions.iter().map(|reg| json!({ "outer": reg.outer.iter().map(pt).collect::<Vec<_>>(), "holes": reg.holes.iter().map(|h| h.iter().map(pt).collect::<Vec<_>>()).collect::<Vec<_>>() })).collect::<Vec<_>>(),
                        "rings": rings,
                        "ridges": g.ridges.iter().map(|l| json!([pt(&l[0]), pt(&l[1])])).collect::<Vec<_>>(),
                        "marks": g.marks.iter().map(|m| json!({ "at": pt(&m.at), "up": m.up, "deg": m.deg })).collect::<Vec<_>>(),
                        "top": g.top_z, "base": g.base_z, "flat": !g.flat.is_empty() && g.faces.is_empty(),
                        "shape_points": r.points.iter().map(|q| [q.x, q.y, q.z]).collect::<Vec<_>>(), "lines": r.split_lines, "pitched": r.has_slope_edges(),
                        "extrusion": matches!(r.shape, openarch_model::roof::RoofShape::Extrusion(_)),
                    }));
                }
                _ => {}
            }
        }
        let finite = |v: f64| if v.is_finite() { json!(v) } else { Value::Null };
        // elevation markers and the project base and survey points (annotation and Site categories)
        let ann_shown = |cat: &str| settings.overrides.annotation.get(cat).map_or(true, |o| o.visible);
        let model_shown = |cat: &str| settings.overrides.model.get(cat).map_or(true, |o| o.visible);
        let markers: Vec<Value> = if ann_shown("Elevations") && !model_hidden {
            d.elevation_markers()
                .iter()
                .filter(|(id, _)| !view.hidden_elements.contains(id))
                .map(|(id, m)| json!({
                    "id": id, "x": m.position.x, "y": m.position.y, "rotation_deg": m.rotation_deg, "pinned": m.pinned, "level_id": m.level,
                    "family": d.marker_family(d.elevation_symbol(m)).map(|(fid, f)| symbol_json(d, fid, f)), "labels": d.marker_body_labels(m),
                    "slots": (0..4).map(|k| json!({
                        "slot": k, "view_id": m.slots[k], "name": m.slots[k].and_then(|v| d.view(v)).map(|v| v.name.clone()),
                        "look": [m.look(k).x, m.look(k).y], "labels": d.marker_pointer_labels(m, k),
                    })).collect::<Vec<_>>(),
                }))
                .collect()
        } else {
            vec![]
        };
        let sections: Vec<Value> = if ann_shown("Sections") && !model_hidden {
            let cut_z = view.level.and_then(|l| d.level(l)).map_or(0.0, |l| l.elevation_mm);
            d.sections()
                .iter()
                .filter(|(id, s)| !view.hidden_elements.contains(id) && d.section_shows_at(*id, cut_z) && s.axes().is_some())
                .map(|(id, s)| section_json(d, *id, s, vid))
                .collect()
        } else {
            vec![]
        };
        let grids: Vec<Value> = if ann_shown("Grids") && !model_hidden {
            d.grids()
                .iter()
                .filter(|(id, _)| !view.hidden_elements.contains(id))
                .filter_map(|(id, g)| {
                    let style = style_for(d, &settings, "Grids", None, d.graphics_of(view, id).as_ref(), "normal", &Hint::default())?;
                    let t = d.grid_type(g.grid_type);
                    Some(json!({
                        "id": id, "name": g.name, "path": g.path(1.5).iter().map(pt).collect::<Vec<_>>(),
                        "multi": g.multi_segment(), "bubbles": g.bubbles, "pinned": g.pinned, "style": style, "type_id": g.grid_type,
                        "bubble_dia_mm": t.map_or(8.0, |t| t.bubble_dia_mm),
                        "centre_segment": t.map_or(openarch_model::grid::CentreSegment::None, |t| t.centre_segment),
                        "end_segment_mm": t.map_or(20.0, |t| t.end_segment_mm),
                        "head_offsets": g.head_offsets.map(|o| o.map(|p| pt(&p))), "end_locks": g.end_locks,
                        "is_arc": matches!(g.curves.first(), Some(Curve::Arc { .. })) && g.curves.len() == 1,
                    }))
                })
                .collect()
        } else {
            vec![]
        };
        let dimensions: Vec<Value> = if ann_shown("Dimensions") && !model_hidden {
            d.dimensions_in(vid)
                .into_iter()
                .filter(|(id, _)| !view.hidden_elements.contains(id))
                // one measuring to an element of a design option the view does not show goes with it (spec 5.4)
                .filter(|(_, dm)| !dm.refs.iter().any(|r| d.option_hides(Some(view), r.spec.element())))
                .filter_map(|(id, dm)| {
                    let style = style_for(d, &settings, "Dimensions", None, d.graphics_of(view, &id).as_ref(), "normal", &Hint::default())?;
                    let draw = d.dimension_draw(id)?;
                    let ty = d.dimension_type(dm.dim_type).cloned().unwrap_or_else(openarch_model::dimension::DimensionType::standard);
                    let mut v = serde_json::to_value(&draw).ok()?;
                    v["style"] = style;
                    v["type"] = dimension_type_json(&ty);
                    Some(v)
                })
                .collect()
        } else {
            vec![]
        };
        let spots: Vec<Value> = if !model_hidden {
            d.spots_in(vid)
                .into_iter()
                .filter(|(id, _)| !view.hidden_elements.contains(id))
                .filter_map(|(id, sp)| {
                    let cat = match sp.kind {
                        SpotKind::Elevation => "Spot Elevations",
                        SpotKind::Coordinate => "Spot Coordinates",
                        SpotKind::Slope => "Spot Slopes",
                    };
                    if !ann_shown(cat) {
                        return None;
                    }
                    let style = style_for(d, &settings, cat, None, d.graphics_of(view, &id).as_ref(), "normal", &Hint::default())?;
                    let draw = d.spot_draw(id)?;
                    let ty = d.spot_type(sp.spot_type).cloned().unwrap_or_else(|| openarch_model::spot::SpotType::new("Spot", sp.kind));
                    let mut v = serde_json::to_value(&draw).ok()?;
                    v["style"] = style;
                    v["type"] = spot_type_json(&ty);
                    v["category"] = json!(cat);
                    Some(v)
                })
                .collect()
        } else {
            vec![]
        };
        // each point has its own category, hidden by default outside the Site plan; a hidden one is null
        let site_points = match d.project_location() {
            Some((_, loc)) if !model_hidden && (model_shown("Project Base Point") || model_shown("Survey Point")) => json!({
                "base": if model_shown("Project Base Point") { json!({ "id": SITE_BASE_ID, "x": loc.base.x, "y": loc.base.y, "pinned": loc.base_pinned }) } else { Value::Null },
                "survey": if model_shown("Survey Point") { json!({ "id": SITE_SURVEY_ID, "x": loc.survey.x, "y": loc.survey.y, "pinned": loc.survey_pinned, "clipped": loc.survey_clipped }) } else { Value::Null },
                "angle_true_north_deg": loc.angle_true_north_deg,
                "true_north": settings.orientation == Orientation::TrueNorth,
            }),
            _ => Value::Null,
        };
        // a plan set to True North turns by the angle to true north, so true north points up the screen
        let north_turn = match d.project_location() { Some((_, loc)) if settings.orientation == Orientation::TrueNorth => loc.angle_true_north_deg, _ => 0.0 };
        let section_tag = d.default_view_type(openarch_model::view::ViewKind::Section).and_then(|id| d.view_type(id))
            .and_then(|t| t.marker_type).and_then(|id| d.view_marker_type(id));
        let mut out = json!({
            "view": {
                "id": vid, "name": view.name, "level_id": view.level, "scale": settings.scale,
                "detail_level": settings.detail_level, "wall_join_display": settings.wall_join_display,
                "display_model": settings.display_model,
            },
            "north_turn_deg": north_turn,
            "range": { "top": finite(range.top), "cut": range.cut, "bottom": finite(range.bottom), "depth": finite(range.depth) },
            "crop": {
                "enabled": own.crop.enabled, "visible": own.crop.region_visible,
                "region": d.view_crop_region(own_id).map(|(a, b)| json!([pt(&a), pt(&b)])),
                "scope_box": own.scope_box.filter(|b| d.scope_box(*b).is_some()),
                "annotation": own.crop.annotation_crop, "annotation_offset": own.crop.annotation_offsets(),
            },
            "primary": d.primary_of(own_id),
            "walls": walls, "curtains": curtains, "floors": floors, "roofs": roofs, "roof_sweeps": roof_sweeps, "inserts": inserts,
            // where a demolished door or window has been filled in, drawn as new work in its wall
            "markers": markers, "marker_family": d.marker_family(None).map(|(fid, f)| symbol_json(d, fid, f)), "site_points": site_points, "sections": sections, "section_family": d.section_marker_family(section_tag.and_then(|t| t.head)).map(|(fid, f)| symbol_json(d, fid, f)),
            "section_tail_family": section_tag.and_then(|t| t.tail).and_then(|id| d.section_marker_family(Some(id))).map(|(fid, f)| symbol_json(d, fid, f)), "grids": grids, "dimensions": dimensions, "spots": spots,
            "wall_groups": graphics::wall_groups(d, &settings, view, &layered, settings.wall_join_display == WallJoinDisplay::CleanSameType),
            "line_patterns": graphics::line_pattern_defs(d), "fill_patterns": graphics::fill_pattern_defs(d),
        });
        if let Some(o) = out.as_object_mut() {
            if let Some(rooms)=rooms::drawing(d,vid).as_object(){o.extend(rooms.clone());}
            if let Some(c) = ceilings::drawing(d, vid).as_object() { o.extend(c.clone()); }
            if let Some(c) = soffits::drawing(d, vid).as_object() { o.extend(c.clone()); }
            if let Some(c) = shafts::drawing(d, vid).as_object() { o.extend(c.clone()); }
            if let Some(c) = scopeboxes::drawing(d, vid).as_object() { o.extend(c.clone()); }
            if let Some(c) = matchlines::drawing(d, vid).as_object() { o.extend(c.clone()); }
            if let Some(t) = topo::drawing(d, vid).as_object() { o.extend(t.clone()); }
            if let Some(t) = propline::drawing(d, vid).as_object() { o.extend(t.clone()); }
            if let Some(t) = cad::drawing(d, vid).as_object() { o.extend(t.clone()); }
            if let Some(t) = traffic::drawing(d, vid).as_object() { o.extend(t.clone()); }
            if let Some(t) = callouts::drawing(d, vid).as_object() { o.extend(t.clone()); }
            if let Some(t) = structural::drawing(d, vid).as_object() { o.extend(t.clone()); }
            if let Some(c) = stairs::drawing(d, vid).as_object() { o.extend(c.clone()); }
            if let Some(c) = railings::drawing(d, vid).as_object() { o.extend(c.clone()); }
            if let Some(c) = ramps::drawing(d, vid).as_object() { o.extend(c.clone()); }
            if let Some(a) = areas::drawing(d, vid).as_object() { o.extend(a.clone()); }
            if let Some(c) = colorfill::drawing(d, vid).as_object() { o.extend(c.clone()); }
            o.extend(detail_json(d, vid, &settings));
            if let Some(revisions)=revisions::drawing(d,vid).as_object(){o.extend(revisions.clone());}
            if let Some(tags) = self.tag_drawing(vid).as_object() { o.extend(tags.clone()); } o.insert("symbols".into(), symbols_json(d, vid)); o.insert("images".into(), images_json(d, vid));
            if let Some(f) = foundations::plan_drawing(d, vid, settings.overrides.model.get("Structural Foundations").is_none_or(|o| o.visible)).as_object() { o.extend(f.clone()); }
            if let Some(m) = foundations::model_text_drawing(d, vid, settings.overrides.model.get("Generic Models").is_none_or(|o| o.visible)).as_object() { o.extend(m.clone()); }
            o.insert("ref_planes".into(), json!(d.ref_planes_in(vid).iter().filter(|_| settings.overrides.annotation.get("Reference Planes").is_none_or(|o| o.visible)).map(|(id, r)| json!({ "id": id, "a": [r.a.x, r.a.y], "b": [r.b.x, r.b.y], "name": r.name, "pinned": r.pinned })).collect::<Vec<_>>()));
        }
        Ok(out)
    }

    /// What the plan canvas draws for a drafting view: the same shape as a plan with no model in it, its own detail
    /// lines, regions, text notes, revision clouds and tags.
    fn drafting_json(&self, vid: Id) -> Value {
        let d = &self.doc;
        let Some(view) = d.view(vid) else { return json!({}) };
        let settings = d.effective_settings(vid).unwrap_or_default();
        let mut out = json!({
            "drafting": true,
            "view": {
                "id": vid, "name": view.name, "level_id": null, "scale": settings.scale, "detail_level": settings.detail_level,
                "wall_join_display": settings.wall_join_display, "display_model": settings.display_model, "drafting": true,
            },
            "north_turn_deg": 0.0,
            "range": { "top": 0.0, "cut": 0.0, "bottom": 0.0, "depth": 0.0 },
            "crop": { "enabled": false, "visible": false, "region": null, "annotation": false, "annotation_offset": [10.0, 10.0, 10.0, 10.0] },
            "display": { "isolated": false, "reveal": false, "revealed": [], "temporary": false },
            "walls": [], "curtains": [], "floors": [], "roofs": [], "roof_sweeps": [], "inserts": [], "markers": [], "marker_family": null, "site_points": null,
            "sections": [], "section_family": null, "section_tail_family": null, "grids": [], "dimensions": [], "spots": [], "wall_groups": [],
            "cad_imports": [], "ceilings": [], "soffits": [], "shafts": [], "scope_boxes": [], "matchlines": [], "view_references": [], "color_fills": [], "color_legends": [], "color_location": "background", "contour_labels": [],
            "property_lines": [], "railings": [], "ramps": [], "room_separators": [], "room_tags": [], "rooms": [], "stairs": [],
            "structure": [], "toposolids": [], "traffic": [], "element_tags": [], "revision_clouds": [], "revision_tags": [],
            "line_patterns": graphics::line_pattern_defs(d), "fill_patterns": graphics::fill_pattern_defs(d),
        });
        if let Some(o) = out.as_object_mut() {
            o.extend(detail_json(d, vid, &settings));
            if let Some(r) = revisions::drawing(d, vid).as_object() { o.extend(r.clone()); }
            o.insert("symbols".into(), symbols_json(d, vid)); o.insert("images".into(), images_json(d, vid));
            // a legend's components join the detail drawing (so they print and export the same), with their outlines
            // for picking
            if view.view_kind == openarch_model::view::ViewKind::Legend {
                let (paths, boxes) = d.legend_paths(vid, settings.scale as f64, settings.detail_level);
                if let Some(det) = o.get_mut("detail") {
                    if let Some(f) = det["fills"].as_array_mut() { f.extend(paths.fills.iter().map(|x| serde_json::to_value(x).unwrap_or_default())); }
                    if let Some(st) = det["strokes"].as_array_mut() { st.extend(paths.strokes.iter().map(|x| serde_json::to_value(x).unwrap_or_default())); }
                }
                o.insert("legend".into(), json!(true));
                o.insert("legend_components".into(), json!(boxes.iter().map(|(id, ring)| json!({
                    "id": id, "ring": ring.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(), "pinned": d.is_pinned(*id),
                    "label": d.legend_component(*id).map(|c| d.legend_type_label(c.type_id)),
                })).collect::<Vec<_>>()));
            }
        }
        out
    }

    /// Display meshes for the 3D view (metres). A view id applies that view's
    /// category visibility and hidden elements.
    fn scene(&self, p: &Value) -> Value {
        let d = &self.doc;
        let view = p
            .get("view_id")
            .and_then(|v| v.as_u64())
            .or_else(|| d.views().iter().find(|(_, v)| v.view_kind == ViewKind::ThreeD).map(|(id, _)| *id));
        let settings = view.and_then(|v| d.effective_settings(v));
        let _drawing = view.map(|v| d.drawing(v));
        let mut hidden = view.and_then(|v| d.view(v)).map(|v| v.hidden_elements.clone()).unwrap_or_default();
        // what the view's filters hide is hidden here too; their colours and transparency are applied below
        if let Some(v) = view { hidden.extend(d.filter_hidden(v)); }
        let shown = |cat: &str| settings.as_ref().map_or(true, |s| s.overrides.model.get(cat).map_or(true, |o| o.visible));
        // stairs and railings follow the view's detail level
        let detail = settings.as_ref().map_or_else(Default::default, |s| s.detail_level);
        let mut meshes = vec![];
        let outlines = d.wall_outlines();
        let layered = d.wall_layer_geometry();
        for (id, e) in d.iter() {
            if hidden.contains(&id) {
                continue;
            }
            // a curtain wall: each panel and mullion, glass see-through
            if let Element::Wall(w) = e {
                if d.curtain_of(w).is_some() {
                    if shown("Walls") {
                        for s in d.curtain_solids(id) {
                            let verts = match &s.face {
                                Some(f) => mesh::face_mesh(w, f),
                                None => mesh::solid_mesh(&s.ring, s.z0, s.z1),
                            };
                            if s.glazed {
                                meshes.push(json!({ "id": id, "kind": "Glass", "verts": verts }));
                            } else {
                                let color = d.material(&s.material).map_or([190, 190, 190], |m| m.graphics.shading_color);
                                meshes.push(json!({ "id": id, "kind": "Wall", "material": s.material, "color": color, "verts": verts }));
                            }
                        }
                    }
                    continue;
                }
            }
            // a stair: one mesh per material it is made of
            if let Element::Stair(s) = e {
                if shown("Stairs") {
                    for (mat, verts) in d.stair_meshes_at(s, detail) {
                        let color = mat.as_deref().and_then(|m| d.material(m)).map_or([196, 190, 180], |m| m.graphics.shading_color);
                        meshes.push(json!({ "id": id, "kind": "Stair", "material": mat, "color": color, "verts": verts }));
                    }
                }
                continue;
            }
            if let Element::Ramp(r) = e {
                if shown("Ramps") {
                    for (mat, verts) in d.ramp_meshes(r) {
                        let color = mat.as_deref().and_then(|m| d.material(m)).map_or([196, 190, 180], |m| m.graphics.shading_color);
                        meshes.push(json!({ "id": id, "kind": "Ramp", "material": mat, "color": color, "verts": verts }));
                    }
                }
                continue;
            }
            if let Element::Railing(r) = e {
                if shown("Railings") {
                    for (mat, verts) in d.railing_meshes_at(r, detail) {
                        let color = mat.as_deref().and_then(|m| d.material(m)).map_or([150, 150, 150], |m| m.graphics.shading_color);
                        meshes.push(json!({ "id": id, "kind": "Railing", "material": mat, "color": color, "verts": verts }));
                    }
                }
                continue;
            }
            if let Element::Toposolid(t) = e {
                if shown("Topography") {
                    // one mesh per layer of the type, in the layer's material
                    for (mat, verts) in mesh::toposolid_layer_meshes(d, t) {
                        let color = mat.as_deref().and_then(|m| d.material(m)).map_or([150, 128, 100], |m| m.graphics.shading_color);
                        meshes.push(json!({ "id": id, "kind": "Toposolid", "material": mat, "color": color, "verts": verts }));
                    }
                }
                continue;
            }
            // floors, roofs and ceilings: one mesh per layer of the type, in the layer's material
            let slab = match e {
                Element::Floor(f) if shown("Floors") => Some(("Floor", mesh::floor_layer_meshes(d, f))),
                Element::Roof(r) if shown("Roofs") => Some(("Roof", mesh::roof_layer_meshes(d, r))),
                Element::Ceiling(c) if shown("Ceilings") => Some(("Ceiling", mesh::ceiling_layer_meshes(d, c))),
                Element::Soffit(s) if shown("Roofs") => Some(("Roof", mesh::soffit_layer_meshes(d, s))),
                Element::Floor(_) | Element::Roof(_) | Element::Ceiling(_) | Element::Soffit(_) => continue,
                _ => None,
            };
            if let Some((kind, parts)) = slab {
                for (mat, verts) in parts {
                    match mat.as_deref().and_then(|n| d.material(n)) {
                        Some(m) => meshes.push(json!({ "id": id, "kind": kind, "material": m.name, "color": m.graphics.shading_color, "verts": verts })),
                        None => meshes.push(json!({ "id": id, "kind": kind, "verts": verts })),
                    }
                }
                continue;
            }
            // fascias and gutters, in their type's material
            if let Element::RoofSweep(_) = e {
                if shown("Roofs") {
                    for pc in d.roof_sweep_pieces(id) {
                        let verts = openarch_model::wallsweep::sweep_mesh(&pc);
                        match pc.material.as_deref().and_then(|n| d.material(n)) {
                            Some(m) => meshes.push(json!({ "id": id, "kind": "Roof", "material": m.name, "color": m.graphics.shading_color, "verts": verts })),
                            None => meshes.push(json!({ "id": id, "kind": "Roof", "verts": verts })),
                        }
                    }
                }
                continue;
            }
            // wall sweeps and their materials, as solids along the wall's faces
            if let Element::Wall(_) = e {
                if shown("Walls") {
                    // a reveal is a groove cut out of the layers, not a solid
                    for pc in d.wall_sweep_pieces(id, outlines.get(&id)).into_iter().filter(|pc| pc.kind == openarch_model::wallsweep::SweepKind::Sweep) {
                        let verts = openarch_model::wallsweep::sweep_mesh(&pc);
                        if verts.is_empty() {
                            continue;
                        }
                        match pc.material.as_deref().and_then(|n| d.material(n)) {
                            Some(m) => meshes.push(json!({ "id": id, "kind": "Wall", "material": m.name, "color": m.graphics.shading_color, "verts": verts })),
                            None => meshes.push(json!({ "id": id, "kind": "Wall", "verts": verts })),
                        }
                    }
                }
            }
            if let (Element::Wall(w), Some(wl)) = (e, layered.get(&id)) {
                // layered walls draw one mesh per layer in the material's shading colour
                if shown("Walls") {
                    let parts = mesh::wall_layer_meshes(d, id, w, wl);
                    if !parts.is_empty() {
                        // a curved wall's frame for its patterns and textures (m, radians): see mesh::arc_frame
                        let arc = mesh::arc_frame(w).map(|(c, mid)| json!([c.x / 1000.0, c.y / 1000.0, mid]));
                        for p in parts {
                            let mut j = json!({ "id": id, "kind": "Wall", "material": p.material, "color": p.color, "verts": p.verts });
                            if let Some(a) = &arc {
                                j["arc"] = a.clone();
                            }
                            meshes.push(j);
                        }
                        continue;
                    }
                }
            }
            let (kind, verts) = match e {
                Element::Wall(w) if shown("Walls") => ("Wall", outlines.get(&id).and_then(|o| mesh::wall_mesh(d, w, o, &d.wall_openings(id)))),
                Element::FamilyInstance(inst) => {
                    let Some((cat, frame, glass)) = mesh::instance_meshes(d, id) else { continue };
                    if !shown(cat.label()) {
                        continue;
                    }
                    let _ = inst;
                    if !glass.is_empty() {
                        meshes.push(json!({ "id": id, "kind": "Glass", "verts": glass }));
                    }
                    let kind = match cat {
                        FamilyCategory::Doors => "Door",
                        FamilyCategory::Windows => "Window",
                        _ => "Component",
                    };
                    (kind, Some(frame))
                }
                _ => continue,
            };
            if let Some(v) = verts {
                meshes.push(json!({ "id": id, "kind": kind, "verts": v }));
            }
        }
        // line markings, parking rows and kerbs on the ground
        meshes.extend(traffic::meshes(d, &shown, &hidden));
        meshes.extend(structural::meshes(d, &shown, &hidden));
        // a material's transparency shows through
        for m in meshes.iter_mut() {
            if let Some(t) = m["material"].as_str().and_then(|n| d.material(n)).map(|x| x.graphics.shading_transparency).filter(|t| *t > 0) {
                m["transparency"] = json!(t);
            }
        }
        // an element's overrides in this view (Override by Element, and the view's filters): its surface colour,
        // transparency and halftone; first its phase status's material where the phase filter overrides it
        if let Some(v) = view.and_then(|v| d.view(v)) {
            for m in meshes.iter_mut() {
                let Some(id) = m["id"].as_u64() else { continue };
                if m["kind"] == "Glass" { continue; }
                let Some(name) = d.phase_material(v, id) else { continue };
                let Some(mat) = d.material(&name) else { continue };
                m["material"] = json!(name);
                m["color"] = json!(mat.graphics.shading_color);
                if mat.graphics.shading_transparency > 0 { m["transparency"] = json!(mat.graphics.shading_transparency); } else if let Some(o) = m.as_object_mut() { o.remove("transparency"); }
            }
            for m in meshes.iter_mut() {
                let Some(id) = m["id"].as_u64() else { continue };
                let Some(o) = d.graphics_of(v, &id) else { continue };
                if let Some(c) = o.surface_foreground.color.filter(|_| o.surface_foreground.visible) { m["color"] = json!(c); }
                if o.transparency > 0 { m["transparency"] = json!(o.transparency); }
                if o.halftone {
                    let c: Vec<u64> = m["color"].as_array().map(|a| a.iter().filter_map(|x| x.as_u64()).collect()).unwrap_or_else(|| vec![190, 190, 190]);
                    m["color"] = json!(c.iter().map(|x| (x + 255) / 2).collect::<Vec<_>>());
                }
            }
        }
        // the section box: everything cut back to it, the cut faces closed over
        let section_box = view.and_then(|v| d.view(v)).map(|v| v.section_box.clone()).filter(|b| b.enabled && b.has_extent());
        if let Some(b) = &section_box {
            meshes = meshes
                .into_iter()
                .filter_map(|mut m| {
                    let verts: Vec<f32> = serde_json::from_value(m["verts"].take()).ok()?;
                    let cut = openarch_model::sectionbox::clip_mesh(&verts, b);
                    if cut.is_empty() {
                        return None;
                    }
                    m["verts"] = json!(cut);
                    Some(m)
                })
                .collect();
        }
        // surface patterns, which Hidden Line, Shaded and Consistent Colours draw on the faces: from the element's
        // material, its category's Object Style and the view's overrides, as elevations resolve them. Model patterns
        // in model mm on the face; drafting patterns in paper mm, which the view lays square to the screen
        let mut patterns = serde_json::Map::new();
        if let (Some(s), Some(vw)) = (settings.as_ref(), view.and_then(|v| d.view(v))) {
            let rgb = |h: &str| -> Option<[u8; 3]> {
                let h = h.trim_start_matches('#');
                (h.len() == 6).then(|| [0, 2, 4].map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0)))
            };
            for m in meshes.iter_mut() {
                let Some(id) = m["id"].as_u64() else { continue };
                let cat = match m["kind"].as_str().unwrap_or("") {
                    "Wall" => "Walls", "Floor" => "Floors", "Roof" => "Roofs", "Ceiling" => "Ceilings", "Stair" => "Stairs", "Ramp" => "Ramps",
                    "Railing" => "Railings", "Toposolid" => "Topography", "Door" => "Doors", "Window" => "Windows", "Component" => "Generic Models",
                    "Beam" => "Structural Framing", "StructuralColumn" => "Structural Columns", "WallFoundation" | "IsolatedFooting" | "SlabEdge" => "Structural Foundations",
                    "ModelText" => "Generic Models", "Kerb" | "KerbRamp" => "Hardscape",
                    _ => continue,
                };
                let hint = m["material"].as_str().and_then(|n| d.material(n)).map(graphics::Hint::from_material).unwrap_or_default();
                let eo = d.graphics_of(vw, &id);
                let Some(st) = graphics::style_for(d, s, cat, None, eo.as_ref(), "projection", &hint) else { continue };
                let f = &st["fill"];
                let fg = f["pattern"].as_str().filter(|_| f["visible"].as_bool() == Some(true)).and_then(|n| d.fill_pattern(n));
                let bg = f["background"].as_str().and_then(rgb);
                if fg.is_none() && bg.is_none() { continue; }
                if let Some(fp) = fg {
                    if !patterns.contains_key(&fp.name) {
                        patterns.insert(fp.name.clone(), json!({ "solid": fp.solid, "drafting": fp.pattern_type != openarch_model::styles::PatternKind::Model,
                            "lines": fp.lines.iter().map(|l| json!({ "angle": l.angle_deg, "origin": l.origin, "shift": l.shift, "spacing": l.spacing, "dashes": l.dashes })).collect::<Vec<_>>() }));
                    }
                }
                m["surface"] = json!({ "pattern": fg.map(|p| p.name.clone()), "color": f["color"].as_str().and_then(rgb), "background": bg });
            }
        }
        // the materials with maps the meshes use, keyed by what they draw (the view fetches material_textures once per key)
        let mut appearances = serde_json::Map::new();
        for m in &meshes {
            if let Some(mat) = m["material"].as_str().and_then(|n| d.material(n)) {
                if mat.appearance.textured() && !appearances.contains_key(&mat.name) {
                    appearances.insert(mat.name.clone(), json!(materials::appearance_key(mat)));
                }
            }
        }
        json!({ "revision": d.revision(), "meshes": meshes, "appearances": appearances,
            // the box's corners (mm), for the view to draw it and its grips
            "section_box": section_box.as_ref().map(|b| json!({ "corners": b.corners(), "min": b.min, "max": b.max, "rotation_deg": b.rotation_deg })),
            // a camera view's far clip, metres from the eye
            "far_clip": view.and_then(|v| d.view(v)).and_then(|v| v.camera.as_ref()).filter(|c| c.far_clip_active).map(|c| c.far_clip_mm / 1000.0), "patterns": patterns, "cad_imports": cad::scene(d, view, shown("Imported Drawings")),
            "model_lines": if shown("Lines") { d.model_lines_3d(|i| hidden.contains(&i)).into_iter().map(|(id, c, pts)| json!({ "id": id, "color": c, "pts": pts })).collect::<Vec<_>>() } else { vec![] }, "visual_style": settings.as_ref().map(|s| s.visual_style),
            // the Graphic Display Options the 3D view draws (shadows and the sun come with `sun`)
            "graphics": settings.as_ref().map(|s| json!({ "showEdges": s.graphic_display.show_edges, "silhouettes": s.graphic_display.silhouettes, "transparency": s.graphic_display.transparency, "background": s.graphic_display.background,
                "sketchy": s.graphic_display.sketchy_lines.then(|| json!({ "jitter": s.graphic_display.sketchy_jitter, "extension": s.graphic_display.sketchy_extension })) })) })
    }

    /// A member of a group (at any depth) outside Edit Group: only the values that vary by group instance
    /// (Comments, Mark) can change; the rest belong to the group type.
    fn lock_group_member(&self, id: Id, v: &mut Value) {
        let mut chain = vec![];
        let mut at = id;
        while let Some(g) = self.doc.group_of(at) {
            chain.push(g);
            at = g;
        }
        if chain.is_empty() || self.group_editing.is_some_and(|e| chain.contains(&e)) {
            return;
        }
        v["group_locked"] = json!(true);
        for g in v["groups"].as_array_mut().into_iter().flatten() {
            for r in g["rows"].as_array_mut().into_iter().flatten() {
                if !matches!(r["path"].as_str(), Some("comments") | Some("mark")) && r["kind"] != "ro" {
                    r["locked"] = json!(true);
                    r["lock_reason"] = json!("Set by the group: edit the group to change it. Comments and Mark vary by group instance.");
                }
            }
        }
    }

    fn describe(&self, id: Id) -> Res {
        let mut props = self.describe_base(id)?;
        if matches!(self.doc.get(id),Some(Element::FamilyInstance(_))){props["groups"].as_array_mut().unwrap().push(json!({"name":"Room","rows":self.component_room_fields(id)}));}
        self.add_phase_properties(&[id], &mut props);
        self.add_option_properties(&[id], &mut props);
        self.add_key_properties(&[id], &mut props);
        Ok(props)
    }

    fn describe_base(&self, id: Id) -> Res {
        let d = &self.doc;
        if id == SITE_BASE_ID {
            return props::site_point_props(d, openarch_model::site::SitePoint::Base);
        }
        if id == SITE_SURVEY_ID {
            return props::site_point_props(d, openarch_model::site::SitePoint::Survey);
        }
        if openarch_model::curtain::part_of(id).is_some() {
            return props::curtain_part_props(d, id);
        }
        match d.get(id).ok_or("no such element")? {
            Element::Revision(_)|Element::RevisionCloud(_)|Element::RevisionTag(_)=>self.revision_properties(id),
            Element::Room(r) => Ok(rooms::room_properties(d,id,r)),
            Element::RoomTag(t) => Ok(self.room_tag_props(id,t)),
            Element::ElementTag(t) => Ok(self.tag_props(id, t)),
            Element::Ceiling(c) => Ok(self.ceiling_props(id, c)),
            Element::Soffit(s) => Ok(self.soffit_props(id, s)),
            Element::Shaft(s) => Ok(self.shaft_props(id, s)),
            Element::ScopeBox(b) => Ok(self.scope_box_props(id, b)),
            Element::Matchline(m) => Ok(self.matchline_props(id, m)),
            Element::ViewReference(r) => Ok(self.view_reference_props(id, r)),
            Element::Toposolid(t) => Ok(self.toposolid_props(id, t)),
            Element::ContourLabel(l) => Ok(self.contour_label_props(id, l)),
            Element::PropertyLine(pl) => Ok(self.property_line_props(id, pl)),
            Element::PropertyLineTag(t) => Ok(json!({ "id": id, "kind": "PropertyLineTag", "category": "Site", "title": "Property Line Tag", "groups": [
                { "name": "Text", "rows": [
                    { "label": "Labels", "kind": "ro", "value": t.segment.map_or("All segments".to_string(), |k| format!("Segment {}", k + 1)) },
                    { "label": "Property Line", "kind": "ro", "value": self.doc.property_line(t.line).map_or(String::new(), |pl| if pl.name.is_empty() { format!("{}", t.line) } else { pl.name.clone() }) },
                ] },
            ] })),
            Element::CadImport(c) => Ok(self.cad_props(id, c)),
            e @ (Element::LineMarking(_) | Element::ParkingRow(_) | Element::Kerb(_) | Element::KerbRamp(_)) => self.traffic_props(id, e).ok_or_else(|| "no properties".to_string()),
            e @ (Element::StructuralColumn(_) | Element::Beam(_)) => self.structural_props(id, e).ok_or_else(|| "no properties".to_string()),
            e @ (Element::BeamSystem(_) | Element::Truss(_)) => self.framing_props(id, e).ok_or_else(|| "no properties".to_string()),
            Element::StructuralType(t) => Ok(self.structural_type_props(id, t)),
            Element::Stair(s) => Ok(self.stair_props(id, s)),
            Element::Railing(r) => Ok(self.railing_props(id, r)),
            Element::Ramp(r) => Ok(self.ramp_props(id, r)),
            Element::Area(a) => Ok(self.area_props(id, a)),
            Element::AreaTag(t) => Ok(self.area_tag_props(id, t)),
            Element::ColorFillLegend(l) => Ok(self.color_legend_props(id, l)),
            Element::AreaBoundary(b) => Ok(self.area_boundary_props(id, b)),
            Element::RoomSeparation(_) => Ok(json!({"id":id,"kind":"RoomSeparation","title":"Room Separation","type_label":"Room Separation","groups":[],"target":{"method":"patch_room_separation","id":id}})),
            // a member of a stacked wall shows the stacked wall
            Element::Wall(w) => match w.stack.and_then(|s| d.stacked_wall(s.parent).map(|x| (s.parent, x))) {
                Some((p, s)) => Ok(stackwalls::props(d, p, s, id)),
                None => Ok(props::wall_props(d, id, w)),
            },
            Element::StackedWall(s) => Ok(stackwalls::props(d, id, s, id)),
            Element::Floor(f) => Ok(props::floor_props(d, id, f)),
            Element::Roof(r) => Ok(props::roof_props(d, id, r)),
            Element::View(v) => Ok(props::view_props(d, id, v)),
            Element::FamilyInstance(i) => props::instance_props(d, id, i),
            Element::Level(l) => Ok(props::level_props(d, id, l)),
            Element::ElevationMarker(m) => Ok(props::marker_props(d, id, m)),
            Element::Section(s) => Ok(props::section_props(d, id, s)),
            Element::Callout(c) => Ok(callouts::props(d, id, c)),
            Element::RoofSweep(x) => Ok(roofsweeps::props(d, id, x)),
            Element::Grid(g) => Ok(props::grid_props(d, id, g)),
            Element::Dimension(x) => Ok(props::dimension_props(d, id, x)),
            Element::Spot(x) => Ok(props::spot_props(d, id, x)),
            Element::DetailLine(l) => Ok(props::detail_line_props(d, id, l)),
            Element::ModelLine(l) => Ok(props::model_line_props(d, id, l)),
            Element::WallFoundation(f) => Ok(foundations::foundation_props(d, id, f)),
            Element::WallFoundationType(t) => Ok(foundations::foundation_type_props(d, id, t)),
            Element::IsolatedFooting(f) => Ok(foundations::isolated_props(d, id, f)),
            Element::IsolatedFootingType(t) => Ok(foundations::isolated_type_props(d, id, t)),
            Element::SlabEdge(s) => Ok(foundations::slab_edge_props(d, id, s)),
            Element::ModelText(t) => Ok(foundations::model_text_props(d, id, t)),
            Element::SlabEdgeType(t) => Ok(foundations::slab_edge_type_props(d, id, t)),
            Element::RefPlane(r) => Ok(json!({
                "id": id, "kind": "RefPlane", "title": "Reference Planes (1)", "type_label": "Reference Plane",
                "target": { "method": "patch_ref_plane", "id": id },
                "groups": [
                    props::group("Identity Data", vec![props::text("Name", "name", &r.name)]),
                    props::group("Constraints", vec![props::boolean("Pinned", "pinned", r.pinned, true)]),
                    props::group("Dimensions", vec![props::ro("Length", format!("{:.0}", (r.b.x - r.a.x).hypot(r.b.y - r.a.y)))]),
                ],
            })),
            Element::LegendComponent(c) => Ok(props::legend_component_props(d, id, c)),
            Element::AnnotationSymbol(s) => Ok(props::symbol_props(d, id, s)),
            Element::ImageItem(i) => Ok(json!({
                "id": id, "kind": "Image", "title": "Raster Image", "type_label": "Raster Image",
                "target": { "method": "patch_image", "id": id },
                "groups": [
                    props::group("Dimensions", vec![props::num("Width", "width_mm", (i.width_mm * 10.0).round() / 10.0, !i.pinned), props::ro("Height", format!("{:.1}", i.height_mm())), props::ro("Pixels", format!("{} x {}", i.px[0], i.px[1]))]),
                    props::group("Identity Data", vec![props::ro("File", i.name.clone())]),
                    props::group("Constraints", vec![props::boolean("Pinned", "pinned", i.pinned, true)]),
                ],
            })),
            Element::DetailRegion(r) => Ok(props::detail_region_props(d, id, r)),
            Element::TextNote(t) => Ok(props::text_note_props(d, id, t)),
            Element::GroupInstance(g) => Ok(props::group_props(d, id, g)),
            Element::Sheet(s) => Ok(props::sheet_props(d, id, s)),
            Element::Viewport(v) => Ok(props::viewport_props(d, id, v)),
            Element::SheetCollection(c) => Ok(props::sheet_collection_props(id, c)),
            Element::SheetSchedule(s) => Ok(props::sheet_schedule_props(d, id, s)),
            _ => Err("nothing to show".into()),
        }
    }

    /// Type properties of a family type (the Edit Type dialog).
    fn describe_type(&self, id: Id) -> Res {
        let t = self.doc.family_type(id).ok_or("not a family type")?;
        props::type_props(&self.doc, id, t)
    }

    /// Type Properties of any type, with the commands that change, duplicate and rename it, so one
    /// dialog serves family, system, grid and level types.
    fn describe_any_type(&self, id: Id) -> Res {
        let d = &self.doc;
        let mut v = match d.get(id).ok_or("no such type")? {
            Element::FamilyType(t) => {
                let mut v = props::type_props(d, id, t)?;
                v["patch"] = json!("patch_family_type");
                v["duplicate"] = json!("duplicate_family_type");
                v["family_id"] = json!(t.family);
                v
            }
            Element::WallType(_) | Element::FloorType(_) | Element::RoofType(_) | Element::CeilingType(_) | Element::ToposolidType(_) | Element::SoffitType(_) => props::sys_type_props(d, id)?,
            Element::WallFoundationType(t) => foundations::foundation_type_props(d, id, t),
            Element::RoofSweepType(t) => roofsweeps::type_props(d, id, t),
            Element::StackedWallType(t) => stackwalls::type_props(d, id, t),
            Element::IsolatedFootingType(t) => foundations::isolated_type_props(d, id, t),
            Element::SlabEdgeType(t) => foundations::slab_edge_type_props(d, id, t),
            Element::StructuralType(t) => {
                let mut v = self.structural_type_props(id, t);
                v["patch"] = json!("patch_structural");
                v["duplicate"] = json!("duplicate_structural_type");
                v
            }
            Element::RampType(t) => {
                let mut v = ramps::ramp_type_props(d, id, t);
                v["family"] = json!("Ramp");
                v["patch"] = json!("patch_ramp_type");
                v["duplicate"] = json!("duplicate_ramp_type");
                v
            }
            Element::RailingType(t) => {
                let mut v = railings::railing_type_props(d, id, t);
                v["family"] = json!("Railing");
                v["patch"] = json!("patch_railing_type");
                v["duplicate"] = json!("duplicate_railing_type");
                v
            }
            Element::StairType(t) => {
                let mut v = stairs::stair_type_props(d, id, t);
                v["family"] = json!("Stair");
                v["patch"] = json!("patch_stair_type");
                v["duplicate"] = json!("duplicate_stair_type");
                v
            }
            Element::GridType(t) => {
                let mut v = props::grid_type_props(d, id, t);
                v["family"] = json!("Grid");
                v["patch"] = json!("patch_grid_type");
                v["duplicate"] = json!("duplicate_grid_type");
                v
            }
            Element::SpotType(t) => {
                let mut v = props::spot_type_props(d, id, t);
                v["patch"] = json!("patch_spot_type");
                v["duplicate"] = json!("duplicate_spot_type");
                v
            }
            Element::DimensionType(t) => {
                let mut v = props::dimension_type_props(d, id, t);
                v["family"] = json!("Linear Dimension Style");
                v["patch"] = json!("patch_dimension_type");
                v["duplicate"] = json!("duplicate_dimension_type");
                v
            }
            Element::TextNoteType(t) => {
                let mut v = props::text_type_props(d, id, t);
                v["family"] = json!("Text");
                v["patch"] = json!("patch_text_note_type");
                v["duplicate"] = json!("duplicate_text_note_type");
                v
            }
            Element::FilledRegionType(t) => {
                let mut v = props::filled_region_type_props(d, id, t);
                v["family"] = json!("Filled region");
                v["patch"] = json!("patch_filled_region_type");
                v["duplicate"] = json!("duplicate_filled_region_type");
                v
            }
            Element::ViewType(t) => {
                // a view type is its name: views of it are grouped in the Project Browser
                let label = serde_json::to_value(t.view_kind).ok().and_then(|k| k.as_str().map(str::to_string)).unwrap_or_default();
                json!({
                    "id": id, "kind": "ViewType", "title": t.name, "name": t.name,
                    "family": match label.as_str() { "floor_plan" => "Floor Plan", "ceiling_plan" => "Ceiling Plan", "three_d" => "3D View", "elevation" => "Elevation", "section" => "Section", _ => "View" },
                    "siblings": d.view_types().iter().filter(|(_, x)| x.view_kind == t.view_kind).map(|(i, x)| json!({ "id": i, "name": x.name })).collect::<Vec<_>>(),
                    "patch": "patch_view_type", "duplicate": "duplicate_view_type",
                    "marker_type": t.marker_type,
                    "groups": props::view_type_marker_groups(d, t),
                })
            }
            Element::ViewMarkerType(t) => props::view_marker_type_props(d, id, t),
            Element::LevelType(t) => {
                let mut v = props::level_type_props(d, id, t);
                v["family"] = json!("Level");
                v["patch"] = json!("patch_level_type");
                v["duplicate"] = json!("duplicate_level_type");
                v
            }
            _ => return Err("not a type".into()),
        };
        if v.get("name").map_or(true, |n| n.is_null()) {
            v["name"] = v["title"].clone();
        }
        Ok(v)
    }

    /// What Edit Assembly shows for a layer list that is not stored yet: the check OK will make,
    /// the thermal values, and for walls a plan sample (both ends free, an opening in the middle)
    /// with the layers wrapped as the wrapping settings say.
    fn assembly_info(&self, p: &Value) -> Res {
        use openarch_model::element::{default_coarse_fill, Layer, TypeInfo, WallFunction, WallType, Wrap};
        use openarch_model::systypes::{assembly_values, check_assembly, SysKind};
        let kind: SysKind = serde_json::from_value(p.get("kind").cloned().ok_or("missing kind")?).map_err(|e| format!("bad kind: {e}"))?;
        let layers: Vec<Layer> = serde_json::from_value(p.get("layers").cloned().ok_or("missing layers")?).map_err(|e| format!("bad layers: {e}"))?;
        let error = check_assembly(&self.doc, kind, &layers).err();
        let values = assembly_values(&self.doc, &layers);
        let mut plan = Value::Null;
        if kind == SysKind::Wall && error.is_none() {
            let wrap = |k: &str| -> Result<Wrap, String> { serde_json::from_value(p.get(k).cloned().unwrap_or(json!("none"))).map_err(|e| format!("bad {k}: {e}")) };
            let t = WallType {
                curtain: None,
                name: String::new(),
                layers: layers.clone(),
                wrap_ends: wrap("wrap_ends")?,
                wrap_inserts: wrap("wrap_inserts")?,
                coarse_fill: default_coarse_fill(),
                function: WallFunction::default(),
                info: TypeInfo::default(),
                sample_height_mm: 6000.0,
                sweeps: vec![],
            };
            let (len, opening) = (1800.0, (600.0, 1200.0));
            let pt = |q: &Point| [q.x, q.y];
            let geo = openarch_model::layers::sample_plan_layers(&t, len, Some(opening));
            plan = json!({
                "length": len, "opening": [opening.0, opening.1], "extents": t.extents(LocationLine::WallCentreline),
                "layers": geo.iter().map(|g| json!({
                    "material": g.material, "is_void": g.is_void, "core": g.core, "function": g.function,
                    "shapes": g.shapes.iter().map(|sh| sh.iter().map(|r| r.iter().map(pt).collect::<Vec<_>>()).collect::<Vec<_>>()).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            });
        }
        Ok(json!({ "error": error, "values": values, "plan": plan }))
    }

    /// Wall and floor quantities as schedules, with rate columns and totals
    /// calculated by the parameter engine.
    fn schedule(&self, wall_rate: f64, floor_rate: f64) -> Value {
        let d = &self.doc;
        let mut walls = vec![];
        let mut floors = vec![];
        for (id, e) in d.iter() {
            match e {
                Element::Wall(w) => {
                    let (z0, z1) = d.wall_extent(w);
                    let len = Document::wall_length_mm(w) / 1000.0;
                    let h = (z1 - z0) / 1000.0;
                    let mut f = std::collections::BTreeMap::new();
                    f.insert("Type".to_string(), PValue::Text(d.wall_type(w.wall_type).map_or("?".into(), |t| t.name.clone())));
                    f.insert("Level".to_string(), PValue::Text(d.level(w.base_level).map_or("?".into(), |l| l.name.clone())));
                    f.insert("Length".to_string(), PValue::Num((len * 100.0).round() / 100.0));
                    f.insert("Height".to_string(), PValue::Num((h * 100.0).round() / 100.0));
                    // net of the doors and windows cut in the wall; an edited profile's own area
                    let net = d.wall_profile_area(id, w).map_or(len * h - d.wall_opening_area(id) / 1e6, |a| a / 1e6);
                    f.insert("Area".to_string(), PValue::Num((net * 100.0).round() / 100.0));
                    walls.push(Row { id: id.to_string(), fields: f });
                }
                Element::Floor(fl) => {
                    let mut f = std::collections::BTreeMap::new();
                    f.insert("Type".to_string(), PValue::Text(d.floor_type(fl.floor_type).map_or("?".into(), |t| t.name.clone())));
                    f.insert("Level".to_string(), PValue::Text(d.level(fl.level).map_or("?".into(), |l| l.name.clone())));
                    let a = d.floor_top_area(fl) / 1e6;
                    f.insert("Area".to_string(), PValue::Num((a * 100.0).round() / 100.0));
                    floors.push(Row { id: id.to_string(), fields: f });
                }
                _ => {}
            }
        }
        let field = |n: &str| Column { name: n.into(), kind: ColumnKind::Field };
        let mut p = Project::new();
        p.set_value("Wall Rate", PValue::Num(wall_rate));
        p.set_value("Floor Rate", PValue::Num(floor_rate));
        p.set_formula("Total Cost", "round([Walls.Cost.Sum] + [Floors.Cost.Sum], 2)");
        p.add_schedule(Schedule {
            name: "Walls".into(),
            columns: vec![
                field("Type"),
                field("Level"),
                field("Length"),
                field("Height"),
                field("Area"),
                Column { name: "Cost".into(), kind: ColumnKind::Calculated("round([Area] * [Wall Rate], 2)".into()) },
            ],
            rows: walls,
        });
        p.add_schedule(Schedule {
            name: "Floors".into(),
            columns: vec![
                field("Type"),
                field("Level"),
                field("Area"),
                Column { name: "Cost".into(), kind: ColumnKind::Calculated("round([Area] * [Floor Rate], 2)".into()) },
            ],
            rows: floors,
        });
        let ev = p.evaluate();
        let show = |r: Option<&Result<PValue, openarch_params::EvalError>>| match r {
            Some(Ok(v)) => v.to_string(),
            Some(Err(e)) => format!("#{e}"),
            None => String::new(),
        };
        let table = |name: &str| {
            let s = p.schedules.iter().find(|s| s.name == name).unwrap();
            json!({
                "name": name,
                "columns": s.columns.iter().map(|c| c.name.clone()).collect::<Vec<_>>(),
                "calculated": s.columns.iter().map(|c| matches!(c.kind, ColumnKind::Calculated(_))).collect::<Vec<_>>(),
                "rows": (0..s.rows.len()).map(|r| (0..s.columns.len()).map(|c| show(ev.cell(name, r, c))).collect::<Vec<_>>()).collect::<Vec<_>>(),
                "totals": s.columns.iter().map(|c| if c.name == "Area" || c.name == "Cost" { show(ev.sum(name, &c.name)) } else { String::new() }).collect::<Vec<_>>(),
            })
        };
        // door and window schedules: one row per instance
        let inserts = |cat: FamilyCategory| {
            let mut rows: Vec<Vec<String>> = vec![];
            for (id, i) in d.instances() {
                let Some((fam, t)) = d.instance_family(i) else { continue };
                if fam.category != cat {
                    continue;
                }
                let (w, h, sill) = d.instance_opening_size(i);
                rows.push(vec![
                    i.mark.clone(),
                    format!("{}: {}", fam.name, t.name),
                    d.level(i.level).map_or("?".into(), |l| l.name.clone()),
                    format!("{w:.0}"),
                    format!("{h:.0}"),
                    format!("{sill:.0}"),
                    d.type_param(t, "Fire Rating").map(|v| v.display()).unwrap_or_default(),
                    id.to_string(),
                ]);
            }
            rows.sort_by(|a, b| a[0].cmp(&b[0]).then(a[1].cmp(&b[1])));
            let count = rows.len();
            json!({
                "name": cat.label(),
                "columns": ["Mark", "Type", "Level", "Width", "Height", "Sill Height", "Fire Rating"],
                "rows": rows.into_iter().map(|mut r| { r.pop(); r }).collect::<Vec<_>>(),
                "count": count,
            })
        };
        // curtain panels and mullions: one row each, the curtain wall by its mark (or id); mullions totalled by type
        let (panels, mullions) = d.curtain_schedule();
        let wall_name = |id: Id| match d.get(id) {
            Some(Element::Wall(w)) if !w.mark.is_empty() => w.mark.clone(),
            _ => id.to_string(),
        };
        let mut runs: std::collections::BTreeMap<String, (usize, f64)> = Default::default();
        for m in &mullions {
            let r = runs.entry(m.name.clone()).or_default();
            r.0 += 1;
            r.1 += m.length;
        }
        let curtain_panels = json!({
            "name": "Curtain Panels",
            "columns": ["Curtain Wall", "Type", "Width", "Height", "Area", "Material", "U-Value"],
            "rows": panels.iter().map(|p| vec![
                wall_name(p.wall), format!("{}: {}", p.family, p.name), format!("{:.0}", p.width), format!("{:.0}", p.height),
                format!("{:.2}", p.area / 1e6), p.material.clone(), p.u_value.map_or(String::new(), |u| format!("{u:.2}")),
            ]).collect::<Vec<_>>(),
            "count": panels.len(),
            "area": format!("{:.2}", panels.iter().map(|p| p.area).sum::<f64>() / 1e6),
        });
        let curtain_mullions = json!({
            "name": "Curtain Wall Mullions",
            "columns": ["Curtain Wall", "Type", "Length", "Material"],
            "rows": mullions.iter().map(|m| vec![wall_name(m.wall), m.name.clone(), format!("{:.0}", m.length), m.material.clone()]).collect::<Vec<_>>(),
            "count": mullions.len(),
            "by_type": runs.iter().map(|(n, (c, l))| json!({ "type": n, "count": c, "length": format!("{:.2}", l / 1000.0) })).collect::<Vec<_>>(),
        });
        json!({
            "walls": table("Walls"), "floors": table("Floors"), "total_cost": show(ev.global("Total Cost")),
            "doors": inserts(FamilyCategory::Doors), "windows": inserts(FamilyCategory::Windows),
            "curtain_panels": curtain_panels, "curtain_mullions": curtain_mullions,
        })
    }
}


/// Standard base64 (RFC 4648, padding optional) to bytes.
fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    let clean: Vec<u8> = s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=').collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.chunks(4) {
        let mut n = 0u32;
        for (i, c) in chunk.iter().enumerate() {
            n |= val(*c)? << (18 - 6 * i);
        }
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&bytes[..chunk.len().saturating_sub(1)]);
    }
    Some(out)
}

// ---- sketch helpers ----------------------------------------------------------------------

/// A curve with what the plan needs to draw and snap to it: its polyline and its snap points.
fn describe_curve(c: &Curve) -> Value {
    let poly = c.tessellate(0.5);
    let mut snaps: Vec<Value> = vec![];
    let mut snap = |p: openarch_model::Point, kind: &str| snaps.push(json!({ "x": p.x, "y": p.y, "kind": kind }));
    if !c.is_closed() {
        snap(c.start(), "endpoint");
        snap(c.end(), "endpoint");
    }
    snap(c.mid(), "midpoint");
    let quadrants = |centre: openarch_model::Point, rx: f64, ry: f64, rot: f64, keep: &dyn Fn(f64) -> bool| -> Vec<openarch_model::Point> {
        (0..4).filter_map(|k| {
            let t = k as f64 * 90.0;
            if !keep(t) { return None; }
            let (s, co) = rot.to_radians().sin_cos();
            let (x, y) = (rx * t.to_radians().cos(), ry * t.to_radians().sin());
            Some(openarch_model::Point::new(centre.x + x * co - y * s, centre.y + x * s + y * co))
        }).collect()
    };
    match c {
        Curve::Circle { centre, radius } => {
            snap(*centre, "center");
            for q in quadrants(*centre, *radius, *radius, 0.0, &|_| true) { snap(q, "quadrant"); }
        }
        Curve::Arc { start, end, centre, ccw } => {
            snap(*centre, "center");
            let r = centre.dist(start);
            let sweep = curve::arc_sweep(*start, *end, *centre, *ccw);
            let a0 = (start.y - centre.y).atan2(start.x - centre.x).to_degrees();
            let inside = |t: f64| { let d = if sweep > 0.0 { (t - a0).rem_euclid(360.0) } else { (a0 - t).rem_euclid(360.0) }; d > 1e-6 && d < sweep.abs().to_degrees() - 1e-6 };
            for q in quadrants(*centre, r, r, 0.0, &inside) { snap(q, "quadrant"); }
        }
        Curve::Ellipse { centre, rx, ry, rotation_deg, t0_deg, t1_deg, .. } => {
            snap(*centre, "center");
            let full = t0_deg.is_none() && t1_deg.is_none();
            for q in quadrants(*centre, *rx, *ry, *rotation_deg, &|_| full) { snap(q, "quadrant"); }
        }
        _ => {}
    }
    json!({ "curve": c, "poly": poly.iter().map(|q| [q.x, q.y]).collect::<Vec<_>>(), "closed": c.is_closed(), "snaps": snaps })
}

fn curves_of(p: &Value, key: &str) -> Result<Vec<Curve>, String> {
    serde_json::from_value(p.get(key).cloned().ok_or_else(|| format!("missing {key}"))?).map_err(|e| format!("bad curves: {e}"))
}

fn roof_edges_of(p: &Value, key: &str) -> Result<Vec<openarch_model::roof::RoofEdge>, String> {
    serde_json::from_value(p.get(key).cloned().ok_or_else(|| format!("missing {key}"))?).map_err(|e| format!("bad roof edges: {e}"))
}

fn curve_of(p: &Value, key: &str) -> Result<Curve, String> {
    serde_json::from_value(p.get(key).cloned().ok_or_else(|| format!("missing {key}"))?).map_err(|e| format!("bad curve: {e}"))
}

fn slope_span(p: &Value) -> Result<(Option<SlopeArrow>, Option<SpanDirection>), String> {
    let slope = match p.get("slope") {
        Some(v) if !v.is_null() => Some(serde_json::from_value(v.clone()).map_err(|e| format!("bad slope arrow: {e}"))?),
        _ => None,
    };
    let span = match p.get("span") {
        Some(v) if !v.is_null() => Some(serde_json::from_value(v.clone()).map_err(|e| format!("bad span direction: {e}"))?),
        _ => None,
    };
    Ok((slope, span))
}

fn pts_of(p: &Value, key: &str) -> Result<Vec<Point>, String> {
    p.get(key).and_then(|v| v.as_array()).ok_or_else(|| format!("missing {key}"))?.iter().map(point_of).collect()
}

/// Preview or commit a draw tool: the curves the picks so far make. An incomplete set of picks
/// gives no curves rather than an error, since the plan asks on every mouse move.
fn sketch_make(p: &Value) -> Res {
    let tool = p.get("tool").and_then(|v| v.as_str()).ok_or("missing tool")?;
    let pts = pts_of(p, "points")?;
    let opt = p.get("options").cloned().unwrap_or(json!({}));
    let num = |k: &str, d: f64| opt.get(k).and_then(|v| v.as_f64()).unwrap_or(d);
    let flag = |k: &str, d: bool| opt.get(k).and_then(|v| v.as_bool()).unwrap_or(d);
    let need = |n: usize| if pts.len() >= n { Some(()) } else { None };
    let curves: Option<Vec<Curve>> = match tool {
        "line" => need(2).map(|_| vec![Curve::line(pts[0], pts[1])]),
        "rectangle" => need(2).map(|_| sketch::rectangle(pts[0], pts[1], num("radius", 0.0))),
        "polygon_in" => need(2).map(|_| sketch::polygon_inscribed(pts[0], pts[1], num("sides", 5.0) as usize, num("radius", 0.0))),
        "polygon_out" => need(2).map(|_| sketch::polygon_circumscribed(pts[0], pts[1], num("sides", 5.0) as usize, num("radius", 0.0))),
        "circle" => need(2).and_then(|_| sketch::circle(pts[0], pts[1])).map(|c| vec![c]),
        "arc_3pt" => need(3).and_then(|_| sketch::arc_three_points(pts[0], pts[1], pts[2])).map(|c| vec![c]),
        "arc_ser" => need(3).and_then(|_| sketch::arc_start_end_radius(pts[0], pts[1], num("radius", pts[0].dist(&pts[1]) / 2.0).max(1.0), pts[2])).map(|c| vec![c]),
        "arc_centre" => need(3).and_then(|_| sketch::arc_centre_ends(pts[0], pts[1], pts[2], flag("ccw", true))).map(|c| vec![c]),
        "arc_tangent" => need(3).and_then(|_| sketch::arc_tangent(pts[0], Point::new(pts[1].x - pts[0].x, pts[1].y - pts[0].y), pts[2])).map(|c| vec![c]),
        "ellipse" => need(3).and_then(|_| sketch::ellipse(pts[0], pts[1], pts[2])).map(|c| vec![c]),
        "partial_ellipse" => need(5).and_then(|_| sketch::partial_ellipse(pts[0], pts[1], pts[2], pts[3], pts[4], flag("ccw", true))).map(|c| vec![c]),
        "spline" => sketch::spline(&pts, flag("closed", false)).map(|c| vec![c]),
        // straight lines through the points; closed joins the last point back to the first
        "polyline" => need(2).map(|_| {
            let mut v: Vec<Curve> = pts.windows(2).filter(|w| w[0].dist(&w[1]) > 1e-6).map(|w| Curve::line(w[0], w[1])).collect();
            if flag("closed", false) && pts.len() >= 3 && pts[0].dist(&pts[pts.len() - 1]) > 1e-6 {
                v.push(Curve::line(pts[pts.len() - 1], pts[0]));
            }
            v
        }),
        _ => return Err(format!("unknown sketch tool '{tool}'")),
    };
    let curves = curves.unwrap_or_default();
    Ok(json!({ "curves": curves.iter().map(describe_curve).collect::<Vec<_>>() }))
}

/// Modify tools inside a sketch: they take curves and return the curves that replace them.
fn sketch_edit(p: &Value) -> Res {
    let op = p.get("op").and_then(|v| v.as_str()).ok_or("missing op")?;
    let curves: Vec<Curve> = match op {
        "trim_corner" => {
            let (a, b) = sketch::trim_corner(&curve_of(p, "a")?, point_of(p.get("pick_a").ok_or("missing pick_a")?)?, &curve_of(p, "b")?, point_of(p.get("pick_b").ok_or("missing pick_b")?)?)?;
            vec![a, b]
        }
        "trim_to" => vec![sketch::trim_to(&curve_of(p, "curve")?, point_of(p.get("pick").ok_or("missing pick")?)?, &curve_of(p, "boundary")?)?],
        "fillet" => sketch::fillet_lines(&curve_of(p, "a")?, point_of(p.get("pick_a").ok_or("missing pick_a")?)?, &curve_of(p, "b")?, point_of(p.get("pick_b").ok_or("missing pick_b")?)?, num_of(p, "radius")?)?,
        "offset" => {
            let towards = point_of(p.get("towards").ok_or("missing towards")?)?;
            let dist = num_of(p, "dist")?;
            if p.get("chain").is_some() {
                sketch::offset_chain(&curves_of(p, "chain")?, towards, dist)?
            } else {
                vec![sketch::offset_curve(&curve_of(p, "curve")?, towards, dist)?]
            }
        }
        "split" => {
            let (a, b) = sketch::split_curve(&curve_of(p, "curve")?, point_of(p.get("at").ok_or("missing at")?)?)?;
            vec![a, b]
        }
        "transform" => {
            let x = match p.get("kind").and_then(|v| v.as_str()) {
                Some("move") => Xform::Move { dx: num_of(p, "dx")?, dy: num_of(p, "dy")? },
                Some("rotate") => Xform::Rotate { cx: num_of(p, "cx")?, cy: num_of(p, "cy")?, angle_deg: num_of(p, "angle_deg")? },
                Some("mirror") => {
                    let (a, b) = (point_of(p.get("a").ok_or("missing a")?)?, point_of(p.get("b").ok_or("missing b")?)?);
                    if a.dist(&b) < 1e-6 { return Err("the mirror axis needs two different points".into()); }
                    Xform::Mirror { ax: a.x, ay: a.y, bx: b.x, by: b.y }
                }
                _ => return Err("kind must be move, rotate or mirror".into()),
            };
            curves_of(p, "curves")?.iter().map(|c| c.transform(x)).collect()
        }
        _ => return Err(format!("unknown sketch operation '{op}'")),
    };
    Ok(json!({ "curves": curves.iter().map(describe_curve).collect::<Vec<_>>() }))
}


/// A solved family body for the editor: plane positions, forms with triangles (mm), and what each view sees.
fn family_preview_json(solved: Result<openarch_model::famgeom::Solved, String>) -> Value {
    use openarch_model::famgeom::Axis;
    let s = match solved {
        Ok(s) => s,
        Err(e) => return json!({ "error": e }),
    };
    let view = |ax: Axis| -> Vec<Value> {
        s.project(ax)
            .into_iter()
            .map(|p| json!({ "form": p.form, "void": p.void, "sub": p.subcategory, "material": p.material, "rings": p.shape.iter().map(|r| r.iter().map(|q| [q.x, q.y]).collect::<Vec<_>>()).collect::<Vec<_>>() }))
            .collect()
    };
    json!({
        "planes": s.planes,
        "ref_lines": s.ref_lines.iter().map(|l| json!({ "id": l.id, "view": l.view, "a": [l.a.x, l.a.y], "b": [l.b.x, l.b.y], "angle": l.angle, "length": l.length })).collect::<Vec<_>>(),
        "forms": s.forms.iter().map(|f| json!({
            "id": f.id, "name": f.name, "void": f.void, "cuts_host": f.cuts_host, "material": f.material, "sub": f.subcategory, "present": f.vis.present, "span": f.span, "text": f.text, "owner": f.owner,
            "tris": f.solid.tris.iter().flat_map(|t| t.iter().flatten().copied()).collect::<Vec<f64>>(),
        })).collect::<Vec<_>>(),
        "syms": s.syms.iter().map(|y| json!({ "id": y.id, "view": y.view, "points": y.points.iter().map(|q| [q.x, q.y]).collect::<Vec<_>>(), "closed": y.closed, "filled": y.filled, "sub": y.subcategory, "present": y.vis.present, "owner": y.owner })).collect::<Vec<_>>(),
        "model_lines": s.model_lines.iter().map(|m| json!({ "id": m.id, "name": m.name, "points": m.points, "closed": m.closed, "sub": m.subcategory, "present": m.vis.present, "owner": m.owner })).collect::<Vec<_>>(),
        "controls": s.controls.iter().map(|c| json!({ "id": c.id, "view": c.view, "at": [c.at.x, c.at.y], "kind": c.kind, "present": c.vis.present })).collect::<Vec<_>>(),
        "connectors": s.connectors.iter().map(|c| json!({ "id": c.id, "name": c.name, "kind": c.kind, "origin": c.origin, "direction": c.direction, "numbers": c.numbers })).collect::<Vec<_>>(),
        "views": { "plan": view(Axis::Z), "front": view(Axis::Y), "left": view(Axis::X) },
        "cut_box": s.host_cut_bounds(),
        "cut_outline": s.host_cut_outline().map(|r| r.iter().map(|q| [q.x, q.y]).collect::<Vec<_>>()),
        "reports": s.reports.iter().map(|(n, v)| json!({ "name": n, "value": v })).collect::<Vec<_>>(),
        "warnings": s.warnings,
    })
}

/// The common arguments of placing or previewing a spot.
#[allow(clippy::type_complexity)]
fn spot_args(p: &Value) -> Result<(Id, SpotKind, Point, Option<Id>, SpotSurface, [f64; 2], bool), String> {
    let kind: SpotKind = serde_json::from_value(p.get("kind").cloned().unwrap_or(json!("elevation"))).map_err(|_| "unknown spot kind".to_string())?;
    let surface: SpotSurface = serde_json::from_value(p.get("surface").cloned().unwrap_or(json!("top"))).map_err(|_| "unknown surface".to_string())?;
    let shoulder = match p.get("shoulder").filter(|v| !v.is_null()) {
        Some(v) => serde_json::from_value::<[f64; 2]>(v.clone()).map_err(|_| "bad shoulder".to_string())?,
        None => [0.0, 0.0],
    };
    let host = p.get("host").filter(|v| !v.is_null()).and_then(|v| v.as_u64());
    Ok((id_of(p, "view_id")?, kind, point_of(p.get("target").ok_or("missing target")?)?, host, surface, shoulder, p.get("leader").and_then(|v| v.as_bool()).unwrap_or(true)))
}

/// The parts of a spot type the plan needs to draw with.
fn spot_type_json(ty: &openarch_model::spot::SpotType) -> Value {
    json!({ "name": ty.name, "text_size_mm": ty.text_size_mm, "text_offset_mm": ty.text_offset_mm, "symbol": ty.symbol, "symbol_size_mm": ty.symbol_size_mm })
}

/// The parts of a dimension type the plan needs to draw with.
fn dimension_type_json(ty: &openarch_model::dimension::DimensionType) -> Value {
    json!({
        "name": ty.name, "tick": ty.tick, "tick_size_mm": ty.tick_size_mm, "witness_gap_mm": ty.witness_gap_mm,
        "witness_extension_mm": ty.witness_extension_mm, "text_size_mm": ty.text_size_mm, "text_offset_mm": ty.text_offset_mm,
        "text_background": ty.text_background,
    })
}

/// A value a global parameter sets cannot be typed into on the type or instance.
fn refuse_global_held(d: &Document, id: Id, patch: Option<&Value>) -> Result<(), String> {
    let held = d.global_held(id);
    if let Some(vals) = patch.and_then(|p| p.get("values")).and_then(|v| v.as_object()) {
        if let Some(name) = vals.keys().find(|k| held.contains(*k)) {
            return Err(format!("{name} takes its value from a global parameter; change the global, or let go of it first"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(s: &mut Session, m: &str, p: Value) -> Value {
        s.handle(m, &p).unwrap_or_else(|e| panic!("{m} failed: {e}"))
    }

    #[test]
    fn a_panic_in_a_request_is_an_error_and_the_project_carries_on() {
        let dir = std::env::temp_dir().join(format!("openarch-guard-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Guard.oab");
        let (mut s, lvl, wt, _) = setup();
        call(&mut s, "save", json!({"path": path.to_string_lossy()}));
        let wall = |s: &mut Session, y: f64| call(s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0.0, y], "end": [4000.0, y], "height_mm": 2700}));
        let count = |s: &Session| s.doc.iter().filter(|(_, e)| matches!(e, Element::Wall(_))).count();
        wall(&mut s, 0.0);
        let levels = |s: &mut Session| call(s, "doc_info", json!({}))["levels"].as_array().unwrap().len();
        let (before, walls) = (levels(&mut s), count(&s));

        let err = s.handle("test_panic", &json!({"levels": 2})).unwrap_err();
        assert!(err.contains("test_panic") && err.contains("test fault"), "{err}");
        // the two levels the request had made are gone, the wall drawn before it is not
        assert_eq!(levels(&mut s), before);
        assert_eq!(count(&s), walls);
        assert_eq!(s.doc.undo_name(), Some("Create wall"));
        // unsaved work went to a copy beside the project, which opens
        let copy = dir.join("Guard.recovered.oab");
        assert!(err.contains(&copy.to_string_lossy().to_string()), "{err}");
        assert_eq!(Document::open(&copy).unwrap().iter().filter(|(_, e)| matches!(e, Element::Wall(_))).count(), walls);
        // and the session still works
        wall(&mut s, 1000.0);
        assert_eq!(count(&s), walls + 1);
        assert!(call(&mut s, "undo", json!({}))["done"].is_string());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_panic_with_nothing_unsaved_writes_no_copy() {
        let mut s = Session::new();
        let err = s.handle("test_panic", &json!({})).unwrap_err();
        assert!(err.contains("test fault") && !err.contains("recovered"), "{err}");
        assert_eq!(call(&mut s, "doc_info", json!({}))["dirty"], false);
    }

    /// Volume of a triangle-list mesh of (pos, normal) vertices, in cubic metres.
    fn volume(verts: &[Value]) -> f64 {
        let v: Vec<f64> = verts.iter().map(|x| x.as_f64().unwrap()).collect();
        v.chunks(18)
            .map(|t| {
                let (a, b, c) = ([t[0], t[1], t[2]], [t[6], t[7], t[8]], [t[12], t[13], t[14]]);
                (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0]) + a[2] * (b[0] * c[1] - b[1] * c[0])) / 6.0
            })
            .sum()
    }

    #[test]
    fn a_door_schedule_filters_sorts_groups_totals_and_writes_back() {
        let mut s = Session::new();
        let info = call(&mut s, "doc_info", json!({}));
        let lvl = info["levels"][0]["id"].as_u64().unwrap();
        let wt = info["wall_types"][0]["id"].as_u64().unwrap();
        let w = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [12000, 0], "height_mm": 2700}))["id"].as_u64().unwrap();
        let ty = |label: &str| info["family_types"].as_array().unwrap().iter().find(|t| t["label"] == label).unwrap()["id"].as_u64().unwrap();
        let (narrow, wide) = (ty("Single Flush Door - Metal Frame: 720 x 2040"), ty("Single Flush Door - Metal Frame: 820 x 2040"));
        let mut doors = vec![];
        for (k, t) in [narrow, wide, wide, narrow, wide].into_iter().enumerate() {
            let d = call(&mut s, "place_instance", json!({"type_id": t, "host_id": w, "point": [1000.0 + 2000.0 * k as f64, 0]}))["id"].as_u64().unwrap();
            call(&mut s, "patch_instance", json!({"id": d, "patch": {"mark": format!("D{}", k + 1)}}));
            doors.push(d);
        }
        let cats = call(&mut s, "schedule_categories", json!({}));
        assert_eq!(cats.as_array().unwrap().iter().find(|c| c["name"] == "Doors").unwrap()["count"], 5);
        let id = call(&mut s, "add_schedule", json!({"category": "Doors"}))["id"].as_u64().unwrap();
        let fields = call(&mut s, "schedule_fields", json!({"category": "Doors"}));
        let unit = |n: &str| fields.as_array().unwrap().iter().find(|f| f["name"] == n).map(|f| (f["kind"].clone(), f["unit"].clone()));
        assert_eq!(unit("Mark"), Some((json!("instance"), json!("text"))));
        assert_eq!(unit("Width"), Some((json!("type"), json!("length"))));
        assert_eq!(unit("Type").unwrap().0, json!("type"));
        let f = |name: &str, kind: &str| json!({"name": name, "kind": kind});
        let mut def = json!({
            "category": "Doors",
            "fields": [f("Mark", "instance"), f("Type", "type"), f("Width", "type"), f("Height", "type"), f("Count", "count"),
                {"name": "Opening", "kind": "formula", "formula": "[Width] * [Height]", "unit": "area", "totals": "totals"},
                {"name": "Share", "kind": "percentage", "of": "Opening"},
                {"name": "Size", "kind": "combined", "parts": [{"field": "Width", "separator": " x "}, {"field": "Height", "suffix": " mm"}]}],
            "sort": [{"field": "Type", "header": true, "footer": true, "blank_line": true}, {"field": "Mark", "descending": true}],
            "grand_totals": true,
        });
        // a formula that gives the wrong unit is refused
        let mut bad = def.clone();
        bad["fields"][5]["unit"] = json!("length");
        assert!(s.handle("set_schedule", &json!({"id": id, "def": bad})).unwrap_err().contains("an Area, not Length"));
        call(&mut s, "set_schedule", json!({"id": id, "def": def}));
        let t = call(&mut s, "schedule_table", json!({"id": id}));
        let rows = t["rows"].as_array().unwrap();
        let kinds: Vec<&str> = rows.iter().map(|r| r["kind"].as_str().unwrap()).collect();
        assert_eq!(kinds, vec!["header", "item", "item", "footer", "blank", "header", "item", "item", "item", "footer", "blank", "grand"]);
        let text = |r: usize, c: usize| rows[r]["cells"][c]["text"].as_str().unwrap().to_string();
        assert_eq!((text(0, 0), text(1, 0), text(2, 0)), ("720 x 2040".into(), "D4".into(), "D1".into()), "grouped by type, marks descending");
        assert_eq!((text(1, 2), text(1, 5), text(1, 7)), ("720".into(), "1.47 m²".into(), "720 x 2040 mm".into()));
        assert_eq!(text(3, 0), "720 x 2040:", "the footer's title");
        assert_eq!((text(3, 4), text(3, 5)), ("2".into(), "2.94 m²".into()), "the footer counts and totals its group");
        assert_eq!((text(11, 4), text(11, 5)), ("5".into(), "7.96 m²".into()));
        // the share of the total opening area
        assert_eq!(text(1, 6), format!("{:.1}%", 1.4688 / 7.956 * 100.0));
        // a column given a width on sheets says so; the others fit their text
        assert!(t["columns"].as_array().unwrap().iter().all(|c| c["width_mm"].is_null()));
        def["fields"][0]["width_mm"] = json!(40.0);
        call(&mut s, "set_schedule", json!({"id": id, "def": def}));
        let t = call(&mut s, "schedule_table", json!({"id": id}));
        assert_eq!((t["columns"][0]["width_mm"].as_f64(), t["columns"][1]["width_mm"].is_null()), (Some(40.0), true));
        // filtered to the wide doors, not itemised: one row of three
        def["filters"] = json!([{"field": "Width", "op": "greater", "value": "800"}]);
        def["itemize"] = json!(false);
        def["sort"] = json!([{"field": "Type"}]);
        call(&mut s, "set_schedule", json!({"id": id, "def": def}));
        let t = call(&mut s, "schedule_table", json!({"id": id}));
        let rows = t["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 2, "one compressed row and the grand total");
        assert_eq!((rows[0]["cells"][0]["text"].as_str(), rows[0]["cells"][4]["text"].as_str(), rows[0]["ids"].as_array().unwrap().len()), (Some(""), Some("3"), 3), "marks differ, so blank");
        // an edit through a cell's target changes the element: a mark in an itemised schedule
        def["itemize"] = json!(true);
        call(&mut s, "set_schedule", json!({"id": id, "def": def}));
        let t = call(&mut s, "schedule_table", json!({"id": id}));
        assert_eq!(t["rows"][0]["cells"][2]["type"], json!({"name": "Single Flush Door - Metal Frame: 820 x 2040", "instances": 3}), "a type's cell says what an edit changes");
        let cell = &t["rows"][0]["cells"][0];
        assert_eq!(cell["row"]["path"], "mark");
        let target = &cell["targets"][0];
        call(&mut s, target["method"].as_str().unwrap(), json!({"id": target["id"], "patch": {"mark": "W1"}}));
        let t = call(&mut s, "schedule_table", json!({"id": id}));
        assert_eq!(t["rows"][0]["cells"][0]["text"], "W1");
        // the schedule is a view, with its properties
        let props = call(&mut s, "describe", json!({"id": id}));
        assert_eq!(props["kind"], "Schedule");
    }

    #[test]
    fn views_of_every_kind_have_types_and_take_a_new_one() {
        let mut s = Session::new();
        let info = call(&mut s, "doc_info", json!({}));
        let types = info["view_types"].as_array().unwrap().clone();
        for k in ["floor_plan", "ceiling_plan", "three_d", "elevation", "section"] {
            assert!(types.iter().any(|t| t["view_kind"] == k && t["default"] == true), "{k}");
        }
        let fp = types.iter().find(|t| t["view_kind"] == "floor_plan").unwrap()["id"].as_u64().unwrap();
        let ground = info["views"].as_array().unwrap().iter().find(|v| v["name"] == "Ground").unwrap();
        assert_eq!(ground["type_id"].as_u64(), Some(fp));
        let t = call(&mut s, "describe_any_type", json!({"id": fp}));
        assert_eq!((t["family"].as_str(), t["duplicate"].as_str()), (Some("Floor Plan"), Some("duplicate_view_type")));
        let dp = call(&mut s, "duplicate_view_type", json!({"id": fp, "name": "Detail Plan"}))["id"].as_u64().unwrap();
        assert!(s.handle("duplicate_view_type", &json!({"id": fp, "name": "Detail Plan"})).is_err(), "names are unique");
        let gid = ground["id"].as_u64().unwrap();
        call(&mut s, "patch_view", json!({"id": gid, "patch": {"view_type": dp}}));
        let info = call(&mut s, "doc_info", json!({}));
        assert_eq!(info["views"].as_array().unwrap().iter().find(|v| v["id"].as_u64() == Some(gid)).unwrap()["type_id"].as_u64(), Some(dp));
        assert_eq!(call(&mut s, "describe", json!({"id": gid}))["type_id"].as_u64(), Some(dp));
        call(&mut s, "rename_type", json!({"id": dp, "name": "Working Plan"}));
        assert!(call(&mut s, "doc_info", json!({}))["view_types"].as_array().unwrap().iter().any(|t| t["name"] == "Working Plan" && t["default"] == false));
    }

    #[test]
    fn multi_category_takeoff_sheet_and_view_lists_with_global_filters_and_highlights() {
        let mut s = Session::new();
        let info = call(&mut s, "doc_info", json!({}));
        let lvl = info["levels"][0]["id"].as_u64().unwrap();
        let wt = info["wall_types"][0]["id"].as_u64().unwrap();
        let w = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [10000, 0], "height_mm": 3000}))["id"].as_u64().unwrap();
        let ty = |label: &str| info["family_types"].as_array().unwrap().iter().find(|t| t["label"] == label).unwrap()["id"].as_u64().unwrap();
        let (narrow, wide) = (ty("Single Flush Door - Metal Frame: 720 x 2040"), ty("Single Flush Door - Metal Frame: 820 x 2040"));
        for (k, t) in [narrow, wide].into_iter().enumerate() {
            let d = call(&mut s, "place_instance", json!({"type_id": t, "host_id": w, "point": [2000.0 + 4000.0 * k as f64, 0]}))["id"].as_u64().unwrap();
            call(&mut s, "patch_instance", json!({"id": d, "patch": {"mark": format!("D{}", k + 1)}}));
        }
        // Multi-Category: the parameters categories share, and the category
        let cats = call(&mut s, "schedule_categories", json!({}));
        assert_eq!(cats[0]["name"], "Multi-Category");
        assert_eq!(cats[0]["count"], 3);
        let fields = call(&mut s, "schedule_fields", json!({"category": "Multi-Category"}));
        let names: Vec<&str> = fields.as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"Category") && names.contains(&"Mark") && names.contains(&"Type"), "{names:?}");
        assert!(!names.contains(&"Unconnected Height"), "a wall's own parameter isn't shared");
        let m = call(&mut s, "add_schedule", json!({"category": "Multi-Category"}))["id"].as_u64().unwrap();
        let f = |name: &str| json!({"name": name, "kind": "instance"});
        call(&mut s, "set_schedule", json!({"id": m, "def": {"category": "Multi-Category", "fields": [f("Category"), f("Mark"), f("Width")], "sort": [{"field": "Category"}, {"field": "Mark"}]}}));
        let t = call(&mut s, "schedule_table", json!({"id": m}));
        let col = |t: &Value, c: usize| t["rows"].as_array().unwrap().iter().map(|r| r["cells"][c]["text"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(col(&t, 0), vec!["Doors", "Doors", "Walls"]);
        // has parameter: the doors' height is a parameter walls don't have
        call(&mut s, "set_schedule", json!({"id": m, "def": {"category": "Multi-Category", "fields": [f("Category"), f("Mark"), f("Height")], "filters": [{"field": "Height", "op": "has_parameter"}]}}));
        assert_eq!(col(&call(&mut s, "schedule_table", json!({"id": m})), 0), vec!["Doors", "Doors"]);
        // associated with a global parameter: the wide door's type width is set by one
        let g = call(&mut s, "add_global_param", json!({"name": "Standard Door Width", "kind": "length", "value": 820}))["id"].as_u64().unwrap();
        call(&mut s, "associate_global", json!({"id": wide, "param": "Width", "global": g}));
        let d = call(&mut s, "add_schedule", json!({"category": "Doors"}))["id"].as_u64().unwrap();
        let mut def = json!({"category": "Doors", "fields": [f("Mark"), {"name": "Width", "kind": "type"}], "filters": [{"field": "Width", "op": "associated_with_global", "value": "standard door width"}]});
        call(&mut s, "set_schedule", json!({"id": d, "def": def}));
        assert_eq!(col(&call(&mut s, "schedule_table", json!({"id": d})), 0), vec!["D2"]);
        def["filters"][0]["op"] = json!("not_associated_with_global");
        call(&mut s, "set_schedule", json!({"id": d, "def": def}));
        assert_eq!(col(&call(&mut s, "schedule_table", json!({"id": d})), 0), vec!["D1"]);
        // conditional formatting: the narrow door's mark coloured by its width
        def["filters"] = json!([]);
        def["fields"][0]["highlights"] = json!([{"field": "Width", "op": "less", "value": "800", "colour": [255, 200, 200]}]);
        def["fields"][0]["highlight_on_sheets"] = json!(true);
        call(&mut s, "set_schedule", json!({"id": d, "def": def}));
        let t = call(&mut s, "schedule_table", json!({"id": d}));
        assert_eq!((t["rows"][0]["cells"][0]["bg"].as_str(), t["rows"][1]["cells"][0]["bg"].as_str()), (Some("#ffc8c8"), None));
        assert_eq!(t["columns"][0]["highlight_on_sheets"], true);
        // a material takeoff: the wall once for each material of its type, area and volume from its own
        assert!(s.handle("add_schedule", &json!({"category": "Doors", "takeoff": true})).unwrap_err().contains("walls, floors or roofs"));
        let mto = call(&mut s, "add_schedule", json!({"category": "Walls", "takeoff": true}))["id"].as_u64().unwrap();
        assert_eq!(s.doc.view(mto).unwrap().name, "Wall Material Takeoff");
        let mf = call(&mut s, "schedule_fields", json!({"category": "Walls", "takeoff": true}));
        assert!(mf.as_array().unwrap().iter().any(|x| x["name"] == "Material: Volume" && x["kind"] == "material" && x["unit"] == "volume"));
        let mat = |n: &str| json!({"name": n, "kind": "material"});
        call(&mut s, "set_schedule", json!({"id": mto, "def": {"category": "Walls", "takeoff": true, "fields": [mat("Material: Name"), mat("Material: Thickness"), mat("Material: Area"), {"name": "Material: Volume", "kind": "material", "totals": "totals"}, f("Area")], "grand_totals": true}}));
        let t = call(&mut s, "schedule_table", json!({"id": mto}));
        let layers: Vec<_> = s.doc.wall_type(wt).unwrap().layers.iter().filter(|l| !l.is_void && !l.material.is_empty()).cloned().collect();
        let mut materials: Vec<String> = vec![];
        for l in &layers {
            if !materials.contains(&l.material) {
                materials.push(l.material.clone());
            }
        }
        let items: Vec<&Value> = t["rows"].as_array().unwrap().iter().filter(|r| r["kind"] == "item").collect();
        assert_eq!(items.len(), materials.len(), "a row for each material");
        let area: f64 = items[0]["cells"][4]["text"].as_str().unwrap().trim_end_matches(" m\u{b2}").parse().unwrap();
        let volume: f64 = layers.iter().map(|l| area * l.thickness_mm / 1000.0).sum();
        let grand = t["rows"].as_array().unwrap().last().unwrap();
        assert_eq!(grand["cells"][3]["text"], format!("{volume:.2} m\u{b3}"), "the materials' volumes add up to the wall's");
        // a sheet list: the sheets in the list, edited in place; a view list with the sheet a view is on
        let tb = info["title_blocks"][0]["id"].as_u64().unwrap();
        let a101 = call(&mut s, "add_sheet", json!({"number": "A101", "name": "Ground Floor", "title_block": tb}))["id"].as_u64().unwrap();
        let a102 = call(&mut s, "add_sheet", json!({"number": "A102", "name": "Hidden", "title_block": tb}))["id"].as_u64().unwrap();
        call(&mut s, "patch_sheet", json!({"id": a102, "patch": {"appears_in_list": false}}));
        let ground = info["views"].as_array().unwrap().iter().find(|v| v["name"] == "Ground").unwrap()["id"].as_u64().unwrap();
        call(&mut s, "place_view", json!({"sheet": a101, "view": ground, "centre": [250, 400]}));
        let sl = call(&mut s, "add_schedule", json!({"category": "Sheets"}))["id"].as_u64().unwrap();
        assert_eq!(s.doc.view(sl).unwrap().name, "Sheet List");
        call(&mut s, "set_schedule", json!({"id": sl, "def": {"category": "Sheets", "fields": [f("Sheet Number"), f("Sheet Name")]}}));
        let t = call(&mut s, "schedule_table", json!({"id": sl}));
        assert_eq!(col(&t, 0), vec!["A101"], "not the sheet left out of lists");
        let cell = &t["rows"][0]["cells"][1];
        call(&mut s, cell["targets"][0]["method"].as_str().unwrap(), json!({"id": cell["targets"][0]["id"], "patch": {"name": "Ground Floor Plan"}}));
        assert_eq!(s.doc.sheet(a101).unwrap().name, "Ground Floor Plan");
        let vl = call(&mut s, "add_schedule", json!({"category": "Views"}))["id"].as_u64().unwrap();
        call(&mut s, "set_schedule", json!({"id": vl, "def": {"category": "Views", "fields": [f("View Name"), f("View Type"), f("Sheet Number")], "filters": [{"field": "Sheet Number", "op": "has_value"}]}}));
        let t = call(&mut s, "schedule_table", json!({"id": vl}));
        assert_eq!((col(&t, 0), col(&t, 1), col(&t, 2)), (vec!["Ground".to_string()], vec!["Floor Plan".to_string()], vec!["A101".to_string()]));
    }

    #[test]
    fn a_schedule_on_two_sheets_lists_what_each_sheets_plan_shows() {
        let mut s = Session::new();
        let info = call(&mut s, "doc_info", json!({}));
        let (l0, l1) = (info["levels"][0]["id"].as_u64().unwrap(), info["levels"][1]["id"].as_u64().unwrap());
        let wt = info["wall_types"][0]["id"].as_u64().unwrap();
        let door = info["family_types"].as_array().unwrap().iter().find(|t| t["label"] == "Single Flush Door - Metal Frame: 820 x 2040").unwrap()["id"].as_u64().unwrap();
        // three doors on the ground floor, two upstairs
        for (lvl, n) in [(l0, 3), (l1, 2)] {
            let w = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [10000, 0], "height_mm": 2700}))["id"].as_u64().unwrap();
            for k in 0..n {
                call(&mut s, "place_instance", json!({"type_id": door, "host_id": w, "point": [1000.0 + 2000.0 * k as f64, 0]}));
            }
        }
        let sched = call(&mut s, "add_schedule", json!({"category": "Doors"}))["id"].as_u64().unwrap();
        call(&mut s, "set_schedule", json!({"id": sched, "def": {"category": "Doors", "fields": [{"name": "Type", "kind": "type"}, {"name": "Count", "kind": "count"}], "grand_totals": true}}));
        let tb = info["title_blocks"][0]["id"].as_u64().unwrap();
        let views = info["views"].as_array().unwrap();
        let plan = |name: &str| views.iter().find(|v| v["name"] == name && v["view_kind"] == "floor_plan").unwrap()["id"].as_u64().unwrap();
        let mut sheets = vec![];
        for (num, view) in [("A101", plan("Ground")), ("A102", plan("Level 1"))] {
            let sh = call(&mut s, "add_sheet", json!({"number": num, "name": num, "title_block": tb}))["id"].as_u64().unwrap();
            call(&mut s, "place_view", json!({"sheet": sh, "view": view, "centre": [300, 300]}));
            let ps = call(&mut s, "place_schedule", json!({"sheet": sh, "schedule": sched, "at": [600, 500]}))["id"].as_u64().unwrap();
            sheets.push((sh, ps));
        }
        let count = |s: &mut Session, sh: u64| call(s, "sheet", json!({"id": sh}))["schedules"][0]["table"]["count"].as_u64().unwrap();
        assert_eq!((count(&mut s, sheets[0].0), count(&mut s, sheets[1].0)), (5, 5), "every door until Filter by Sheet");
        call(&mut s, "patch_schedule", json!({"id": sched, "patch": {"filter_by_sheet": true}}));
        assert_eq!((count(&mut s, sheets[0].0), count(&mut s, sheets[1].0)), (3, 2), "each sheet's level");
        // segments: the first takes two rows, the rest flow into the second; one segment is refused none
        let (sh, ps) = sheets[0];
        call(&mut s, "patch_sheet_schedule", json!({"id": ps, "patch": {"segments": [{"at": [600, 500], "rows": 2}, {"at": [700, 500]}]}}));
        let placed = call(&mut s, "sheet", json!({"id": sh}))["schedules"][0].clone();
        assert_eq!(placed["segments"].as_array().unwrap().len(), 2);
        assert!(s.handle("patch_sheet_schedule", &json!({"id": ps, "patch": {"segments": [{"at": [600, 500]}, {"at": [700, 500]}]}})).is_err());
        assert_eq!(call(&mut s, "describe", json!({"id": ps}))["kind"], "SheetSchedule");
        // deleting the schedule takes it off its sheets
        call(&mut s, "delete", json!({"ids": [sched]}));
        assert!(call(&mut s, "sheet", json!({"id": sh}))["schedules"].as_array().unwrap().is_empty());
    }

    #[test]
    fn layered_wall_meshes_fill_the_wall_and_leave_the_opening() {
        let mut s = Session::new();
        let info = call(&mut s, "doc_info", json!({}));
        let lvl = info["levels"][0]["id"].as_u64().unwrap();
        let wt = info["wall_types"].as_array().unwrap().iter().find(|t| t["name"] == "Concrete 200").unwrap()["id"].as_u64().unwrap();
        let w = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [6000, 0], "height_mm": 3000}))["id"].as_u64().unwrap();
        let total = |s: &mut Session| -> f64 {
            let scene = call(s, "scene", json!({}));
            scene["meshes"].as_array().unwrap().iter().filter(|m| m["id"].as_u64() == Some(w)).map(|m| volume(m["verts"].as_array().unwrap())).sum()
        };
        // 6 m x 3 m x 0.2 m
        let solid = total(&mut s);
        assert!((solid - 3.6).abs() < 0.05, "{solid}");
        let door = info["family_types"].as_array().unwrap().iter().find(|t| t["label"] == "Single Flush Door - Metal Frame: 820 x 2040").unwrap()["id"].as_u64().unwrap();
        call(&mut s, "place_instance", json!({"type_id": door, "host_id": w, "point": [3000, 0]}));
        // the door opening removes about 0.82 x 2.04 x 0.2 m
        let with_door = total(&mut s);
        assert!((solid - with_door - 0.82 * 2.04 * 0.2).abs() < 0.05, "{solid} {with_door}");
        let scene = call(&mut s, "scene", json!({}));
        assert!(scene["meshes"].as_array().unwrap().iter().any(|m| m["id"].as_u64() == Some(w) && m["color"].is_array()));
    }

    #[test]
    fn a_circle_of_walls_is_two_arc_walls_that_join_draw_mesh_and_take_a_door() {
        let mut s = Session::new();
        let info = call(&mut s, "doc_info", json!({}));
        let lvl = info["levels"][0]["id"].as_u64().unwrap();
        let wt = info["wall_types"].as_array().unwrap().iter().find(|t| t["name"] == "Brick Veneer").unwrap()["id"].as_u64().unwrap();
        let r = call(&mut s, "add_walls", json!({"type_id": wt, "level_id": lvl, "segments": [{"curve": {"type": "circle", "centre": {"x": 0, "y": 0}, "radius": 4000}}]}));
        let ids: Vec<u64> = r["ids"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect();
        assert_eq!(ids.len(), 2, "a circle goes round in two walls");
        let plan = call(&mut s, "plan", json!({"level_id": lvl}));
        let walls = plan["walls"].as_array().unwrap();
        assert_eq!(walls.len(), 2);
        for w in walls {
            assert!(w["curve"]["type"] == "arc");
            assert!(w["corners"].as_array().unwrap().len() > 40, "a smooth outline, not four corners");
            assert!((w["length"].as_f64().unwrap() - 4000.0 * std::f64::consts::PI).abs() < 5.0);
            // the two halves join end to end, so the layers run all the way round
            assert_eq!(w["layered"], true);
            assert!(!w["shape"].as_array().unwrap().is_empty());
        }
        let scene = call(&mut s, "scene", json!({}));
        let mut mesh_ids: Vec<u64> = scene["meshes"].as_array().unwrap().iter().map(|m| m["id"].as_u64().unwrap()).collect();
        mesh_ids.sort();
        mesh_ids.dedup();
        assert_eq!(mesh_ids, { let mut v = ids.clone(); v.sort(); v });
        // a door placed on the outside of the circle
        let door = info["family_types"].as_array().unwrap().iter().find(|t| t["label"].as_str().unwrap().starts_with("Single Flush Door - Metal Frame")).unwrap()["id"].as_u64().unwrap();
        let placed = call(&mut s, "place_instance", json!({"type_id": door, "host_id": ids[0], "point": [0, 4300]}));
        assert!(placed["id"].as_u64().is_some());
        // one undo for the door, one for the whole circle
        call(&mut s, "undo", json!({}));
        call(&mut s, "undo", json!({}));
        assert_eq!(call(&mut s, "plan", json!({"level_id": lvl}))["walls"].as_array().unwrap().len(), 0);
        // an arc by itself: describe shows its length
        let a = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "curve": {"type": "arc", "start": {"x": 3000, "y": 0}, "end": {"x": 0, "y": 3000}, "centre": {"x": 0, "y": 0}, "ccw": true}}))["id"].as_u64().unwrap();
        let d = call(&mut s, "describe", json!({"id": a}));
        let text = d.to_string();
        assert!(text.contains("4712"), "length of a quarter circle of 3 m radius: {text}");
    }

    #[test]
    fn sketch_floor_with_opening_and_slope_through_the_api() {
        let mut s = Session::new();
        let info = call(&mut s, "doc_info", json!({}));
        let lvl = info["levels"][0]["id"].as_u64().unwrap();
        let ft = info["floor_types"][0]["id"].as_u64().unwrap();
        let rect = |s: &mut Session, a: [f64; 2], b: [f64; 2]| -> Vec<Value> {
            let r = call(s, "sketch_make", json!({"tool": "rectangle", "points": [a, b]}));
            r["curves"].as_array().unwrap().iter().map(|c| c["curve"].clone()).collect()
        };
        // an incomplete pick set gives no curves rather than an error
        let none = call(&mut s, "sketch_make", json!({"tool": "rectangle", "points": [[0, 0]]}));
        assert!(none["curves"].as_array().unwrap().is_empty());
        let mut curves = rect(&mut s, [0.0, 0.0], [6000.0, 4000.0]);
        assert_eq!(curves.len(), 4);
        curves.extend(rect(&mut s, [1000.0, 1000.0], [2000.0, 2000.0]));
        let check = call(&mut s, "sketch_check", json!({"curves": curves}));
        assert_eq!(check["ok"], true);
        assert_eq!(check["loops"], 2);
        // an open sketch reports where it fails
        let open = call(&mut s, "sketch_check", json!({"curves": curves[..3].to_vec()}));
        assert_eq!(open["ok"], false);
        let id = call(&mut s, "add_floor_sketch", json!({"type_id": ft, "level_id": lvl, "curves": curves}))["id"].as_u64().unwrap();
        let got = call(&mut s, "floor_sketch", json!({"id": id}));
        assert_eq!(got["curves"].as_array().unwrap().len(), 8);
        // the opening is cut from the plan area
        let plan = call(&mut s, "plan", json!({"level_id": lvl}));
        let f = plan["floors"].as_array().unwrap().iter().find(|f| f["id"].as_u64() == Some(id)).unwrap();
        assert_eq!(f["rings"].as_array().unwrap().len(), 2);
        // a slope arrow is stored and edit round trips
        let slope = json!({"tail": {"x": 0, "y": 0}, "head": {"x": 6000, "y": 0}, "spec": {"by": "slope", "tail_offset_mm": 0, "percent": 2}});
        call(&mut s, "set_floor_sketch", json!({"id": id, "curves": got["curves"].as_array().unwrap().iter().map(|c| c["curve"].clone()).collect::<Vec<_>>(), "slope": slope}));
        let again = call(&mut s, "floor_sketch", json!({"id": id}));
        assert_eq!(again["slope"]["spec"]["percent"], 2.0);
        // Area is the sloped top face: the plan area (24 m² less the 1 m² opening) times sqrt(1 + 0.02²)
        let area = call(&mut s, "describe", json!({"id": id}))["groups"].as_array().unwrap().iter().flat_map(|g| g["rows"].as_array().unwrap().clone()).find(|r| r["label"] == "Area").unwrap()["raw"].as_f64().unwrap();
        assert!((area - 23.0 * (1.0f64 + 0.0004).sqrt()).abs() < 0.001, "{area}");
        // modify tools return replacement curves
        let off = call(&mut s, "sketch_edit", json!({"op": "offset", "curve": curves[0], "towards": [3000, 2000], "dist": 100}));
        assert_eq!(off["curves"].as_array().unwrap().len(), 1);
        let mv = call(&mut s, "sketch_edit", json!({"op": "transform", "kind": "move", "dx": 10, "dy": 0, "curves": [curves[0]]}));
        assert_eq!(mv["curves"][0]["curve"]["a"]["x"], 10.0);
    }

    #[test]
    fn draw_edit_undo_through_the_api() {
        let mut s = Session::new();
        let info = call(&mut s, "doc_info", json!({}));
        let lvl = info["levels"][0]["id"].as_u64().unwrap();
        let wt = info["wall_types"][1]["id"].as_u64().unwrap();
        let w = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [6000, 0]}))["id"].as_u64().unwrap();
        call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [6000, 0], "end": [6000, 4000], "height_mm": 3000}));

        let plan = call(&mut s, "plan", json!({"level_id": lvl}));
        assert_eq!(plan["walls"].as_array().unwrap().len(), 2);
        let scene = call(&mut s, "scene", json!({}));
        // a wall is one mesh per layer, all carrying the wall's id
        let mut ids: Vec<u64> = scene["meshes"].as_array().unwrap().iter().map(|m| m["id"].as_u64().unwrap()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 2);
        assert!(scene["meshes"].as_array().unwrap().len() > 2);

        let d = call(&mut s, "describe", json!({"id": w}));
        assert_eq!(d["kind"], "Wall");
        assert!(d["title"].as_str().unwrap().contains("Brick Veneer"));

        call(&mut s, "set_wall_height", json!({"id": w, "height_mm": 3300}));
        assert_eq!(call(&mut s, "describe", json!({"id": w}))["height_mm"], 3300.0);
        assert_eq!(call(&mut s, "doc_info", json!({}))["undo"], "Change wall height");
        call(&mut s, "undo", json!({}));
        assert_eq!(call(&mut s, "describe", json!({"id": w}))["height_mm"], 2700.0);

        assert!(s.handle("add_wall", &json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [0, 0]})).is_err());
        assert!(s.handle("nope", &json!({})).is_err());
    }

    #[test]
    fn schedule_uses_the_formula_engine() {
        let mut s = Session::new();
        let info = call(&mut s, "doc_info", json!({}));
        let lvl = info["levels"][0]["id"].as_u64().unwrap();
        let wt = info["wall_types"][3]["id"].as_u64().unwrap();
        let ft = info["floor_types"][0]["id"].as_u64().unwrap();
        // 10 m wall x 2.7 m = 27 m2, floor 5 x 4 = 20 m2
        call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [10000, 0]}));
        call(&mut s, "add_floor", json!({"type_id": ft, "level_id": lvl, "points": [[0, 0], [5000, 0], [5000, 4000], [0, 4000]]}));
        let r = call(&mut s, "schedule", json!({"wall_rate": 200, "floor_rate": 150}));
        assert_eq!(r["walls"]["rows"][0][5], "5400"); // 27 * 200
        assert_eq!(r["floors"]["rows"][0][3], "3000"); // 20 * 150
        assert_eq!(r["walls"]["totals"][5], "5400");
        assert_eq!(r["total_cost"], "8400");
    }

    #[test]
    fn save_and_open_through_the_api() {
        let mut s = Session::new();
        let info = call(&mut s, "doc_info", json!({}));
        let (lvl, wt) = (info["levels"][0]["id"].as_u64().unwrap(), info["wall_types"][0]["id"].as_u64().unwrap());
        call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [3000, 0]}));
        assert_eq!(call(&mut s, "doc_info", json!({}))["dirty"], true);
        let dir = std::env::temp_dir().join(format!("openarch-api-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.oab");
        call(&mut s, "save", json!({"path": path.to_string_lossy()}));
        assert_eq!(call(&mut s, "doc_info", json!({}))["dirty"], false);
        let mut s2 = Session::new();
        call(&mut s2, "open", json!({"path": path.to_string_lossy()}));
        assert_eq!(call(&mut s2, "plan", json!({"level_id": lvl}))["walls"].as_array().unwrap().len(), 1);
        std::fs::remove_dir_all(dir).ok();
    }

    fn join_text(s: &mut Session, wall: u64) -> String {
        let d = call(s, "describe", json!({"id": wall}));
        let g = d["groups"].as_array().unwrap().iter().find(|g| g["name"] == "Joins").unwrap();
        g["rows"][0]["value"].as_str().unwrap().to_string()
    }

    #[test]
    fn join_configuration_reports_kinds_and_locks_t_joins_to_butt() {
        let mut s = Session::new();
        let info = call(&mut s, "doc_info", json!({}));
        let (lvl, wt) = (info["levels"][0]["id"].as_u64().unwrap(), info["wall_types"][3]["id"].as_u64().unwrap());
        let a = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [4000, 0]}))["id"].as_u64().unwrap();
        let b = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [4000, 0], "end": [4000, 3000]}))["id"].as_u64().unwrap();
        // corner: all three kinds available, previous/next apply to butt and square off but not miter
        let ji = call(&mut s, "wall_join_info", json!({"id": a, "end": 1}));
        assert_eq!(ji["kind"], "butt");
        assert_eq!(ji["steps"], 2);
        assert!(ji["kinds"].as_array().unwrap().iter().all(|k| k["enabled"] == true));
        call(&mut s, "set_wall_join", json!({"id": a, "end": 1, "kind": "miter"}));
        let ji = call(&mut s, "wall_join_info", json!({"id": a, "end": 1}));
        assert_eq!((ji["kind"].as_str(), ji["steps"].as_u64()), (Some("miter"), Some(0)));
        // a wall ending on the face of another is a T join: butt only, host reported
        let t = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [2000, 3000], "end": [2000, 30]}))["id"].as_u64().unwrap();
        let ji = call(&mut s, "wall_join_info", json!({"id": t, "end": 1}));
        assert_eq!(ji["mid"].as_u64(), Some(a));
        assert_eq!(ji["kind"], "butt");
        assert_eq!(ji["editable"], false);
        let enabled: Vec<&str> = ji["kinds"].as_array().unwrap().iter().filter(|k| k["enabled"] == true).map(|k| k["kind"].as_str().unwrap()).collect();
        assert_eq!(enabled, ["butt"]);
        // disallowing the join frees the end
        call(&mut s, "set_wall_join", json!({"id": t, "end": 1, "allowed": false}));
        assert!(call(&mut s, "wall_join_info", json!({"id": t, "end": 1}))["mid"].is_null());
        let _ = b;
    }

    #[test]
    fn join_tool_can_step_through_options_and_survive_save() {
        let mut s = Session::new();
        let info = call(&mut s, "doc_info", json!({}));
        let (lvl, wt) = (info["levels"][0]["id"].as_u64().unwrap(), info["wall_types"][3]["id"].as_u64().unwrap());
        let a = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [4000, 0]}))["id"].as_u64().unwrap();
        let b = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [4000, 0], "end": [4000, 3000]}))["id"].as_u64().unwrap();
        let ji = call(&mut s, "wall_join_info", json!({"id": a, "end": 1}));
        assert_eq!(ji["walls"].as_array().unwrap().len(), 2);
        assert_eq!(ji["options"].as_array().unwrap().len(), 5);
        assert_eq!(ji["current"], 0); // butt, older wall through
        // step to option 2 (butt, b through), then option 3 (miter)
        for want in [1usize, 2] {
            let opts = call(&mut s, "wall_join_info", json!({"id": a, "end": 1}))["options"].clone();
            let o = &opts[want];
            let mut args = json!({"id": a, "end": 1, "kind": o["kind"]});
            if !o["through"].is_null() {
                args["through"] = o["through"].clone();
            }
            call(&mut s, "set_wall_join", args);
            assert_eq!(call(&mut s, "wall_join_info", json!({"id": b, "end": 0}))["current"], want);
        }
        // disallow, then check the plan flags and the properties panel text
        call(&mut s, "set_wall_join", json!({"id": b, "end": 0, "allowed": false, "cleanup": "dont_clean"}));
        let plan = call(&mut s, "plan", json!({"level_id": lvl}));
        assert!(plan["walls"].as_array().unwrap().iter().all(|w| w["dont_clean"] == true));
        assert_eq!(join_text(&mut s, b), "Not allowed");
        // settings are saved
        let dir = std::env::temp_dir().join(format!("openarch-join-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("j.oab");
        call(&mut s, "save", json!({"path": path.to_string_lossy()}));
        let mut s2 = Session::new();
        call(&mut s2, "open", json!({"path": path.to_string_lossy()}));
        assert_eq!(join_text(&mut s2, b), "Not allowed");
        std::fs::remove_dir_all(dir).ok();
    }

    fn setup() -> (Session, u64, u64, u64) {
        let mut s = Session::new();
        let info = call(&mut s, "doc_info", json!({}));
        let (lvl, wt) = (info["levels"][0]["id"].as_u64().unwrap(), info["wall_types"][3]["id"].as_u64().unwrap());
        let view = info["views"][0]["id"].as_u64().unwrap();
        (s, lvl, wt, view)
    }

    #[test]
    fn overlapping_walls_warn_when_drawn_as_shapes_curved_moved_or_copied() {
        let (mut s, lvl, wt, _) = setup();
        let warned = |r: &Value| r["warning"].as_str().is_some_and(|w| w.contains("overlaps another wall"));
        let a = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [6000, 0]}));
        assert!(!warned(&a));
        // a rectangle with one side along the first wall
        let r = call(&mut s, "add_walls", json!({"type_id": wt, "level_id": lvl, "segments": [[[2000, 0], [4000, 0]], [[4000, 0], [4000, 3000]], [[4000, 3000], [2000, 3000]], [[2000, 3000], [2000, 0]]]}));
        assert!(warned(&r), "{r}");
        // a wall moved onto another, and one copied where it stands
        let b = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 8000], "end": [3000, 8000]}))["id"].as_u64().unwrap();
        let m = call(&mut s, "transform", json!({"ids": [b], "kind": "move", "dx": 1000, "dy": -8000}));
        assert!(warned(&m), "{m}");
        call(&mut s, "undo", json!({}));
        let c = call(&mut s, "transform", json!({"ids": [b], "kind": "move", "dx": 0, "dy": 500, "copy": true}));
        assert!(!warned(&c), "500 apart is not an overlap: {c}");
        // the same arc drawn twice, and a shorter arc on the same circle
        let arc = json!({"type": "arc", "start": {"x": 23000, "y": 0}, "end": {"x": 20000, "y": 3000}, "centre": {"x": 20000, "y": 0}, "ccw": true});
        assert!(!warned(&call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "curve": arc}))));
        let r = call(&mut s, "add_walls", json!({"type_id": wt, "level_id": lvl, "segments": [{"curve": {"type": "arc", "start": {"x": 22121.32, "y": 2121.32}, "end": {"x": 20000, "y": 3000}, "centre": {"x": 20000, "y": 0}, "ccw": true}}]}));
        assert!(warned(&r), "{r}");
        // a concentric arc 100 out does not
        let r = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "curve": {"type": "arc", "start": {"x": 23100, "y": 0}, "end": {"x": 20000, "y": 3100}, "centre": {"x": 20000, "y": 0}, "ccw": true}}));
        assert!(!warned(&r), "{r}");
        // an existing wall demolished in New Construction and its replacement built in the same place
        s.doc.ensure_phasing().unwrap();
        let phases: Vec<u64> = s.doc.phasing().unwrap().1.phases.iter().map(|p| p.id).collect();
        let old = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 20000], "end": [5000, 20000]}))["id"].as_u64().unwrap();
        s.doc.set_element_phases(&[old], Some(phases[0]), Some(Some(phases[1]))).unwrap();
        let r = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 20000], "end": [5000, 20000]}));
        let new = r["id"].as_u64().unwrap();
        s.doc.set_element_phases(&[new], Some(phases[1]), Some(None)).unwrap();
        assert_eq!(s.doc.wall_overlap(new), None);
        // while both stand it does
        s.doc.set_element_phases(&[old], None, Some(None)).unwrap();
        assert!(s.doc.wall_overlap(new).is_some());
        // Review Warnings lists each overlapping pair once, with both walls
        let w = call(&mut s, "review_warnings", json!({}));
        let pairs: Vec<Vec<u64>> = w["warnings"].as_array().unwrap().iter().filter(|x| x["message"].as_str().unwrap().contains("overlap")).map(|x| x["ids"].as_array().unwrap().iter().map(|i| i.as_u64().unwrap()).collect()).collect();
        assert!(pairs.iter().any(|p| p.contains(&old) && p.contains(&new)), "{w}");
        assert_eq!(pairs.iter().filter(|p| p.contains(&old) && p.contains(&new)).count(), 1);
        assert_eq!(pairs.len(), 3, "the rectangle's side, the two arcs, and these: {w}");
        assert!(w["warnings"][0]["labels"][0].as_str().unwrap().starts_with("Wall: "));
    }

    #[test]
    fn round_dimensions_preview_place_and_follow_a_curved_wall_over_the_api() {
        let mut s = Session::new();
        let info = call(&mut s, "doc_info", json!({}));
        let lvl = info["levels"][0]["id"].as_u64().unwrap();
        let wt = info["wall_types"].as_array().unwrap().iter().find(|t| t["name"] == "Brick Veneer").unwrap()["id"].as_u64().unwrap();
        let view = info["views"].as_array().unwrap().iter().find(|v| v["kind"] == "plan").map(|v| v["id"].as_u64().unwrap()).unwrap_or_else(|| call(&mut s, "doc_info", json!({}))["views"][0]["id"].as_u64().unwrap());
        let w = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "curve": {"type": "arc", "start": {"x": 4000, "y": 0}, "end": {"x": 0, "y": 4000}, "centre": {"x": 0, "y": 0}, "ccw": true}, "height_mm": 2700}))["id"].as_u64().unwrap();
        let cands = call(&mut s, "dimension_candidates", json!({"view_id": view, "point": [2828, 2828], "tol": 150, "settings": {"wall_ref": "centreline"}, "want": "arc"}));
        let c = &cands["candidates"][0];
        assert!(c["arc"].is_array(), "{cands}");
        let refs = json!([{"spec": c["spec"], "pick": [2828, 2828]}]);
        let ghost = call(&mut s, "preview_dimension", json!({"view_id": view, "kind": "radial", "refs": refs, "line_point": [1414, 1414]}));
        assert_eq!(ghost["dimension"]["segments"][0]["text"], "R4000");
        assert!(call(&mut s, "plan", json!({"view_id": view}))["dimensions"].as_array().unwrap().is_empty(), "a preview stores nothing");
        let d = call(&mut s, "add_dimension", json!({"view_id": view, "kind": "diameter", "refs": refs, "line_point": [1414, 1414]}))["id"].as_u64().unwrap();
        let moved = call(&mut s, "preview_dimension", json!({"id": d, "line_point": [-1000, 3000]}));
        assert_eq!(moved["dimension"]["segments"][0]["text"], "\u{00D8}8000");
        let plan = call(&mut s, "plan", json!({"view_id": view}));
        let dim = &plan["dimensions"][0];
        assert_eq!(dim["kind"], "diameter");
        assert!(dim["round"]["line"].is_array() && dim["type"]["tick"].is_string());
        assert!(s.handle("add_dimension", &json!({"view_id": view, "kind": "angular", "refs": refs, "line_point": [0, 0]})).is_err(), "one curved reference is not an angle");
        call(&mut s, "delete", json!({"ids": [w]}));
        assert!(call(&mut s, "plan", json!({"view_id": view}))["dimensions"].as_array().unwrap().is_empty());
    }

    #[test]
    fn dimensions_in_a_section_measure_levels_walls_and_tops_and_move_them() {
        let (mut s, lvl, wt, _) = setup();
        for (a, b) in [([0, 0], [8000, 0]), ([8000, 0], [8000, 6000]), ([8000, 6000], [0, 6000]), ([0, 6000], [0, 0])] {
            call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": a, "end": b, "height": 2700.0}));
        }
        let sv = call(&mut s, "add_section", json!({"level_id": lvl, "start": [-1000, 3000], "end": [9000, 3000]}))["view_id"].as_u64().unwrap();
        let data = call(&mut s, "elevation", json!({"view_id": sv}));
        // a section now offers reference lines: the faces of the two walls it cuts, and their tops
        let refs = data["refs"].as_array().unwrap().clone();
        let faces: Vec<&Value> = refs.iter().filter(|r| r["vertical"] == true && r["key"].as_str().unwrap().starts_with("w:")).collect();
        assert!(faces.len() >= 4, "{refs:?}");
        let (left, right) = (faces.iter().min_by(|a, b| a["pos"].as_f64().unwrap().total_cmp(&b["pos"].as_f64().unwrap())).unwrap(), faces.iter().max_by(|a, b| a["pos"].as_f64().unwrap().total_cmp(&b["pos"].as_f64().unwrap())).unwrap());
        let er = |r: &Value| json!({"spec": {"kind": "elev", "id": r["id"], "key": r["key"]}});
        let d = call(&mut s, "add_dimension", json!({"view_id": sv, "kind": "aligned", "refs": [er(left), er(right)], "line_point": [4000, 3500]}))["id"].as_u64().unwrap();
        let dims = call(&mut s, "elevation", json!({"view_id": sv}))["dimensions"].clone();
        let width = dims[0]["segments"][0]["value_mm"].as_f64().unwrap();
        assert!((width - (right["pos"].as_f64().unwrap() - left["pos"].as_f64().unwrap())).abs() < 0.5 && width > 7000.0, "{dims}");
        // round kinds stay in plans
        assert!(s.handle("add_dimension", &json!({"view_id": sv, "kind": "radial", "refs": [er(left)], "line_point": [0, 0]})).is_err());
        // a level to the top of a wall: typing the value changes the wall's height only
        let wall = left["id"].as_u64().unwrap();
        let top = refs.iter().find(|r| r["id"].as_u64() == Some(wall) && r["key"] == "top").unwrap();
        let t = call(&mut s, "add_dimension", json!({"view_id": sv, "kind": "aligned", "refs": [{"spec": {"kind": "level", "id": lvl}}, er(top)], "line_point": [-500, 1000]}))["id"].as_u64().unwrap();
        call(&mut s, "set_dimension_value", json!({"id": t, "segment": 0, "value": 3000}));
        let w = call(&mut s, "describe", json!({"id": wall}));
        let z = call(&mut s, "elevation", json!({"view_id": sv}))["refs"].as_array().unwrap().iter().find(|r| r["id"].as_u64() == Some(wall) && r["key"] == "top").unwrap()["pos"].as_f64().unwrap();
        let base = call(&mut s, "elevation", json!({"view_id": sv}))["refs"].as_array().unwrap().iter().find(|r| r["id"].as_u64() == Some(wall) && r["key"] == "bottom").unwrap()["pos"].as_f64().unwrap();
        assert!((z - base - 3000.0).abs() < 0.5, "top {z} base {base} {w}");
        // locked: the width between the two cut walls holds, so moving the right wall drags the left one along
        call(&mut s, "patch_dimension", json!({"id": d, "patch": {"segments": [{"index": 0, "locked": true}]}}));
        let pos = |s: &mut Session, r: &Value| call(s, "elevation", json!({"view_id": sv}))["refs"].as_array().unwrap().iter().find(|x| x["id"] == r["id"] && x["key"] == r["key"]).unwrap()["pos"].as_f64().unwrap();
        let l0 = pos(&mut s, left);
        call(&mut s, "transform", json!({"kind": "move", "ids": [right["id"]], "dx": 300, "dy": 0}));
        let l1 = pos(&mut s, left);
        assert!(((l1 - l0).abs() - 300.0).abs() < 0.5, "the left wall followed: {l0} -> {l1}");
        let held = call(&mut s, "elevation", json!({"view_id": sv}))["dimensions"].as_array().unwrap().iter().find(|x| x["id"].as_u64() == Some(d)).unwrap()["segments"][0]["value_mm"].as_f64().unwrap();
        assert!((held - width).abs() < 0.5);
        // undo takes the move and what the lock did back together
        call(&mut s, "undo", json!({}));
        assert!((pos(&mut s, left) - l0).abs() < 0.5);
        let _ = d;
    }

    #[test]
    fn spot_elevations_in_a_section_stand_on_lines_and_follow_them() {
        let (mut s, lvl, wt, _) = setup();
        let w = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [0, 6000], "height": 2700.0}))["id"].as_u64().unwrap();
        let sv = call(&mut s, "add_section", json!({"level_id": lvl, "start": [-1000, 3000], "end": [3000, 3000]}))["view_id"].as_u64().unwrap();
        let u = call(&mut s, "elevation", json!({"view_id": sv}))["refs"].as_array().unwrap().iter().find(|r| r["id"].as_u64() == Some(w) && r["key"] == "top").unwrap()["lo"].as_f64().unwrap() + 50.0;
        let hits = call(&mut s, "spot_surfaces", json!({"view_id": sv, "point": [u, 2690], "tol": 40}));
        let top = hits["surfaces"].as_array().unwrap().iter().find(|h| h["host"].as_u64() == Some(w)).cloned().expect("the wall top is under the cursor");
        assert_eq!(top["surface"], "top");
        assert!(s.handle("add_spot", &json!({"view_id": sv, "kind": "slope", "target": [u, 2700], "host": w, "surface": "top", "shoulder": [500, 400]})).is_err(), "slopes stay in plans");
        let sp = call(&mut s, "add_spot", json!({"view_id": sv, "kind": "elevation", "target": [u, 2690], "host": w, "surface": "top", "shoulder": [500, 400]}))["id"].as_u64().unwrap();
        let read = |s: &mut Session| { let e = call(s, "elevation", json!({"view_id": sv})); let x = e["spots"].as_array().unwrap().iter().find(|x| x["id"].as_u64() == Some(sp)).unwrap().clone(); x };
        let first = read(&mut s);
        assert_eq!(first["value"].as_f64(), Some(2700.0), "{first}");
        assert_eq!(first["target"][1].as_f64(), Some(2700.0), "the point sits on the line");
        call(&mut s, "patch_wall", json!({"id": w, "patch": {"height_mm": 3100.0}}));
        let later = read(&mut s);
        assert!(later["value"].as_f64() == Some(3100.0) && later["target"][1].as_f64() == Some(3100.0), "{later}");
        // moving the wall across the view carries the spot with it
        call(&mut s, "transform", json!({"ids": [w], "kind": "move", "dx": 200.0, "dy": 0.0}));
        assert!((read(&mut s)["target"][0].as_f64().unwrap() - (u + 200.0)).abs() < 0.5);
    }

    #[test]
    fn global_parameters_drive_and_report_dimensions_and_set_family_values() {
        let (mut s, lvl, wt, view) = setup();
        let mut walls = vec![];
        for x in [0, 3000, 6000] {
            walls.push(call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [x, 0], "end": [x, 5000], "height": 2700.0}))["id"].as_u64().unwrap());
        }
        let r = |w: u64| json!({"spec": {"kind": "wall", "id": w, "offset": 0.0}, "pick": [0, 2500]});
        let seg = |s: &mut Session, d: u64, k: usize| -> Value {
            let plan = call(s, "plan", json!({"view_id": view}));
            plan["dimensions"].as_array().unwrap().iter().find(|x| x["id"].as_u64() == Some(d)).unwrap()["segments"][k].clone()
        };
        let globals = |s: &mut Session| call(s, "global_params", json!({}))["params"].as_array().unwrap().clone();
        let value = |s: &mut Session, id: u64| globals(s).iter().find(|g| g["id"].as_u64() == Some(id)).unwrap()["value"].as_f64().unwrap();

        // driving: the dimension takes the value at once, the text shows the name and the value
        let cw = call(&mut s, "add_global_param", json!({"name": "Corridor Width", "kind": "length", "value": 1800}))["id"].as_u64().unwrap();
        assert!(s.handle("add_global_param", &json!({"name": "corridor width", "kind": "length"})).is_err(), "names are unique");
        let d1 = call(&mut s, "add_dimension", json!({"view_id": view, "kind": "aligned", "refs": [r(walls[0]), r(walls[1])], "line_point": [1500, 6000]}))["id"].as_u64().unwrap();
        call(&mut s, "label_dimension", json!({"id": d1, "segment": 0, "param": cw}));
        let s0 = seg(&mut s, d1, 0);
        assert!((s0["value_mm"].as_f64().unwrap() - 1800.0).abs() < 0.5 && s0["text"] == "Corridor Width = 1800" && s0["param"].as_u64() == Some(cw), "{s0}");
        // the type can hide the value
        // changing the parameter moves the geometry; typing into the labelled segment changes the parameter
        call(&mut s, "patch_global_param", json!({"id": cw, "patch": {"value": 2000}}));
        assert!((seg(&mut s, d1, 0)["value_mm"].as_f64().unwrap() - 2000.0).abs() < 0.5);
        call(&mut s, "set_dimension_value", json!({"id": d1, "segment": 0, "value": 2200}));
        assert!((value(&mut s, cw) - 2200.0).abs() < 0.5 && (seg(&mut s, d1, 0)["value_mm"].as_f64().unwrap() - 2200.0).abs() < 0.5);
        // the label holds like a lock: moving one wall takes the other with it
        call(&mut s, "transform", json!({"kind": "move", "ids": [walls[0]], "dx": -500, "dy": 0}));
        assert!((seg(&mut s, d1, 0)["value_mm"].as_f64().unwrap() - 2200.0).abs() < 0.5);
        // undo takes the parameter change back with the geometry
        call(&mut s, "undo", json!({}));
        call(&mut s, "undo", json!({}));
        assert!((value(&mut s, cw) - 2000.0).abs() < 0.5 && (seg(&mut s, d1, 0)["value_mm"].as_f64().unwrap() - 2000.0).abs() < 0.5);

        // formulas: a chain over other globals; a cycle and a reporting input are refused
        let bw = call(&mut s, "add_global_param", json!({"name": "Building Width", "kind": "length", "value": 12000}))["id"].as_u64().unwrap();
        let half = call(&mut s, "add_global_param", json!({"name": "Half", "kind": "length", "formula": "[Building Width] / 2"}))["id"].as_u64().unwrap();
        assert!((value(&mut s, half) - 6000.0).abs() < 1e-6);
        call(&mut s, "patch_global_param", json!({"id": bw, "patch": {"value": 10000}}));
        assert!((value(&mut s, half) - 5000.0).abs() < 1e-6);
        assert!(s.handle("patch_global_param", &json!({"id": bw, "patch": {"formula": "Half * 2"}})).is_err(), "a cycle is refused");
        assert!(s.handle("patch_global_param", &json!({"id": half, "patch": {"value": 3}})).is_err(), "a formula's value cannot be typed");

        // multi-segment: the same parameter on both segments makes them equal
        let d2 = call(&mut s, "add_dimension", json!({"view_id": view, "kind": "aligned", "refs": [r(walls[0]), r(walls[1]), r(walls[2])], "line_point": [1500, 7000]}))["id"].as_u64().unwrap();
        let bay = call(&mut s, "add_global_param", json!({"name": "Bay", "kind": "length", "value": 2500}))["id"].as_u64().unwrap();
        // the first wall pair is held by Corridor Width, so put the bay on the second and check it took
        call(&mut s, "label_dimension", json!({"id": d2, "segment": 1, "param": bay}));
        assert!((seg(&mut s, d2, 1)["value_mm"].as_f64().unwrap() - 2500.0).abs() < 0.5);
        assert!(s.handle("label_dimension", &json!({"id": d2, "segment": 0, "param": bay})).is_err(), "Corridor Width and Bay disagree on the first bay");

        // reporting: reads the one segment it labels, follows the geometry, cannot be typed, cannot be in a formula
        let span = call(&mut s, "add_global_param", json!({"name": "Span", "kind": "length", "reporting": true}))["id"].as_u64().unwrap();
        assert!(s.handle("label_dimension", &json!({"id": d2, "segment": 0, "param": span})).is_err(), "reporting needs a single segment");
        let d3 = call(&mut s, "add_dimension", json!({"view_id": view, "kind": "aligned", "refs": [r(walls[1]), r(walls[2])], "line_point": [4500, 8000]}))["id"].as_u64().unwrap();
        call(&mut s, "label_dimension", json!({"id": d3, "segment": 0, "param": span}));
        assert!((value(&mut s, span) - 2500.0).abs() < 0.5);
        call(&mut s, "patch_global_param", json!({"id": bay, "patch": {"value": 2700}}));
        assert!((value(&mut s, span) - 2700.0).abs() < 0.5, "the reporting parameter followed");
        assert!(s.handle("patch_global_param", &json!({"id": span, "patch": {"value": 10}})).is_err());
        assert!(s.handle("patch_global_param", &json!({"id": half, "patch": {"formula": "Span / 2"}})).is_err());
        // unlabel: the reporting value stays
        call(&mut s, "label_dimension", json!({"id": d3, "segment": 0, "param": null}));
        assert!((value(&mut s, span) - 2700.0).abs() < 0.5);

        // switching a parameter's mode lets go of its labels
        call(&mut s, "patch_global_param", json!({"id": bay, "patch": {"reporting": true}}));
        assert!(seg(&mut s, d2, 1)["param"].is_null());
        // deleting a global lets go of its labels and leaves the geometry
        call(&mut s, "delete_global_param", json!({"id": cw}));
        let left = seg(&mut s, d1, 0);
        assert!(left["param"].is_null() && (left["value_mm"].as_f64().unwrap() - 2000.0).abs() < 0.5);

        // Properties: a label picked there, and the type showing the name alone
        let gap = call(&mut s, "add_global_param", json!({"name": "Gap", "kind": "length", "value": 2600}))["id"].as_u64().unwrap();
        let props = call(&mut s, "describe", json!({"id": d3}));
        assert!(props.to_string().contains("Label"), "{props}");
        call(&mut s, "patch_dimension", json!({"id": d3, "patch": {"labels": [{"index": 0, "param": gap}]}}));
        assert_eq!(seg(&mut s, d3, 0)["text"], "Gap = 2600");
        call(&mut s, "patch_dimension", json!({"id": d3, "patch": {"show_label_value": false}}));
        assert_eq!(seg(&mut s, d3, 0)["text"], "Gap");
        // a family type's parameter takes a global's value, follows it, and cannot be typed while it does
        let info = call(&mut s, "doc_info", json!({}));
        let door = info["family_types"].as_array().unwrap().iter().find(|t| t["label"] == "Single Flush Door - Metal Frame: 820 x 2040").unwrap()["id"].as_u64().unwrap();
        let sdw = call(&mut s, "add_global_param", json!({"name": "Standard Door Width", "kind": "length", "value": 900}))["id"].as_u64().unwrap();
        let props = call(&mut s, "describe_type", json!({"id": door}));
        assert!(props.to_string().contains("\"associate\""), "type rows offer the association");
        call(&mut s, "associate_global", json!({"id": door, "param": "Width", "global": sdw}));
        let width = |s: &mut Session| call(s, "describe_type", json!({"id": door}))["groups"].as_array().unwrap().iter().flat_map(|g| g["rows"].as_array().unwrap().clone()).find(|r| r["label"] == "Width").unwrap();
        let w = width(&mut s);
        assert!(w["raw"].as_f64() == Some(900.0) && w["global"]["name"] == "Standard Door Width" && w["kind"] == "ro", "{w}");
        call(&mut s, "patch_global_param", json!({"id": sdw, "patch": {"value": 1000}}));
        assert_eq!(width(&mut s)["raw"].as_f64(), Some(1000.0));
        assert!(s.handle("patch_family_type", &json!({"id": door, "patch": {"values": {"Width": 700.0}}})).is_err());
        call(&mut s, "associate_global", json!({"id": door, "param": "Width", "global": null}));
        call(&mut s, "patch_family_type", json!({"id": door, "patch": {"values": {"Width": 700.0}}}));
    }

    #[test]
    fn round_dimensions_take_typed_values_locks_and_labels() {
        let mut s = Session::new();
        let info = call(&mut s, "doc_info", json!({}));
        let lvl = info["levels"][0]["id"].as_u64().unwrap();
        let wt = info["wall_types"].as_array().unwrap().iter().find(|t| t["name"] == "Brick Veneer").unwrap()["id"].as_u64().unwrap();
        let view = info["views"][0]["id"].as_u64().unwrap();
        let text = |s: &mut Session, d: u64| -> (String, f64) {
            let plan = call(s, "plan", json!({"view_id": view}));
            let x = plan["dimensions"].as_array().unwrap().iter().find(|x| x["id"].as_u64() == Some(d)).unwrap()["segments"][0].clone();
            (x["text"].as_str().unwrap().to_string(), x["value_mm"].as_f64().unwrap())
        };
        // a radius typed in changes the curved wall about its centre
        let w = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "curve": {"type": "arc", "start": {"x": 4000, "y": 0}, "end": {"x": 0, "y": 4000}, "centre": {"x": 0, "y": 0}, "ccw": true}, "height_mm": 2700}))["id"].as_u64().unwrap();
        let arc = json!([{"spec": {"kind": "wall", "id": w, "offset": 0.0}, "pick": [2828, 2828]}]);
        let r = call(&mut s, "add_dimension", json!({"view_id": view, "kind": "radial", "refs": arc, "line_point": [1414, 1414]}))["id"].as_u64().unwrap();
        call(&mut s, "set_dimension_value", json!({"id": r, "segment": 0, "value": 5000}));
        assert!((text(&mut s, r).1 - 5000.0).abs() < 0.5, "{:?}", text(&mut s, r));
        let dia = call(&mut s, "add_dimension", json!({"view_id": view, "kind": "diameter", "refs": arc, "line_point": [-1000, 3000]}))["id"].as_u64().unwrap();
        call(&mut s, "set_dimension_value", json!({"id": dia, "segment": 0, "value": 9000}));
        assert!((text(&mut s, r).1 - 4500.0).abs() < 0.5);
        // a locked radius refuses an edit that would change it, and takes a typed value
        call(&mut s, "patch_dimension", json!({"id": r, "patch": {"segments": [{"index": 0, "locked": true}]}}));
        assert!(s.handle("set_dimension_value", &json!({"id": dia, "segment": 0, "value": 7000})).is_err(), "the locked radius holds");
        call(&mut s, "set_dimension_value", json!({"id": r, "segment": 0, "value": 4200}));
        assert!((text(&mut s, dia).1 - 8400.0).abs() < 0.5);
        // an angle typed in turns the second line about the apex
        let a = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [10000, 0], "end": [16000, 0], "height": 2700.0}))["id"].as_u64().unwrap();
        let b = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [10000, 0], "end": [10000, 6000], "height": 2700.0}))["id"].as_u64().unwrap();
        let line = |w: u64, p: [f64; 2]| json!({"spec": {"kind": "wall", "id": w, "offset": 0.0}, "pick": p});
        let ang = call(&mut s, "add_dimension", json!({"view_id": view, "kind": "angular", "refs": [line(a, [13000.0, 0.0]), line(b, [10000.0, 3000.0])], "line_point": [1500, 1500]}))["id"].as_u64().unwrap();
        assert!((text(&mut s, ang).1 - 90.0).abs() < 0.01);
        call(&mut s, "set_dimension_value", json!({"id": ang, "segment": 0, "value": 60}));
        assert!((text(&mut s, ang).1 - 60.0).abs() < 0.01, "{:?}", text(&mut s, ang));
        // an angle parameter labels it; a length does not
        let g = call(&mut s, "add_global_param", json!({"name": "Splay", "kind": "angle", "value": 45}))["id"].as_u64().unwrap();
        let len = call(&mut s, "add_global_param", json!({"name": "Long", "kind": "length", "value": 4000}))["id"].as_u64().unwrap();
        assert!(s.handle("label_dimension", &json!({"id": ang, "segment": 0, "param": len})).is_err());
        call(&mut s, "label_dimension", json!({"id": ang, "segment": 0, "param": g}));
        let (t, v) = text(&mut s, ang);
        assert!((v - 45.0).abs() < 0.01 && t.starts_with("Splay = 45"), "{t} {v}");
        // the label holds the angle: turning the first wall on its own is refused
        assert!(s.handle("transform", &json!({"kind": "rotate", "ids": [a], "cx": 10000, "cy": 0, "angle_deg": 10})).is_err());
        // a length parameter on the radius drives the wall
        call(&mut s, "patch_dimension", json!({"id": r, "patch": {"segments": [{"index": 0, "locked": false}]}}));
        call(&mut s, "label_dimension", json!({"id": r, "segment": 0, "param": len}));
        assert!((text(&mut s, dia).1 - 8000.0).abs() < 0.5);
    }

    #[test]
    fn project_units_change_dimension_text_and_keep_through_project_information() {
        let (mut s, lvl, wt, view) = setup();
        let a = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [0, 5000], "height": 2700.0}))["id"].as_u64().unwrap();
        let b = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [12345, 0], "end": [12345, 5000], "height": 2700.0}))["id"].as_u64().unwrap();
        let r = |w: u64| json!({"spec": {"kind": "wall", "id": w, "offset": 0.0}, "pick": [0, 2500]});
        call(&mut s, "add_dimension", json!({"view_id": view, "kind": "aligned", "refs": [r(a), r(b)], "line_point": [6000, 6000]}));
        let txt = |s: &mut Session| call(s, "plan", json!({"view_id": view}))["dimensions"][0]["segments"][0]["text"].as_str().unwrap().to_string();
        assert_eq!(txt(&mut s), "12345");
        let mut u = call(&mut s, "project_units", json!({}));
        u["digit_grouping"] = json!(true);
        call(&mut s, "set_project_units", json!({ "units": u }));
        assert_eq!(txt(&mut s), "12,345");
        // Project Information leaves the units alone
        call(&mut s, "set_project_info", json!({ "info": { "name": "House" } }));
        assert_eq!(call(&mut s, "project_units", json!({}))["digit_grouping"], true);
        // a dimension type with its own format ignores them
        let tid = call(&mut s, "doc_info", json!({}))["dimension_types"][0]["id"].as_u64().unwrap();
        call(&mut s, "patch_dimension_type", json!({"id": tid, "patch": {"format": {"unit": "metres", "decimals": 2}}}));
        assert_eq!(txt(&mut s), "12.35");
        call(&mut s, "patch_dimension_type", json!({"id": tid, "patch": {"use_project_units": true}}));
        assert_eq!(txt(&mut s), "12,345");
        assert!(s.handle("set_project_units", &json!({ "units": { "angle_decimals": 12 } })).is_err());
    }

    #[test]
    fn material_tags_name_the_material_where_they_point() {
        let (mut s, lvl, wt, view) = setup();
        let w = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [5000, 0], "height": 2700.0}))["id"].as_u64().unwrap();
        let mats = s.doc.element_materials(w);
        assert!(!mats.is_empty());
        let m = mats.last().unwrap().clone();
        let id = call(&mut s, "add_material_tag", json!({ "view_id": view, "element_id": w, "point": [2500.0, 0.0], "material": m }))["id"].as_u64().unwrap();
        let plan = call(&mut s, "plan", json!({ "view_id": view }));
        let tag = plan["element_tags"].as_array().unwrap().iter().find(|t| t["id"].as_u64() == Some(id)).unwrap().clone();
        assert_eq!((tag["category"].as_str(), tag["point"]["x"].as_f64(), tag["leader"].as_bool()), (Some("Material Tags"), Some(2500.0), Some(true)));
        let desc = s.doc.material(&m).map(|x| if x.identity.description.is_empty() { x.name.clone() } else { x.identity.description.clone() }).unwrap();
        assert!(tag["labels"].to_string().contains(&desc), "{}", tag["labels"]);
        assert_eq!(call(&mut s, "describe", json!({ "id": id }))["title"], "Material Tag");
        // no material given: the wall's structural one; a bad name falls back too
        let id2 = call(&mut s, "add_material_tag", json!({ "view_id": view, "element_id": w, "point": [1000.0, 0.0], "material": "No Such" }))["id"].as_u64().unwrap();
        assert!(mats.contains(s.doc.element_tag(id2).unwrap().material.as_ref().unwrap()));
        // moved with its wall, the point goes too
        call(&mut s, "transform", json!({ "ids": [w, id], "kind": "move", "dx": 0.0, "dy": 1000.0 }));
        assert_eq!(s.doc.element_tag(id).unwrap().point, Some([2500.0, 1000.0]));
        // a level is not something a material tag goes on
        assert!(s.handle("add_material_tag", &json!({ "view_id": view, "element_id": lvl, "point": [0.0, 0.0] })).is_err());
    }

    #[test]
    fn strip_footings_go_under_walls_and_draw_in_plan_3d_and_elevation() {
        let (mut s, lvl, wt, view) = setup();
        let a = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [5000, 0], "height": 2700.0}))["id"].as_u64().unwrap();
        let b = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [5000, 0], "end": [5000, 4000], "height": 2700.0}))["id"].as_u64().unwrap();
        let ids = call(&mut s, "add_wall_foundations", json!({ "walls": [a, b] }))["ids"].clone();
        let f = ids[0].as_u64().unwrap();
        let plan = call(&mut s, "plan", json!({ "view_id": view }));
        assert_eq!((plan["wall_foundations"].as_array().unwrap().len(), plan["foundation_outline"].as_array().unwrap().len()), (2, 1));
        let props = call(&mut s, "describe", json!({ "id": f }));
        assert_eq!((props["category"].as_str(), props["target"]["method"].as_str()), (Some("Structural Foundations"), Some("patch_wall_foundation")));
        let tid = props["type_id"].as_u64().unwrap();
        let tp = call(&mut s, "describe_any_type", json!({ "id": tid }));
        assert_eq!(tp["patch"], "patch_wall_foundation_type");
        let wide = call(&mut s, "duplicate_wall_foundation_type", json!({ "id": tid, "name": "Strip 450 x 500" }))["id"].as_u64().unwrap();
        call(&mut s, "patch_wall_foundation_type", json!({ "id": wide, "patch": { "width_mm": 450.0, "thickness_mm": 500.0 } }));
        call(&mut s, "patch_wall_foundation", json!({ "id": f, "patch": { "foundation_type": wide } }));
        assert_eq!(s.doc.wall_foundation(f).unwrap().foundation_type, wide);
        let scene = call(&mut s, "scene", json!({}));
        assert_eq!(scene["meshes"].as_array().unwrap().iter().filter(|m| m["kind"] == "WallFoundation").count(), 2);
        // a wall copied with its footing selected leaves the footing where it was
        let before = s.doc.wall_foundations().len();
        call(&mut s, "transform", json!({ "ids": [a, f], "kind": "move", "copy": true, "dx": 0.0, "dy": -3000.0 }));
        assert_eq!(s.doc.wall_foundations().len(), before);
        call(&mut s, "delete", json!({ "ids": [a] }));
        assert!(s.doc.wall_foundation(f).is_none());
        // pad footings: by points on a level, shown in the plan with the strips
        let pads = call(&mut s, "add_isolated_footings", json!({ "level_id": lvl, "points": [[2000.0, 2000.0], [4000.0, 2000.0]] }))["ids"].clone();
        let plan = call(&mut s, "plan", json!({ "view_id": view }));
        assert_eq!(plan["wall_foundations"].as_array().unwrap().iter().filter(|f| f["isolated"] == true).count(), 2);
        let pad = pads[0].as_u64().unwrap();
        assert_eq!(call(&mut s, "describe", json!({ "id": pad }))["target"]["method"], "patch_isolated_footing");
        call(&mut s, "patch_isolated_footing", json!({ "id": pad, "patch": { "rotation_deg": 45.0 } }));
        assert!(s.handle("add_isolated_footings", &json!({ "columns": [lvl] })).is_err());
    }

    #[test]
    fn model_text_is_placed_drawn_and_changed() {
        let (mut s, lvl, _wt, view) = setup();
        let id = call(&mut s, "add_model_text", json!({ "level_id": lvl, "point": [0.0, 0.0], "text": "OA", "size_mm": 500.0 }))["id"].as_u64().unwrap();
        let plan = call(&mut s, "plan", json!({ "view_id": view }));
        assert!(plan["model_texts"][0]["rings"].as_array().unwrap().len() >= 3);
        assert_eq!(call(&mut s, "describe", json!({ "id": id }))["target"]["method"], "patch_model_text");
        call(&mut s, "patch_model_text", json!({ "id": id, "patch": { "upright": true, "text": "OAB" } }));
        assert_eq!(call(&mut s, "plan", json!({ "view_id": view }))["model_texts"][0]["upright"], true);
        let scene = call(&mut s, "scene", json!({}));
        assert_eq!(scene["meshes"].as_array().unwrap().iter().filter(|m| m["kind"] == "ModelText").count(), 1);
        assert!(s.handle("add_model_text", &json!({ "level_id": lvl, "point": [0.0, 0.0], "text": "" })).is_err());
    }

    #[test]
    fn keynotes_are_loaded_from_a_file_and_tags_show_key_and_text() {
        let (mut s, lvl, wt, view) = setup();
        let path = std::env::temp_dir().join(format!("oa-keynotes-{}.txt", std::process::id()));
        std::fs::write(&path, "\u{feff}W\tWalls\nW10\tBrick veneer\tW\n").unwrap();
        assert_eq!(call(&mut s, "load_keynotes", json!({ "path": path.to_string_lossy() }))["count"], 2);
        let _ = std::fs::remove_file(&path);
        assert_eq!(call(&mut s, "keynotes", json!({}))["entries"][1]["key"], "W10");
        let w = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [5000, 0], "height": 2700.0}))["id"].as_u64().unwrap();
        let id = call(&mut s, "add_keynote_tag", json!({ "view_id": view, "element_id": w, "point": [2500.0, 0.0], "source": { "kind": "user", "key": "W10" } }))["id"].as_u64().unwrap();
        let plan = call(&mut s, "plan", json!({ "view_id": view }));
        let tag = plan["element_tags"].as_array().unwrap().iter().find(|t| t["id"].as_u64() == Some(id)).unwrap().clone();
        assert_eq!(tag["category"], "Keynote Tags");
        assert!(tag["labels"].to_string().contains("W10"), "{}", tag["labels"]);
        assert!(call(&mut s, "describe", json!({ "id": id }))["groups"].to_string().contains("User keynote W10"));
        assert!(s.handle("add_keynote_tag", &json!({ "view_id": view, "element_id": w, "point": [0.0, 0.0], "source": { "kind": "user", "key": "X" } })).is_err());
        assert!(s.handle("load_keynotes", &json!({ "path": "no-such-file.txt" })).is_err());
        // a keynote legend: a row per key used, in key order (W10 twice and W once make two rows)
        call(&mut s, "add_keynote_tag", json!({ "view_id": view, "element_id": w, "point": [4000.0, 0.0], "source": { "kind": "user", "key": "W10" } }));
        call(&mut s, "add_keynote_tag", json!({ "view_id": view, "element_id": w, "point": [500.0, 0.0], "source": { "kind": "user", "key": "W" } }));
        let legend = call(&mut s, "add_keynote_legend", json!({ "name": "Keynote Legend" }))["id"].as_u64().unwrap();
        let t = call(&mut s, "schedule_table", json!({ "id": legend }));
        let items: Vec<(String, String)> = t["rows"].as_array().unwrap().iter().filter(|r| r["kind"] == "item")
            .map(|r| (r["cells"][0]["text"].as_str().unwrap().to_string(), r["cells"][1]["text"].as_str().unwrap().to_string())).collect();
        assert_eq!(items, vec![("W".to_string(), "Walls".to_string()), ("W10".to_string(), "Brick veneer".to_string())]);
        assert!(s.handle("add_keynote_legend", &json!({ "name": "Keynote Legend" })).is_err());
    }

    #[test]
    fn a_work_plane_set_in_an_elevation_takes_model_lines() {
        let (mut s, _lvl, _wt, view) = setup();
        let south = s.doc.views().into_iter().find(|(_, v)| v.name == "South").unwrap().0;
        let rp = call(&mut s, "add_ref_plane", json!({ "a": [0.0, -200.0], "b": [6000.0, -200.0], "name": "Facade" }))["id"].as_u64().unwrap();
        let wp = call(&mut s, "work_plane", json!({ "view_id": south }));
        assert!(wp["current"].is_null());
        assert_eq!(wp["choices"][0]["name"], "Reference Plane : Facade");
        assert_eq!(call(&mut s, "work_plane", json!({ "view_id": view }))["current"]["plane"]["kind"], "level");
        assert!(s.handle("set_model_lines", &json!({ "view_id": south, "lines": [] })).is_err());
        call(&mut s, "set_work_plane", json!({ "view_id": south, "plane": wp["choices"][0]["plane"] }));
        let line = |a: [f64; 2], b: [f64; 2]| json!({ "type": "line", "a": { "x": a[0], "y": a[1] }, "b": { "x": b[0], "y": b[1] } });
        let id = call(&mut s, "set_model_lines", json!({ "view_id": south, "lines": [{ "curve": line([0.0, 2000.0], [1000.0, 2000.0]) }] }))["ids"][0].as_u64().unwrap();
        let e = call(&mut s, "elevation", json!({ "view_id": south }));
        assert_eq!((e["model_lines"][0]["id"].as_u64(), e["work_plane"]["name"].as_str()), (Some(id), Some("Reference Plane : Facade")));
        assert!(call(&mut s, "describe", json!({ "id": id }))["groups"].to_string().contains("Reference Plane : Facade"));
        assert!(call(&mut s, "plan", json!({ "view_id": view }))["model_lines"].as_array().unwrap().is_empty());
        assert!(s.handle("set_work_plane", &json!({ "view_id": view, "plane": { "kind": "ref_plane", "id": rp } })).is_err());
        call(&mut s, "delete", json!({ "ids": [rp] }));
        assert!(s.doc.model_line(id).is_none());
    }

    #[test]
    fn dimension_types_are_edited_duplicated_and_drawn() {
        let (mut s, lvl, wt, view) = setup();
        let a = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [0, 5000], "height": 2700.0}))["id"].as_u64().unwrap();
        let b = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [3000, 0], "end": [3000, 5000], "height": 2700.0}))["id"].as_u64().unwrap();
        let r = |w: u64| json!({"spec": {"kind": "wall", "id": w, "offset": 0.0}, "pick": [0, 2500]});
        let d = call(&mut s, "add_dimension", json!({"view_id": view, "kind": "aligned", "refs": [r(a), r(b)], "line_point": [1500, 6000]}))["id"].as_u64().unwrap();
        let info = call(&mut s, "doc_info", json!({}));
        let tid = info["dimension_types"][0]["id"].as_u64().unwrap();
        let props = call(&mut s, "describe_any_type", json!({"id": tid}));
        assert_eq!(props["patch"], "patch_dimension_type");
        assert!(props.to_string().contains("Tick Mark") && props.to_string().contains("Alternate Units"), "{props}");
        // units and a second set of units show in the text
        call(&mut s, "patch_dimension_type", json!({"id": tid, "patch": {"format": {"unit": "metres", "decimals": 3, "suppress_trailing_zeros": false}}}));
        let txt = |s: &mut Session| call(s, "plan", json!({"view_id": view}))["dimensions"][0]["segments"][0]["text"].as_str().unwrap().to_string();
        assert_eq!(txt(&mut s), "3.000");
        call(&mut s, "patch_dimension_type", json!({"id": tid, "patch": {"alt": {"format": {"unit": "millimetres"}, "placement": "right"}}}));
        assert_eq!(txt(&mut s), "3.000 [3000]");
        call(&mut s, "patch_dimension_type", json!({"id": tid, "patch": {"alt": null, "tick": "arrow", "text_size_mm": 3.5}}));
        let plan = call(&mut s, "plan", json!({"view_id": view}));
        assert!(plan["dimensions"][0]["type"]["tick"] == "arrow" && plan["dimensions"][0]["type"]["text_size_mm"].as_f64() == Some(3.5), "{}", plan["dimensions"][0]["type"]);
        assert!(s.handle("patch_dimension_type", &json!({"id": tid, "patch": {"text_size_mm": 0}})).is_err());
        // a duplicate is its own type, chosen for the dimension
        let dup = call(&mut s, "duplicate_dimension_type", json!({"id": tid, "name": "Linear - 5 mm"}))["id"].as_u64().unwrap();
        assert!(s.handle("duplicate_dimension_type", &json!({"id": tid, "name": "linear - 5 mm"})).is_err(), "names are unique");
        call(&mut s, "patch_dimension_type", json!({"id": dup, "patch": {"text_size_mm": 5.0}}));
        call(&mut s, "patch_dimension", json!({"id": d, "patch": {"dim_type": dup}}));
        assert_eq!(call(&mut s, "plan", json!({"view_id": view}))["dimensions"][0]["type"]["text_size_mm"].as_f64(), Some(5.0));
    }

    #[test]
    fn doors_and_windows_are_placed_from_a_section() {
        let (mut s, lvl, wt, _) = setup();
        let mut walls = vec![];
        for (a, b) in [([0, 0], [8000, 0]), ([8000, 0], [8000, 6000]), ([8000, 6000], [0, 6000]), ([0, 6000], [0, 0])] {
            walls.push(call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": a, "end": b, "height": 2700.0}))["id"].as_u64().unwrap());
        }
        let sv = call(&mut s, "add_section", json!({"level_id": lvl, "start": [-1000, 3000], "end": [9000, 3000]}))["view_id"].as_u64().unwrap();
        let info = call(&mut s, "doc_info", json!({}));
        let typ = |cat: &str| info["family_types"].as_array().unwrap().iter().find(|t| t["category"] == cat).unwrap()["id"].as_u64().unwrap();
        let frame = call(&mut s, "elevation", json!({"view_id": sv}))["frame"].clone();
        // the back wall is seen across the view: a window at 1200 high, 3000 along the section line
        let w = call(&mut s, "place_in_elevation", json!({"view_id": sv, "type_id": typ("Windows"), "u": 4000, "z": 1200}))["id"].as_u64().unwrap();
        let sill = call(&mut s, "elevation", json!({"view_id": sv}))["refs"].as_array().unwrap().iter().find(|r| r["id"].as_u64() == Some(w) && r["key"] == "sill").map(|r| r["pos"].as_f64().unwrap());
        let host = call(&mut s, "describe", json!({"id": w}));
        assert!(host.to_string().contains(&format!("({})", walls[2])) || host.to_string().contains(&walls[2].to_string()), "hosted in the back wall: {host}");
        let z = sill.expect("the window's sill is a line in the section");
        assert!((z - 1200.0).abs() < 0.5, "sill at {z}");
        // a door stays on the floor; a click above the walls finds nothing
        call(&mut s, "place_in_elevation", json!({"view_id": sv, "type_id": typ("Doors"), "u": 6500, "z": 900}));
        assert!(s.handle("place_in_elevation", &json!({"view_id": sv, "type_id": typ("Doors"), "u": 4000, "z": 5000})).is_err());
        let _ = frame;
    }

    #[test]
    fn sections_are_drawn_in_plan_cut_styled_moved_copied_and_deleted() {
        let (mut s, lvl, wt, view) = setup();
        // Use a labelled family to test parameter drawing independently of the starter artwork.
        let head = s.doc.section_marker_family(None).unwrap().0;
        let mut family = openarch_model::annotation::AnnotationFamily::section_marker("Labelled test head");
        family.read_old_drawing();
        s.doc.set_annotation_family(head, family).unwrap();
        for (a, b) in [([0, 0], [8000, 0]), ([8000, 0], [8000, 6000]), ([8000, 6000], [0, 6000]), ([0, 6000], [0, 0])] {
            call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": a, "end": b, "height": 2700.0}));
        }
        let made = call(&mut s, "add_section", json!({"level_id": lvl, "start": [-1000, 3000], "end": [9000, 3000]}));
        let (sec, sv) = (made["id"].as_u64().unwrap(), made["view_id"].as_u64().unwrap());
        // the plan shows the section with its head and the view's name
        let plan = call(&mut s, "plan", json!({"view_id": view}));
        let secs = plan["sections"].as_array().unwrap();
        assert_eq!(secs.len(), 1);
        assert_eq!(secs[0]["id"].as_u64(), Some(sec));
        assert!(secs[0]["family"]["pointer"]["fills"].as_array().unwrap().len() >= 1);
        let labels: Vec<String> = secs[0]["labels"].as_array().unwrap().iter().flat_map(|l| l["lines"].as_array().unwrap().iter().flat_map(|x| x.as_array().unwrap().iter().map(|p| p.as_str().unwrap().trim().to_string())).collect::<Vec<_>>()).collect();
        assert!(labels.contains(&"Section 1".to_string()) && labels.contains(&"-".to_string()), "{labels:?}");
        // the view is listed and draws cut walls with the material's cut style
        let info = call(&mut s, "doc_info", json!({}));
        let v = info["views"].as_array().unwrap().iter().find(|v| v["id"].as_u64() == Some(sv)).unwrap();
        assert_eq!(v["view_kind"], "section");
        assert_eq!(v["section_id"].as_u64(), Some(sec));
        let data = call(&mut s, "elevation", json!({"view_id": sv}));
        let cuts: Vec<&Value> = data["items"].as_array().unwrap().iter().filter(|i| i["cut"] == true).collect();
        assert!(!cuts.is_empty() && cuts.iter().all(|c| c["style"]["line"]["width_mm"].as_f64().unwrap() > 0.0), "{data}");
        assert!(data["fill_patterns"]["Solid fill"]["solid"] == true);
        // properties
        let props = call(&mut s, "describe", json!({"id": sec}));
        assert_eq!(props["target"]["method"], "patch_view");
        assert_eq!(props["target"]["id"], sv);
        assert!(props["groups"].as_array().unwrap().iter().any(|g| g["target"]["method"] == "patch_section"));
        call(&mut s, "patch_section", json!({"id": sec, "patch": {"far_clip_mm": 2000.0, "far_clip": "without_line"}}));
        assert_eq!(call(&mut s, "elevation", json!({"view_id": sv}))["frame"]["depth_mm"].as_f64(), Some(2000.0));
        // flipping looks the other way
        call(&mut s, "patch_section", json!({"id": sec, "patch": {"flipped": true}}));
        assert_eq!(call(&mut s, "plan", json!({"view_id": view}))["sections"][0]["look"][1].as_f64().unwrap().round(), -1.0);
        assert!(s.handle("add_section", &json!({"level_id": lvl, "start": [0, 0], "end": [10, 0]})).is_err());
        // move, copy and mirror with the transform command
        call(&mut s, "transform", json!({"ids": [sec], "kind": "move", "dx": 0.0, "dy": 1000.0}));
        assert_eq!(call(&mut s, "plan", json!({"view_id": view}))["sections"][0]["start"][1].as_f64(), Some(4000.0));
        let copy = call(&mut s, "transform", json!({"ids": [sec], "kind": "move", "copy": true, "dx": 0.0, "dy": 500.0}));
        assert_eq!(copy["ids"].as_array().unwrap().len(), 1);
        assert_eq!(call(&mut s, "plan", json!({"view_id": view}))["sections"].as_array().unwrap().len(), 2);
        // deleting the section view deletes the section; so does deleting the section
        call(&mut s, "delete", json!({"ids": [sv]}));
        assert_eq!(call(&mut s, "plan", json!({"view_id": view}))["sections"].as_array().unwrap().len(), 1);
        let left = call(&mut s, "plan", json!({"view_id": view}))["sections"][0]["id"].as_u64().unwrap();
        call(&mut s, "delete", json!({"ids": [left]}));
        assert!(call(&mut s, "plan", json!({"view_id": view}))["sections"].as_array().unwrap().is_empty());
        call(&mut s, "undo", json!({}));
        assert_eq!(call(&mut s, "plan", json!({"view_id": view}))["sections"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn sections_jog_break_reference_other_views_and_fade_with_depth() {
        let (mut s, lvl, wt, view) = setup();
        for (a, b) in [([0, 0], [8000, 0]), ([8000, 0], [8000, 6000]), ([8000, 6000], [0, 6000]), ([0, 6000], [0, 0])] {
            call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": a, "end": b, "height": 2700.0}));
        }
        let made = call(&mut s, "add_section", json!({"level_id": lvl, "start": [-1000, 3000], "end": [9000, 3000]}));
        let (sec, sv) = (made["id"].as_u64().unwrap(), made["view_id"].as_u64().unwrap());
        // Split Segment: a preview first, then the split; the plan shows the runs and the jog
        let pv = call(&mut s, "section_edit", json!({"id": sec, "op": "split", "at": [4000, 3000], "to": [6500, 1000], "preview": true}));
        assert_eq!(pv["pts"].as_array().unwrap().len(), 4);
        assert_eq!(call(&mut s, "plan", json!({"view_id": view}))["sections"][0]["runs"].as_array().unwrap().len(), 1);
        call(&mut s, "section_edit", json!({"id": sec, "op": "split", "at": [4000, 3000], "to": [6500, 1000]}));
        let p = &call(&mut s, "plan", json!({"view_id": view}))["sections"][0];
        assert_eq!(p["runs"].as_array().unwrap().len(), 2);
        assert_eq!(p["jogs"][0]["a"], json!([4000.0, 3000.0]));
        assert_eq!(p["pts"].as_array().unwrap().len(), 4);
        assert!(p["gap"].is_null());
        let data = call(&mut s, "elevation", json!({"view_id": sv}));
        assert_eq!(data["folds"], json!([5000.0]));
        assert_eq!(data["section"]["runs"].as_array().unwrap().len(), 2);
        assert!(s.handle("section_edit", &json!({"id": sec, "op": "move_jog", "index": 3, "to": [0, 0]})).is_err());
        call(&mut s, "section_edit", json!({"id": sec, "op": "move_run", "index": 1, "to": [6000, 500]}));
        assert_eq!(call(&mut s, "plan", json!({"view_id": view}))["sections"][0]["end"], json!([9000.0, 500.0]));
        // the break control: on, lengths, off
        assert_eq!(call(&mut s, "section_break", json!({"id": sec, "view_id": view}))["broken"], true);
        call(&mut s, "section_break", json!({"id": sec, "view_id": view, "head_mm": 2000.0, "tail_mm": 1500.0}));
        assert_eq!(call(&mut s, "plan", json!({"view_id": view}))["sections"][0]["gap"], json!({"head_mm": 2000.0, "tail_mm": 1500.0}));
        assert_eq!(call(&mut s, "plan", json!({"view_id": view}))["sections"][0]["broken_style"], "gapped");
        assert_eq!(call(&mut s, "section_break", json!({"id": sec, "view_id": view}))["broken"], false);
        // a reference section points at the section view: no view of its own, it opens the one it points at
        let targets = call(&mut s, "reference_targets", json!({}));
        assert!(targets.as_array().unwrap().iter().any(|t| t["id"].as_u64() == Some(sv)));
        let n_views = call(&mut s, "doc_info", json!({}))["views"].as_array().unwrap().len();
        let r = call(&mut s, "add_section", json!({"level_id": lvl, "start": [2000, -1000], "end": [2000, 7000], "reference": sv}));
        assert!(r["view_id"].is_null());
        assert_eq!(call(&mut s, "doc_info", json!({}))["views"].as_array().unwrap().len(), n_views);
        let rid = r["id"].as_u64().unwrap();
        let plan = call(&mut s, "plan", json!({"view_id": view}));
        let rp = plan["sections"].as_array().unwrap().iter().find(|x| x["id"].as_u64() == Some(rid)).unwrap();
        assert!(rp["reference"] == true && rp["view_id"].as_u64() == Some(sv) && rp["depth"].is_null());
        let props = call(&mut s, "describe", json!({"id": rid}));
        assert_eq!(props["title"], "Reference Section");
        // a copy of it is a reference section too
        let copy = call(&mut s, "transform", json!({"ids": [rid], "kind": "move", "copy": true, "dx": 500.0, "dy": 0.0}));
        let cid = copy["ids"][0].as_u64().unwrap();
        assert_eq!(call(&mut s, "describe", json!({"id": cid}))["title"], "Reference Section");
        assert_eq!(call(&mut s, "doc_info", json!({}))["views"].as_array().unwrap().len(), n_views);
        // depth cueing: rows on the section view, values checked, items fade
        let vp = call(&mut s, "describe", json!({"id": sv}));
        assert!(vp.to_string().contains("Show Depth"));
        assert!(s.handle("patch_view", &json!({"id": sv, "patch": {"settings": {"graphic_display": {"depth_cue_start": 80, "depth_cue_end": 20}}}})).is_err());
        call(&mut s, "patch_view", json!({"id": sv, "patch": {"settings": {"discipline": "architectural", "graphic_display": {"depth_cue": true, "depth_cue_fade": 40}}}}));
        let items = call(&mut s, "elevation", json!({"view_id": sv}))["items"].as_array().unwrap().clone();
        assert!(items.iter().any(|i| i["fade"].as_f64().unwrap() < 1.0));
        assert!(items.iter().filter(|i| i["cut"] == true).all(|i| i["fade"].as_f64() == Some(1.0)));
    }

    #[test]
    fn spots_are_found_previewed_placed_edited_and_follow_their_floor() {
        let (mut s, lvl, _wt, view) = setup();
        let info = call(&mut s, "doc_info", json!({}));
        let ft = info["floor_types"][0]["id"].as_u64().unwrap();
        let floor = call(&mut s, "add_floor", json!({"type_id": ft, "level_id": lvl, "points": [[0, 0], [5000, 0], [5000, 4000], [0, 4000]]}))["id"].as_u64().unwrap();
        let hits = call(&mut s, "spot_surfaces", json!({"view_id": view, "point": [2500, 2000]}));
        let list = hits["surfaces"].as_array().unwrap();
        assert!(list.iter().any(|h| h["host"].as_u64() == Some(floor) && h["surface"] == "top"), "{hits}");
        let args = json!({"view_id": view, "kind": "elevation", "target": [2500, 2000], "host": floor, "surface": "top", "shoulder": [600, 400]});
        let ghost = call(&mut s, "preview_spot", args.clone());
        assert!(ghost["spot"]["lines"][0].as_str().unwrap().len() > 0 && ghost["spot"]["type"]["text_size_mm"].is_number(), "{ghost}");
        assert!(call(&mut s, "plan", json!({"view_id": view}))["spots"].as_array().unwrap().is_empty(), "a preview stores nothing");
        let sp = call(&mut s, "add_spot", args)["id"].as_u64().unwrap();
        let plan = call(&mut s, "plan", json!({"view_id": view}));
        assert_eq!(plan["spots"][0]["id"].as_u64(), Some(sp));
        assert_eq!(plan["spots"][0]["category"], "Spot Elevations");
        let props = call(&mut s, "describe", json!({"id": sp}));
        assert_eq!(props["target"]["method"], "patch_spot");
        call(&mut s, "patch_spot", json!({"id": sp, "patch": {"surface": "bottom", "prefix": "FFL "}}));
        let after = call(&mut s, "plan", json!({"view_id": view}));
        assert!(after["spots"][0]["lines"][0].as_str().unwrap().contains("FFL "), "{after}");
        let before = after["spots"][0]["target"].clone();
        call(&mut s, "transform", json!({"ids": [floor], "kind": "move", "dx": 1000.0, "dy": 0.0}));
        let moved = call(&mut s, "plan", json!({"view_id": view}));
        assert_ne!(moved["spots"][0]["target"], before, "the spot goes with its floor");
        call(&mut s, "delete", json!({"ids": [floor]}));
        assert!(call(&mut s, "plan", json!({"view_id": view}))["spots"].as_array().unwrap().is_empty(), "no floor, no spot");
    }

    #[test]
    fn permanent_dimensions_are_placed_drawn_edited_locked_and_deleted() {
        let (mut s, lvl, wt, view) = setup();
        let wall = |s: &mut Session, x: f64| call(s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [x, 0], "end": [x, 4000], "height_mm": 2700}))["id"].as_u64().unwrap();
        let (a, b, c) = (wall(&mut s, 0.0), wall(&mut s, 3000.0), wall(&mut s, 6000.0));
        // the pick finds a wall line near the cursor
        let cands = call(&mut s, "dimension_candidates", json!({"view_id": view, "point": [3000, 2000], "tol": 150, "settings": {"wall_ref": "centreline"}}));
        let first = &cands["candidates"][0];
        assert_eq!(first["spec"]["id"].as_u64().unwrap(), b);
        let r = |w: u64| json!({"spec": {"kind": "wall", "id": w, "offset": 0.0}, "pick": [0, 3500]});
        let d = call(&mut s, "add_dimension", json!({"view_id": view, "kind": "aligned", "refs": [r(a), r(b), r(c)], "line_point": [3000, 4500]}))["id"].as_u64().unwrap();
        let plan = call(&mut s, "plan", json!({"view_id": view}));
        let dim = &plan["dimensions"][0];
        assert_eq!(dim["id"].as_u64().unwrap(), d);
        assert_eq!(dim["segments"].as_array().unwrap().len(), 2);
        assert_eq!(dim["segments"][0]["text"], "3000");
        assert_eq!(dim["type"]["text_size_mm"], 2.5);
        // type a value, lock a segment, delete a wall
        call(&mut s, "set_dimension_value", json!({"id": d, "segment": 1, "value": 3500}));
        call(&mut s, "patch_dimension", json!({"id": d, "patch": {"segments": [{"index": 0, "locked": true}]}}));
        call(&mut s, "transform", json!({"ids": [a], "kind": "move", "dx": 200, "dy": 0}));
        let plan = call(&mut s, "plan", json!({"view_id": view}));
        assert_eq!(plan["dimensions"][0]["segments"][0]["text"], "3000", "the locked segment kept its distance");
        let props = call(&mut s, "describe", json!({"id": d}));
        assert_eq!(props["kind"], "Dimension");
        call(&mut s, "delete", json!({"ids": [b]}));
        assert_eq!(call(&mut s, "plan", json!({"view_id": view}))["dimensions"][0]["segments"].as_array().unwrap().len(), 1);
        call(&mut s, "delete", json!({"ids": [d]}));
        assert!(call(&mut s, "plan", json!({"view_id": view}))["dimensions"].as_array().unwrap().is_empty());
        // hidden when the category is turned off
        let d2 = call(&mut s, "add_dimension", json!({"view_id": view, "kind": "linear", "axis": [1, 0], "refs": [r(a), r(c)], "line_point": [3000, -500]}))["id"].as_u64().unwrap();
        assert!(d2 > 0);
        call(&mut s, "patch_view", json!({"id": view, "patch": {"settings": {"overrides": {"annotation": {"Dimensions": {"visible": false}}}}}}));
        assert!(call(&mut s, "plan", json!({"view_id": view}))["dimensions"].as_array().unwrap().is_empty());
    }

    #[test]
    fn view_range_decides_what_is_cut_and_what_is_projection() {
        let (mut s, lvl, wt, view) = setup();
        let full = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [4000, 0], "height_mm": 2700}))["id"].as_u64().unwrap();
        let low = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 1000], "end": [4000, 1000], "height_mm": 900}))["id"].as_u64().unwrap();
        let high = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 2000], "end": [4000, 2000], "height_mm": 600}))["id"].as_u64().unwrap();
        // lift the high wall above the cut plane
        call(&mut s, "patch_wall", json!({"id": high, "patch": {"base_offset_mm": 1500}}));
        let plan = call(&mut s, "plan", json!({"view_id": view}));
        let walls = plan["walls"].as_array().unwrap();
        let disp = |id: u64| walls.iter().find(|w| w["id"] == id).map(|w| w["display"].as_str().unwrap().to_string());
        assert_eq!(disp(full).as_deref(), Some("cut"));
        assert_eq!(disp(low).as_deref(), Some("projection"));
        assert_eq!(disp(high), None); // above the cut plane
        assert_eq!(plan["range"]["cut"], 1200.0);
        // move the cut plane to 1800 so it passes through the lifted wall (1500 to 2100)
        call(&mut s, "patch_view", json!({"id": view, "patch": {"settings": {"view_range": {"cut_offset_mm": 1800.0, "top": {"offset_mm": 2300.0}}}}}));
        let plan = call(&mut s, "plan", json!({"view_id": view}));
        let walls = plan["walls"].as_array().unwrap();
        assert_eq!(walls.iter().find(|w| w["id"] == high).map(|w| w["display"].as_str().unwrap()), Some("cut"));
    }

    #[test]
    fn graphics_overrides_change_the_resolved_style_and_can_hide() {
        let (mut s, lvl, wt, view) = setup();
        let w = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [4000, 0]}))["id"].as_u64().unwrap();
        let style = |s: &mut Session| call(s, "plan", json!({"view_id": view}))["walls"][0]["style"].clone();
        assert_eq!(style(&mut s)["line"]["weight"], 3);
        call(&mut s, "patch_view", json!({"id": view, "patch": {"settings": {"overrides": {"model": {"Walls": {
            "cut_lines": {"color": [200, 0, 0], "weight": 6}, "cut_foreground": {"color": [250, 220, 220]}, "halftone": true }}}}}}));
        let st = style(&mut s);
        assert_eq!((st["line"]["weight"].as_u64(), st["line"]["color"].as_str(), st["fill"]["color"].as_str(), st["halftone"].as_bool()),
                   (Some(6), Some("#c80000"), Some("#fadcdc"), Some(true)));
        // per-element override wins over the category
        let vv = view;
        call(&mut s, "patch_view", json!({"id": vv, "patch": {"element_overrides": {w.to_string(): {"cut_lines": {"weight": 9}}}}}));
        assert_eq!(style(&mut s)["line"]["weight"], 9);
        // switch the category off, then hide just the element
        call(&mut s, "patch_view", json!({"id": view, "patch": {"settings": {"overrides": {"model": {"Walls": {"visible": false}}}}}}));
        assert_eq!(call(&mut s, "plan", json!({"view_id": view}))["walls"].as_array().unwrap().len(), 0);
        call(&mut s, "patch_view", json!({"id": view, "patch": {"settings": {"overrides": {"model": {"Walls": {"visible": true}}}}}}));
        call(&mut s, "hide_elements", json!({"view_id": view, "ids": [w]}));
        assert_eq!(call(&mut s, "plan", json!({"view_id": view}))["walls"].as_array().unwrap().len(), 0);
        call(&mut s, "hide_elements", json!({"view_id": view, "ids": [w], "hide": false}));
        assert_eq!(call(&mut s, "plan", json!({"view_id": view}))["walls"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn underlay_shows_the_level_below_halftone() {
        let (mut s, lvl, wt, _) = setup();
        let info = call(&mut s, "doc_info", json!({}));
        let (l2, v2) = (info["levels"][1]["id"].as_u64().unwrap(), info["views"][1]["id"].as_u64().unwrap());
        call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [4000, 0]}));
        assert_eq!(call(&mut s, "plan", json!({"view_id": v2}))["walls"].as_array().unwrap().len(), 0);
        call(&mut s, "patch_view", json!({"id": v2, "patch": {"underlay": {"base_level": lvl}}}));
        let plan = call(&mut s, "plan", json!({"view_id": v2}));
        assert_eq!(plan["walls"][0]["display"], "underlay");
        assert_eq!(plan["walls"][0]["style"]["halftone"], true);
        let _ = l2;
    }

    #[test]
    fn properties_rows_edit_through_patches_and_templates_lock_them() {
        let (mut s, lvl, wt, view) = setup();
        let w = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [4000, 0]}))["id"].as_u64().unwrap();
        let d = call(&mut s, "describe", json!({"id": w}));
        assert_eq!(d["target"]["method"], "patch_wall");
        let row = |d: &Value, label: &str| d["groups"].as_array().unwrap().iter().flat_map(|g| g["rows"].as_array().unwrap().clone()).find(|r| r["label"] == label).unwrap();
        // pick "Finish Face: Exterior" from the Location Line select and apply its patch
        let opt = row(&d, "Location Line")["options"].as_array().unwrap().iter().find(|o| o["label"] == "Finish Face: Exterior").unwrap().clone();
        call(&mut s, "patch_wall", json!({"id": w, "patch": opt["patch"]}));
        assert_eq!(row(&call(&mut s, "describe", json!({"id": w})), "Location Line")["value"], "Finish Face: Exterior");
        assert_eq!(row(&d, "IfcGUID")["value"].as_str().unwrap().len(), 22);
        // view properties; a template locks what it includes
        let vd = call(&mut s, "describe", json!({"id": view}));
        assert_eq!(row(&vd, "View Scale")["value"], "1 : 100");
        assert!(row(&vd, "View Scale").get("locked").is_none());
        let t = call(&mut s, "create_view_template", json!({"name": "Plan 1:50", "view_id": view}))["id"].as_u64().unwrap();
        call(&mut s, "patch_view_template", json!({"id": t, "patch": {"included": ["scale"], "settings": {"scale": 50}}}));
        call(&mut s, "patch_view", json!({"id": view, "patch": {"template": t}}));
        let vd = call(&mut s, "describe", json!({"id": view}));
        assert_eq!(row(&vd, "View Scale")["value"], "1 : 50");
        assert_eq!(row(&vd, "View Scale")["locked"], true);
        assert!(row(&vd, "Detail Level").get("locked").is_none());
        assert_eq!(row(&vd, "View Template")["value"], "Plan 1:50");
        // the V/G dialog data lists every model category
        let g = call(&mut s, "view_graphics", json!({"view_id": view}));
        assert!(g["model"].as_array().unwrap().iter().any(|c| c["name"] == "Walls"));
        // and a plan can still be drawn through a template
        assert_eq!(call(&mut s, "plan", json!({"view_id": view}))["view"]["scale"], 50);
    }

    #[test]
    fn phasing_through_the_api_existing_demolished_and_new_walls_by_the_views_filter() {
        let (mut s, lvl, wt, view) = setup();
        let w = call(&mut s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": [0, 0], "end": [5000, 0], "height_mm": 2700 }))["id"].as_u64().unwrap();
        // the wall's Properties have Phase Created (New Construction until the project has phasing) and Demolished
        let groups = |s: &mut Session, id: u64| call(s, "describe", json!({ "id": id }))["groups"].as_array().unwrap().clone();
        let phasing_rows = |s: &mut Session, id: u64| groups(s, id).into_iter().find(|g| g["name"] == "Phasing").unwrap()["rows"].as_array().unwrap().clone();
        let rows = phasing_rows(&mut s, w);
        assert_eq!((rows[0]["value"].as_str(), rows[1]["value"].as_str()), (Some("New Construction"), Some("None")));
        let ph = call(&mut s, "phasing", json!({}));
        let phase = |n: &str| ph["phases"].as_array().unwrap().iter().find(|p| p["name"] == n).unwrap()["id"].as_u64().unwrap();
        let filter = |n: &str| ph["filters"].as_array().unwrap().iter().find(|f| f["name"] == n).unwrap()["id"].as_u64().unwrap();
        // the wall stood before: Existing, demolished in this view's phase (New Construction)
        call(&mut s, "set_element_phases", json!({ "id": w, "ids": [w], "patch": { "created": phase("Existing") } }));
        call(&mut s, "demolish", json!({ "view_id": view, "ids": [w] }));
        let rows = phasing_rows(&mut s, w);
        assert_eq!((rows[0]["value"].as_str(), rows[1]["value"].as_str()), (Some("Existing"), Some("New Construction")));
        let wall_in = |s: &mut Session| call(s, "plan", json!({ "view_id": view }))["walls"].as_array().unwrap().iter().find(|x| x["id"] == w).cloned();
        // Show All: drawn as its category; Show Complete: gone; Show Previous + Demo: dashed
        assert!(wall_in(&mut s).is_some());
        call(&mut s, "set_view_phase", json!({ "id": view, "patch": { "phase_filter": filter("Show Complete") } }));
        assert!(wall_in(&mut s).is_none());
        call(&mut s, "set_view_phase", json!({ "id": view, "patch": { "phase_filter": filter("Show Previous + Demo") } }));
        assert_eq!(wall_in(&mut s).unwrap()["style"]["line"]["pattern"], "Dash");
        // the view's Properties show its Phasing
        let vrows = phasing_rows(&mut s, view);
        assert_eq!((vrows[0]["value"].as_str(), vrows[1]["value"].as_str()), (Some("Show Previous + Demo"), Some("New Construction")));
        // a wall drawn while an Existing view is active is Existing
        call(&mut s, "set_view_phase", json!({ "id": view, "patch": { "phase": phase("Existing"), "phase_filter": filter("Show All") } }));
        assert_eq!(call(&mut s, "active_view", json!({ "view_id": view }))["phase"].as_u64(), Some(phase("Existing")));
        let w2 = call(&mut s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": [0, 3000], "end": [5000, 3000], "height_mm": 2700 }))["id"].as_u64().unwrap();
        assert_eq!(phasing_rows(&mut s, w2)[0]["value"], "Existing");
        // a phase added and combined back through the dialog's calls
        let r = call(&mut s, "phase_op", json!({ "op": "insert", "after": phase("New Construction"), "name": "Stage 2" }));
        let stage = r["phases"].as_array().unwrap().iter().find(|p| p["name"] == "Stage 2").unwrap()["id"].as_u64().unwrap();
        call(&mut s, "phase_op", json!({ "op": "combine", "id": stage, "into": phase("New Construction") }));
        assert_eq!(call(&mut s, "phasing", json!({}))["phases"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn walls_split_with_and_without_a_gap() {
        let (mut s, lvl, wt, _) = setup();
        let w = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [6000, 0]}))["id"].as_u64().unwrap();
        let info = call(&mut s, "doc_info", json!({}));
        let door = info["family_types"].as_array().unwrap().iter().find(|t| t["label"] == "Single Flush Door - Metal Frame: 820 x 2040").unwrap()["id"].as_u64().unwrap();
        let d = call(&mut s, "place_instance", json!({"type_id": door, "host_id": w, "point": [4500, -200]}))["id"].as_u64().unwrap();
        // through the door: refused
        assert!(s.handle("split_wall", &json!({"id": w, "point": [4500, 50]})).is_err());
        // at 3000: the door goes to the new piece, 1500 along it; the pieces meet end to end
        let n = call(&mut s, "split_wall", json!({"id": w, "point": [3000, 80]}))["id"].as_u64().unwrap();
        let wall = |s: &Session, id: u64| match s.doc.get(id) { Some(Element::Wall(x)) => x.clone(), _ => panic!() };
        assert_eq!((wall(&s, w).end, wall(&s, n).start), (Point::new(3000.0, 0.0), Point::new(3000.0, 0.0)));
        let host = |s: &Session| match s.doc.get(d) { Some(Element::FamilyInstance(i)) => i.host.unwrap(), _ => panic!() };
        assert_eq!((host(&s).wall, host(&s).u_mm.round()), (n, 1500.0));
        assert!(wall(&s, n).start_join.allowed);
        // one undo step puts it back
        call(&mut s, "undo", json!({}));
        assert_eq!(wall(&s, w).end, Point::new(6000.0, 0.0));
        assert_eq!(host(&s).wall, w);
        // with a 100 gap: the ends stop 50 short of the cut and are free
        let n = call(&mut s, "split_wall", json!({"id": w, "point": [2000, 0], "gap_mm": 100}))["id"].as_u64().unwrap();
        assert_eq!((wall(&s, w).end.x.round(), wall(&s, n).start.x.round()), (1950.0, 2050.0));
        assert!(!wall(&s, w).end_join.allowed && !wall(&s, n).start_join.allowed);
        assert_eq!(host(&s).u_mm.round(), 2450.0);
        // too near an end
        assert!(s.handle("split_wall", &json!({"id": w, "point": [5, 0]})).is_err());
        // a curved wall splits on its arc; a gap on one is refused
        let a = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "curve": {"type": "arc", "start": {"x": 23000, "y": 0}, "end": {"x": 20000, "y": 3000}, "centre": {"x": 20000, "y": 0}, "ccw": true}}))["id"].as_u64().unwrap();
        assert!(s.handle("split_wall", &json!({"id": a, "point": [22121, 2121], "gap_mm": 50})).is_err());
        let b = call(&mut s, "split_wall", json!({"id": a, "point": [22121, 2121]}))["id"].as_u64().unwrap();
        let (wa, wb) = (wall(&s, a), wall(&s, b));
        assert!(wa.curve.is_some() && wb.curve.is_some() && wa.end.dist(&wb.start) < 1e-6);
        assert!((wa.end.dist(&Point::new(20000.0, 0.0)) - 3000.0).abs() < 1.0);
    }

    #[test]
    fn project_parameters_add_change_and_remove() {
        let (mut s, lvl, wt, _) = setup();
        let w = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [4000, 0]}))["id"].as_u64().unwrap();
        let st = call(&mut s, "project_parameters", json!({}));
        assert!(st["categories"].as_array().unwrap().iter().any(|c| c == "Walls"));
        let id = call(&mut s, "add_project_parameter", json!({"name": "Fire Rating", "categories": ["Walls", "Doors"], "unit": "text", "group": "Fire"}))["id"].as_u64().unwrap();
        let st = call(&mut s, "project_parameters", json!({}));
        let p = st["parameters"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap().clone();
        assert_eq!((p["categories"].as_array().unwrap().len(), p["group"].as_str()), (2, Some("Fire")));
        // a value on the wall; then the type cannot change, but the name and group can
        s.doc.set_project_value(id, w, json!("FRL 60/60/60")).unwrap();
        assert!(s.handle("edit_project_parameter", &json!({"id": id, "unit": "length"})).is_err());
        let st = call(&mut s, "edit_project_parameter", json!({"id": id, "name": "FRL", "group": "Identity Data"}));
        assert_eq!(st["parameters"][0]["name"], "FRL");
        assert_eq!(st["parameters"][0]["values"], 1);
        // taking Walls away drops the wall's value
        let st = call(&mut s, "edit_project_parameter", json!({"id": id, "categories": ["Doors"]}));
        assert_eq!(st["parameters"][0]["values"], 0);
        assert!(s.handle("edit_project_parameter", &json!({"id": id, "categories": []})).is_err());
        assert!(s.handle("add_project_parameter", &json!({"name": "FRL", "categories": ["Doors"], "unit": "text"})).is_err());
        let st = call(&mut s, "remove_project_parameter", json!({"id": id}));
        assert!(st["parameters"].as_array().unwrap().is_empty());
        call(&mut s, "undo", json!({}));
        assert_eq!(call(&mut s, "project_parameters", json!({}))["parameters"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn spot_types_edit_in_type_properties() {
        use openarch_model::spot::SpotKind;
        let (mut s, _, _, _) = setup();
        for kind in [SpotKind::Elevation, SpotKind::Coordinate, SpotKind::Slope] {
            let id = s.doc.default_spot_type(kind).unwrap();
            let t = call(&mut s, "describe_any_type", json!({ "id": id }));
            assert_eq!(t["patch"], "patch_spot_type");
            let groups: Vec<String> = t["groups"].as_array().unwrap().iter().map(|g| g["name"].as_str().unwrap().to_string()).collect();
            assert!(groups.contains(&"Units Format".to_string()) && groups.contains(&"Identity Data".to_string()), "{groups:?}");
            call(&mut s, "patch_spot_type", json!({ "id": id, "patch": { "text_size_mm": 3.5, "symbol": "triangle" } }));
            let ty = s.doc.spot_type(id).unwrap();
            assert_eq!((ty.text_size_mm, ty.kind), (3.5, kind));
            assert!(s.handle("patch_spot_type", &json!({ "id": id, "patch": { "text_size_mm": 0 } })).is_err());
            assert!(s.handle("patch_spot_type", &json!({ "id": id, "patch": { "kind": "slope" } })).is_ok());
            assert_eq!(s.doc.spot_type(id).unwrap().kind, kind, "the kind stays");
            let name = s.doc.spot_type(id).unwrap().name.clone();
            let dup = call(&mut s, "duplicate_spot_type", json!({ "id": id, "name": format!("{name} 2") }))["id"].as_u64().unwrap();
            assert_eq!(s.doc.spot_type(dup).unwrap().text_size_mm, 3.5);
            assert!(s.handle("duplicate_spot_type", &json!({ "id": id, "name": name })).is_err());
        }
        assert!(!s.doc.spot_types(SpotKind::Elevation).is_empty());
    }

    #[test]
    fn a_phase_status_material_colours_3d_views_where_the_filter_overrides_it() {
        let (mut s, lvl, wt, _) = setup();
        let w = call(&mut s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": [0, 0], "end": [6000, 0], "height_mm": 2700 }))["id"].as_u64().unwrap();
        let info = call(&mut s, "doc_info", json!({}));
        let v3 = info["views"].as_array().unwrap().iter().find(|v| v["name"] == "{3D}").unwrap()["id"].as_u64().unwrap();
        let ph = call(&mut s, "phasing", json!({}));
        let phase = |n: &str| ph["phases"].as_array().unwrap().iter().find(|p| p["name"] == n).unwrap()["id"].as_u64().unwrap();
        let filter = |n: &str| ph["filters"].as_array().unwrap().iter().find(|f| f["name"] == n).unwrap()["id"].as_u64().unwrap();
        call(&mut s, "set_element_phases", json!({ "ids": [w], "patch": { "created": phase("Existing") } }));
        call(&mut s, "set_view_phase", json!({ "id": v3, "patch": { "phase_filter": filter("Show Previous + New") } }));
        let wall_mats = |s: &mut Session| -> Vec<(String, Value)> {
            call(s, "scene", json!({ "view_id": v3 }))["meshes"].as_array().unwrap().iter().filter(|m| m["id"] == w).map(|m| (m["material"].as_str().unwrap_or("").to_string(), m["color"].clone())).collect()
        };
        let own = wall_mats(&mut s);
        assert!(!own.is_empty() && own.iter().all(|(m, _)| m != "Steel"), "{own:?}");
        // Existing takes Steel: every piece of the wall is Steel in its shading colour
        let r = call(&mut s, "phase_op", json!({ "op": "set_material", "status": "existing", "material": "Steel" }));
        assert_eq!(r["overrides"].as_array().unwrap().iter().find(|o| o["status"] == "existing").unwrap()["material"], "Steel");
        // (the Existing override is halftone too, so the colour is Steel's lightened)
        let half: Vec<u64> = s.doc.material("Steel").unwrap().graphics.shading_color.iter().map(|x| (*x as u64 + 255) / 2).collect();
        assert!(wall_mats(&mut s).iter().all(|(m, c)| m == "Steel" && *c == json!(half)));
        // a filter that shows Existing by category leaves it alone
        call(&mut s, "set_view_phase", json!({ "id": v3, "patch": { "phase_filter": filter("Show Complete") } }));
        let names = |v: &[(String, Value)]| v.iter().map(|x| x.0.clone()).collect::<Vec<_>>();
        assert_eq!(names(&wall_mats(&mut s)), names(&own));
        // a material that is not in the project is refused; null puts the element's own back
        assert!(s.handle("phase_op", &json!({ "op": "set_material", "status": "existing", "material": "Unobtainium" })).is_err());
        call(&mut s, "set_view_phase", json!({ "id": v3, "patch": { "phase_filter": filter("Show Previous + New") } }));
        call(&mut s, "phase_op", json!({ "op": "set_material", "status": "existing", "material": null }));
        assert_eq!(wall_mats(&mut s), own);
    }

    #[test]
    fn a_door_opens_its_wall_only_where_its_phase_shows_and_a_demolished_one_leaves_an_infill() {
        let (mut s, lvl, wt, view) = setup();
        let w = call(&mut s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": [0, 0], "end": [6000, 0], "height_mm": 2700 }))["id"].as_u64().unwrap();
        let info = call(&mut s, "doc_info", json!({}));
        let door = info["family_types"].as_array().unwrap().iter().find(|t| t["label"] == "Single Flush Door - Metal Frame: 820 x 2040").unwrap()["id"].as_u64().unwrap();
        let old = call(&mut s, "place_instance", json!({ "type_id": door, "host_id": w, "point": [1500, -200] }))["id"].as_u64().unwrap();
        let new = call(&mut s, "place_instance", json!({ "type_id": door, "host_id": w, "point": [4500, -200] }))["id"].as_u64().unwrap();
        let ph = call(&mut s, "phasing", json!({}));
        let phase = |n: &str| ph["phases"].as_array().unwrap().iter().find(|p| p["name"] == n).unwrap()["id"].as_u64().unwrap();
        let filter = |n: &str| ph["filters"].as_array().unwrap().iter().find(|f| f["name"] == n).unwrap()["id"].as_u64().unwrap();
        // the wall and the old door were there; the old door goes and the new one comes in New Construction
        call(&mut s, "set_element_phases", json!({ "ids": [w, old], "patch": { "created": phase("Existing") } }));
        call(&mut s, "demolish", json!({ "view_id": view, "ids": [old] }));
        let look = |s: &mut Session| {
            let plan = call(s, "plan", json!({ "view_id": view }));
            let walls = plan["walls"].as_array().unwrap();
            let wall = walls.iter().find(|x| x["id"] == w).unwrap().clone();
            let doors: Vec<u64> = plan["inserts"].as_array().unwrap().iter().map(|x| x["id"].as_u64().unwrap()).collect();
            (wall["pieces"].as_array().unwrap().len(), doors, walls.len() - 1)
        };
        // the old door's opening gets an infill: a wall of the host's type, New Construction, pinned
        let infills = |s: &mut Session| -> Vec<(u64, f64, f64)> {
            s.doc.iter().filter_map(|(id, e)| match e { Element::Wall(x) if x.infill.is_some() => Some((id, x.start.dist(&x.end), x.height_mm)), _ => None }).collect()
        };
        let f = infills(&mut s);
        assert_eq!(f.len(), 1, "{f:?}");
        assert!((f[0].1 - 820.0).abs() < 60.0 && f[0].2 > 2000.0, "{f:?}");
        let fid = f[0].0;
        let rows = call(&mut s, "describe", json!({ "id": fid }))["groups"].as_array().unwrap().iter().find(|g| g["name"] == "Phasing").unwrap()["rows"].clone();
        assert_eq!(rows[0]["value"], "New Construction");
        // Show All: both doors cut the wall (three pieces), and the infill is drawn in the old one
        assert_eq!(look(&mut s), (3, vec![old, new], 1));
        // proposed (Show Previous + New): the new door cuts it, the old opening is filled in by the infill
        call(&mut s, "set_view_phase", json!({ "id": view, "patch": { "phase_filter": filter("Show Previous + New") } }));
        assert_eq!(look(&mut s), (3, vec![new], 1));
        // a host that wraps its layers at inserts stops them square at the filled opening (the infill closes it),
        // so near the old door the wall draws the same with wrapping on or off
        let near_old = |s: &mut Session| -> Vec<(i64, i64)> {
            fn pts(v: &Value, out: &mut Vec<(i64, i64)>) {
                match v {
                    Value::Array(a) if a.len() == 2 && a.iter().all(|x| x.is_f64() || x.is_i64()) => {
                        let (x, y) = (a[0].as_f64().unwrap(), a[1].as_f64().unwrap());
                        if (900.0..2100.0).contains(&x) { out.push((x.round() as i64, y.round() as i64)); }
                    }
                    Value::Array(a) => a.iter().for_each(|x| pts(x, out)),
                    Value::Object(o) => o.values().for_each(|x| pts(x, out)),
                    _ => {}
                }
            }
            let plan = call(s, "plan", json!({ "view_id": view }));
            let mut out = vec![];
            pts(&plan["wall_groups"], &mut out);
            out.sort();
            out.dedup();
            out
        };
        let bv = s.doc.iter().find_map(|(_, e)| match e { Element::WallType(t) if t.name == "Brick Veneer" => Some(t.layers.clone()), _ => None }).unwrap();
        s.doc.patch_system_type(wt, &json!({ "layers": bv, "wrap_inserts": "none" })).unwrap();
        let square = near_old(&mut s);
        s.doc.patch_system_type(wt, &json!({ "wrap_inserts": "both" })).unwrap();
        assert!(!square.is_empty());
        assert_eq!(near_old(&mut s), square);
        // demolition (Show Previous + Demo): the old door shows, the new one and the infill are not there yet
        call(&mut s, "set_view_phase", json!({ "id": view, "patch": { "phase_filter": filter("Show Previous + Demo") } }));
        assert_eq!(look(&mut s), (2, vec![old], 0));
        // the Existing phase: the old door stands, the new one is not built
        call(&mut s, "set_view_phase", json!({ "id": view, "patch": { "phase": phase("Existing"), "phase_filter": filter("Show All") } }));
        assert_eq!(look(&mut s), (2, vec![old], 0));
        // the infill follows the door: moved with it, gone when the door stays or is deleted, back on undo
        call(&mut s, "move_vertical", json!({ "ids": [old], "dz": 0, "dx": 500, "dy": 0 }));
        let g = infills(&mut s);
        assert_eq!(g[0].0, fid);
        call(&mut s, "set_element_phases", json!({ "ids": [old], "patch": { "demolished": null } }));
        assert!(infills(&mut s).is_empty());
        call(&mut s, "undo", json!({}));
        assert_eq!(infills(&mut s).len(), 1);
        call(&mut s, "delete", json!({ "ids": [old] }));
        assert!(infills(&mut s).is_empty());
    }

    #[test]
    fn spacebar_flips_walls_and_doors_as_single_undo_steps() {
        let (mut s, lvl, wt, _view) = setup();
        let w = call(&mut s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": [0, 0], "end": [6000, 0], "height_mm": 2700 }))["id"].as_u64().unwrap();
        let info = call(&mut s, "doc_info", json!({}));
        let door = info["family_types"].as_array().unwrap().iter().find(|t| t["label"] == "Single Flush Door - Metal Frame: 820 x 2040").unwrap()["id"].as_u64().unwrap();
        // placed from the wall's right, where the family's interior lies unflipped
        let d = call(&mut s, "place_instance", json!({ "type_id": door, "host_id": w, "point": [1500, -200], "flip_hand": true }))["id"].as_u64().unwrap();
        let rows = |s: &mut Session, id: u64| -> Vec<Value> {
            let d = call(s, "describe", json!({ "id": id }));
            d["groups"].as_array().unwrap().iter().flat_map(|g| g["rows"].as_array().unwrap().clone()).collect()
        };
        let flag = |s: &mut Session, id: u64, label: &str| rows(s, id).iter().find(|r| r["label"] == label).unwrap()["raw"].as_bool().unwrap();
        assert!(flag(&mut s, d, "Flip Hand"), "placing with the hand flip set is stored");

        // Space on a selected door steps (facing, hand): 01 -> 11 -> 10 -> 00
        call(&mut s, "flip_instances", json!({ "ids": [d] }));
        assert!(flag(&mut s, d, "Flip Facing") && flag(&mut s, d, "Flip Hand"));
        call(&mut s, "flip_instances", json!({ "ids": [d] }));
        assert!(flag(&mut s, d, "Flip Facing") && !flag(&mut s, d, "Flip Hand"));
        call(&mut s, "undo", json!({}));
        assert!(flag(&mut s, d, "Flip Facing") && flag(&mut s, d, "Flip Hand"), "each flip is one undo step");

        // walls flip as one undo step (the layer mirroring itself is covered in openarch-model with a layered type)
        call(&mut s, "flip_walls", json!({ "ids": [w] }));
        assert!(rows(&mut s, w).iter().any(|r| r["label"] == "Flipped" && r["raw"] == true));
        call(&mut s, "undo", json!({}));
        assert!(rows(&mut s, w).iter().any(|r| r["label"] == "Flipped" && r["raw"] == false));
        call(&mut s, "patch_wall", json!({ "id": w, "patch": { "flipped": true } }));
        assert!(rows(&mut s, w).iter().any(|r| r["label"] == "Flipped" && r["raw"] == true));
        let f = call(&mut s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": [0, 5000], "end": [6000, 5000], "flipped": true }))["id"].as_u64().unwrap();
        call(&mut s, "flip_walls", json!({ "ids": [f] }));
        assert!(s.handle("flip_instances", &json!({ "ids": [w] })).is_err(), "walls are not doors");
    }

    #[test]
    fn a_3d_views_sun_moments_studies_and_location() {
        let (mut s, _lvl, _wt, _view) = setup();
        let v3 = call(&mut s, "doc_info", json!({}))["views"].as_array().unwrap().iter().find(|v| v["view_kind"] == "three_d").unwrap()["id"].as_u64().unwrap();
        // View > 3D View opens {3D}, and makes it again once deleted
        assert_eq!(call(&mut s, "default_3d_view", json!({}))["id"].as_u64(), Some(v3));
        call(&mut s, "delete", json!({ "ids": [v3] }));
        let again = call(&mut s, "default_3d_view", json!({}));
        assert_eq!(again["made"], true);
        call(&mut s, "undo", json!({}));
        call(&mut s, "undo", json!({}));
        assert!(s.doc.view(v3).is_some());
        // the Graphic Display Options box reads the view's settings; its Properties have the Edit... row
        let g = call(&mut s, "graphic_display", json!({ "view_id": v3 }));
        assert_eq!((g["kind"].as_str(), g["locked"].as_bool(), g["graphic_display"]["show_edges"].as_bool()), (Some("three_d"), Some(false), Some(true)));
        let rows: Vec<Value> = call(&mut s, "describe", json!({ "id": v3 }))["groups"].as_array().unwrap().iter().flat_map(|g| g["rows"].as_array().unwrap().clone()).collect();
        assert!(rows.iter().any(|r| r["label"] == "Graphic Display Options" && r["dialog"] == "graphic_display"));
        // a new view: lighting relative to the view, no frames, Perth assumed
        let r = call(&mut s, "sun", json!({ "view_id": v3 }));
        assert_eq!(r["settings"]["mode"], "lighting");
        assert!(r["place"]["assumed"].as_bool().unwrap() && r["frames"].as_array().unwrap().is_empty());
        // a moment: winter noon in Perth, the sun low in the north
        let r = call(&mut s, "set_sun", json!({ "view_id": v3, "patch": { "mode": "still", "date": "2026-06-21", "time_min": 720, "sun_path": true, "cast_shadows": true } }));
        let alt = r["current"]["altitude"].as_f64().unwrap();
        assert!((alt - 34.5).abs() < 1.0, "{alt}");
        assert!(r["current"]["dir"][1].as_f64().unwrap() > 0.7, "north is up the plan: {}", r["current"]["dir"]);
        assert!(r["path"]["ring"].as_array().unwrap().len() > 90 && r["cast_shadows"] == true);
        // a study: hourly from 9 to 3, stepped
        let r = call(&mut s, "set_sun", json!({ "view_id": v3, "patch": { "mode": "single_day", "frame": 3 } }));
        assert_eq!((r["frames"].as_array().unwrap().len(), r["frame"].as_u64()), (7, Some(3)));
        assert!(r["current"]["label"].as_str().unwrap().ends_with("12:00"));
        // bad settings are refused
        assert!(s.handle("set_sun", &json!({ "view_id": v3, "patch": { "interval_min": 20 } })).is_err());
        assert!(s.handle("set_sun", &json!({ "view_id": v3, "patch": { "date": "2026-02-30" } })).is_err());
        // the project's location: Hobart (UTC+10), the sun lower at winter noon
        call(&mut s, "patch_project_location", json!({ "patch": { "latitude_deg": -42.88, "longitude_deg": 147.33, "time_zone_hours": 10.0 } }));
        let r = call(&mut s, "set_sun", json!({ "view_id": v3, "patch": { "mode": "still" } }));
        assert!(!r["place"]["assumed"].as_bool().unwrap());
        assert!(r["current"]["altitude"].as_f64().unwrap() < 26.0, "{}", r["current"]["altitude"]);
        assert!(s.handle("patch_project_location", &json!({ "patch": { "latitude_deg": 95.0 } })).is_err());
        // where the sun can be dragged: the day's track and the year's at this time
        assert!(r["track"].as_array().unwrap().len() > 50 && r["year"].as_array().unwrap().len() > 100, "{} {}", r["track"].as_array().unwrap().len(), r["year"].as_array().unwrap().len());
        // daylight saving: Sydney's clock in January is an hour on, so 13:00 is standard noon
        call(&mut s, "patch_project_location", json!({ "patch": { "latitude_deg": -33.87, "longitude_deg": 151.21, "time_zone_hours": 10.0, "daylight_saving": "none" } }));
        let noon = call(&mut s, "set_sun", json!({ "view_id": v3, "patch": { "date": "2026-01-15", "time_min": 720 } }))["current"]["altitude"].as_f64().unwrap();
        call(&mut s, "patch_project_location", json!({ "patch": { "daylight_saving": "australia" } }));
        let one = call(&mut s, "set_sun", json!({ "view_id": v3, "patch": { "time_min": 780 } }))["current"]["altitude"].as_f64().unwrap();
        assert!((noon - one).abs() < 1e-9, "{noon} {one}");
        // ambient shadows switch on with the sun's other settings
        assert_eq!(call(&mut s, "set_sun", json!({ "view_id": v3, "patch": { "ambient_shadows": true } }))["ambient_shadows"], true);
        // one undo step takes the last change back
        call(&mut s, "undo", json!({}));
        assert_eq!(call(&mut s, "sun", json!({ "view_id": v3 }))["ambient_shadows"], false);
    }

    #[test]
    fn design_options_decide_what_plans_schedules_openings_and_ifc_show() {
        let (mut s, lvl, wt, view) = setup();
        let wall = |s: &mut Session, a: [i64; 2], b: [i64; 2]| call(s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": a, "end": b, "height_mm": 2700 }))["id"].as_u64().unwrap();
        let main = wall(&mut s, [0, 0], [6000, 0]);
        let d = call(&mut s, "design_option_op", json!({ "op": "add_set", "name": "Entry" }));
        let set = d["sets"][0]["id"].as_u64().unwrap();
        let a = d["sets"][0]["options"][0]["id"].as_u64().unwrap();
        let d = call(&mut s, "design_option_op", json!({ "op": "add_option", "set": set }));
        let b = d["sets"][0]["options"][1]["id"].as_u64().unwrap();
        // a wall in each option; a door in B in the main wall
        call(&mut s, "set_active_option", json!({ "option": a }));
        let wa = wall(&mut s, [0, 2000], [6000, 2000]);
        call(&mut s, "set_active_option", json!({ "option": b }));
        let wb = wall(&mut s, [0, 3000], [6000, 3000]);
        let info = call(&mut s, "doc_info", json!({}));
        let door = info["family_types"].as_array().unwrap().iter().find(|t| t["label"] == "Single Flush Door - Metal Frame: 820 x 2040").unwrap()["id"].as_u64().unwrap();
        let dr = call(&mut s, "place_instance", json!({ "type_id": door, "host_id": main, "point": [1500, -200] }))["id"].as_u64().unwrap();
        // while B is edited the plan (Automatic) shows B: its wall, its door cutting the main wall
        let look = |s: &mut Session| {
            let plan = call(s, "plan", json!({ "view_id": view }));
            let walls: Vec<u64> = plan["walls"].as_array().unwrap().iter().map(|x| x["id"].as_u64().unwrap()).collect();
            let pieces = plan["walls"].as_array().unwrap().iter().find(|x| x["id"] == main).unwrap()["pieces"].as_array().unwrap().len();
            (walls, pieces, plan["inserts"].as_array().unwrap().len())
        };
        assert_eq!(look(&mut s), (vec![main, wb], 2, 1));
        // the main model: Automatic shows the primary (A); B's door does not cut the main wall
        call(&mut s, "set_active_option", json!({ "option": null }));
        assert_eq!(look(&mut s), (vec![main, wa], 1, 0));
        // Properties: the element's option, the view's choice per set
        let rows = |s: &mut Session, id: u64, g: &str| call(s, "describe", json!({ "id": id }))["groups"].as_array().unwrap().iter().find(|x| x["name"] == g).map(|x| x["rows"].clone());
        assert_eq!(rows(&mut s, wb, "Design Options").unwrap()[0]["value"], "Entry: Option 2");
        assert_eq!(rows(&mut s, view, "Design Options").unwrap()[0]["value"], "<Automatic> (Option 1 (primary))");
        // the view set to B shows B whatever is edited
        call(&mut s, "set_view_option", json!({ "id": view, "patch": { "set": set, "option": b } }));
        assert_eq!(look(&mut s), (vec![main, wb], 2, 1));
        // a schedule lists the main model and the primary unless set otherwise
        let ws = call(&mut s, "add_schedule", json!({ "category": "Walls" }))["id"].as_u64().unwrap();
        call(&mut s, "set_schedule", json!({ "id": ws, "def": { "category": "Walls", "fields": [{ "name": "Length", "kind": "instance" }] } }));
        let ids = |s: &mut Session| { let t = call(s, "schedule_table", json!({ "id": ws })); let mut v: Vec<u64> = t["rows"].as_array().unwrap().iter().filter(|r| r["kind"] == "item").flat_map(|r| r["ids"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap()).collect::<Vec<_>>()).collect(); v.sort(); v };
        assert_eq!(ids(&mut s), vec![main, wa]);
        call(&mut s, "set_view_option", json!({ "id": ws, "patch": { "set": set, "option": b } }));
        assert_eq!(ids(&mut s), vec![main, wb]);
        // IFC: the main model and the primary
        let dir = std::env::temp_dir().join(format!("openarch-options-ifc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("o.ifc");
        call(&mut s, "export_ifc", json!({ "path": path.to_string_lossy() }));
        let f = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(f.matches("IFCWALL(").count() + f.matches("IFCWALLSTANDARDCASE(").count(), 2, "main and A's wall");
        assert!(!f.contains("IFCDOOR("), "B's door is not exported");
        // a main-model door cannot go in A's wall
        assert!(s.handle("place_instance", &json!({ "type_id": door, "host_id": wa, "point": [1500, 1800] })).is_err());
        let _ = dr;
    }

    #[test]
    fn building_outlines_and_automatic_ceilings_follow_the_active_phase() {
        let (mut s, lvl, wt, view) = setup();
        let wall = |s: &mut Session, a: [i64; 2], b: [i64; 2]| call(s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": a, "end": b, "height_mm": 2700 }))["id"].as_u64().unwrap();
        // an existing 6 x 4 m box with a new 3 m extension off its east wall
        let old: Vec<u64> = [([0, 0], [6000, 0]), ([6000, 0], [6000, 4000]), ([6000, 4000], [0, 4000]), ([0, 4000], [0, 0])].into_iter().map(|(a, b)| wall(&mut s, a, b)).collect();
        for (a, b) in [([6000, 0], [9000, 0]), ([9000, 0], [9000, 4000]), ([9000, 4000], [6000, 4000])] {
            wall(&mut s, a, b);
        }
        let ph = call(&mut s, "phasing", json!({}));
        let phase = |n: &str| ph["phases"].as_array().unwrap().iter().find(|p| p["name"] == n).unwrap()["id"].as_u64().unwrap();
        call(&mut s, "set_element_phases", json!({ "ids": old, "patch": { "created": phase("Existing") } }));
        let outline = |s: &Session| s.doc.building_outlines(lvl, 1200.0).iter().map(|r| openarch_model::geom::signed_area(r).abs() / 1e6).sum::<f64>();
        let new = outline(&s);
        call(&mut s, "set_view_phase", json!({ "id": view, "patch": { "phase": phase("Existing") } }));
        call(&mut s, "active_view", json!({ "view_id": view }));
        let existing = outline(&s);
        assert!(new > existing * 1.3 && existing > 20.0, "{new} {existing}");
        // an automatic ceiling in the extension: nothing encloses it before it is built
        assert!(s.doc.ceiling_region_at(lvl, 2400.0, openarch_model::geom::Point::new(7500.0, 2000.0)).is_none());
        call(&mut s, "set_view_phase", json!({ "id": view, "patch": { "phase": phase("New Construction") } }));
        call(&mut s, "active_view", json!({ "view_id": view }));
        assert!(s.doc.ceiling_region_at(lvl, 2400.0, openarch_model::geom::Point::new(7500.0, 2000.0)).is_some());
    }

    #[test]
    fn rooms_schedules_and_ifc_follow_the_phase() {
        let (mut s, lvl, wt, view) = setup();
        let wall = |s: &mut Session, a: [i64; 2], b: [i64; 2]| call(s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": a, "end": b, "height_mm": 2700 }))["id"].as_u64().unwrap();
        let box_walls: Vec<u64> = [([0, 0], [6000, 0]), ([6000, 0], [6000, 4000]), ([6000, 4000], [0, 4000]), ([0, 4000], [0, 0])].into_iter().map(|(a, b)| wall(&mut s, a, b)).collect();
        wall(&mut s, [3000, 0], [3000, 4000]);
        let ph = call(&mut s, "phasing", json!({}));
        let phase = |n: &str| ph["phases"].as_array().unwrap().iter().find(|p| p["name"] == n).unwrap()["id"].as_u64().unwrap();
        call(&mut s, "set_element_phases", json!({ "ids": box_walls, "patch": { "created": phase("Existing") } }));
        // a room placed in the Existing plan fills the whole box: the new wall is not there yet
        call(&mut s, "set_view_phase", json!({ "id": view, "patch": { "phase": phase("Existing") } }));
        call(&mut s, "active_view", json!({ "view_id": view }));
        let old = call(&mut s, "add_room", json!({ "level_id": lvl, "point": [1000, 2000], "view_id": view }))["id"].as_u64().unwrap();
        let area = |s: &mut Session, id: u64| {
            let g = call(s, "describe", json!({ "id": id }))["groups"].as_array().unwrap().clone();
            g.iter().find(|g| g["name"] == "Dimensions").unwrap()["rows"][0]["raw"].as_f64().unwrap()
        };
        let whole = area(&mut s, old);
        assert!(whole > 20.0, "{whole}");
        let room_phase = |s: &mut Session, id: u64| {
            let g = call(s, "describe", json!({ "id": id }))["groups"].as_array().unwrap().clone();
            g.iter().find(|g| g["name"] == "Phasing").unwrap()["rows"][0]["value"].as_str().unwrap().to_string()
        };
        assert_eq!(room_phase(&mut s, old), "Existing");
        // the proposed plan's room is bounded by the new wall too
        call(&mut s, "set_view_phase", json!({ "id": view, "patch": { "phase": phase("New Construction") } }));
        call(&mut s, "active_view", json!({ "view_id": view }));
        let new = call(&mut s, "add_room", json!({ "level_id": lvl, "point": [1000, 2000], "view_id": view }))["id"].as_u64().unwrap();
        let half = area(&mut s, new);
        assert!(half < whole * 0.6 && half > whole * 0.4, "{half} of {whole}");
        assert_eq!(room_phase(&mut s, new), "New Construction");
        // each plan shows its own phase's rooms and tags
        let rooms_in = |s: &mut Session| {
            let p = call(s, "plan", json!({ "view_id": view }));
            (p["rooms"].as_array().unwrap().iter().map(|r| r["id"].as_u64().unwrap()).collect::<Vec<_>>(), p["room_tags"].as_array().unwrap().len())
        };
        assert_eq!(rooms_in(&mut s), (vec![new], 1));
        call(&mut s, "set_view_phase", json!({ "id": view, "patch": { "phase": phase("Existing") } }));
        assert_eq!(rooms_in(&mut s), (vec![old], 1));
        // schedules: a room schedule lists its phase's rooms; a wall schedule what its phase and filter show
        let items = |t: &Value| t["rows"].as_array().unwrap().iter().filter(|r| r["kind"] == "item").count();
        let rs = call(&mut s, "add_schedule", json!({ "category": "Rooms" }))["id"].as_u64().unwrap();
        call(&mut s, "set_schedule", json!({ "id": rs, "def": { "category": "Rooms", "fields": [{ "name": "Number", "kind": "instance" }, { "name": "Area", "kind": "instance" }] } }));
        let t = call(&mut s, "schedule_table", json!({ "id": rs }));
        assert_eq!(items(&t), 1);
        assert_eq!(t["rows"].as_array().unwrap().iter().find(|r| r["kind"] == "item").unwrap()["ids"][0].as_u64(), Some(new));
        call(&mut s, "set_view_phase", json!({ "id": rs, "patch": { "phase": phase("Existing") } }));
        let t = call(&mut s, "schedule_table", json!({ "id": rs }));
        assert_eq!(t["rows"].as_array().unwrap().iter().find(|r| r["kind"] == "item").unwrap()["ids"][0].as_u64(), Some(old));
        let srows = call(&mut s, "describe", json!({ "id": rs }))["groups"].as_array().unwrap().iter().find(|g| g["name"] == "Phasing").unwrap()["rows"].clone();
        assert_eq!(srows[1]["value"], "Existing");
        let ws = call(&mut s, "add_schedule", json!({ "category": "Walls" }))["id"].as_u64().unwrap();
        call(&mut s, "set_schedule", json!({ "id": ws, "def": { "category": "Walls", "fields": [{ "name": "Phase Created", "kind": "instance" }] } }));
        assert_eq!(items(&call(&mut s, "schedule_table", json!({ "id": ws }))), 5);
        call(&mut s, "set_view_phase", json!({ "id": ws, "patch": { "phase": phase("Existing") } }));
        assert_eq!(items(&call(&mut s, "schedule_table", json!({ "id": ws }))), 4);
        // IFC: New Construction has both walls' kinds and its own room; Existing leaves the new wall out
        call(&mut s, "set_view_phase", json!({ "id": view, "patch": { "phase": phase("New Construction") } }));
        call(&mut s, "demolish", json!({ "view_id": view, "ids": [box_walls[1]] }));
        let dir = std::env::temp_dir().join(format!("openarch-phase-ifc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let export = |s: &mut Session, phase: Option<u64>| {
            let path = dir.join("p.ifc");
            call(s, "export_ifc", json!({ "path": path.to_string_lossy(), "phase": phase }));
            std::fs::read_to_string(&path).unwrap()
        };
        let f = export(&mut s, None);
        assert_eq!(f.matches("IFCSPACE(").count(), 1);
        assert!(f.contains("'Status',$,(IFCLABEL('NEW'))") && f.contains("'Status',$,(IFCLABEL('EXISTING'))") && f.contains("'Status',$,(IFCLABEL('DEMOLISH'))"));
        assert!(f.contains("'OpenArch_Phasing'") && f.contains("'Phase Demolished',$,IFCLABEL('New Construction')"));
        let e = export(&mut s, Some(phase("Existing")));
        assert_eq!(e.matches("IFCSPACE(").count(), 1);
        // in the Existing phase the old walls are its new work, and nothing is demolished yet
        assert!(e.contains("IFCLABEL('NEW')") && !e.contains("IFCLABEL('EXISTING')") && !e.contains("IFCLABEL('DEMOLISH')"));
        assert!(e.matches("IFCWALL").count() < f.matches("IFCWALL").count());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_hosted_door_tells_the_plan_where_its_flip_controls_go() {
        let (mut s, lvl, wt, view) = setup();
        let w = call(&mut s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": [0, 0], "end": [6000, 0], "height_mm": 2700 }))["id"].as_u64().unwrap();
        let info = call(&mut s, "doc_info", json!({}));
        let door = info["family_types"].as_array().unwrap().iter().find(|t| t["label"] == "Single Flush Door - Metal Frame: 820 x 2040").unwrap()["id"].as_u64().unwrap();
        // placed from the wall's right (-y), so the family's interior is there and its exterior on +y
        let d = call(&mut s, "place_instance", json!({ "type_id": door, "host_id": w, "point": [1500, -200] }))["id"].as_u64().unwrap();
        let flip = |s: &mut Session| call(s, "plan", json!({ "view_id": view }))["inserts"].as_array().unwrap().iter().find(|x| x["id"] == d).unwrap()["flip"].clone();
        let f = flip(&mut s);
        let num = |v: &Value| v.as_f64().unwrap();
        assert!((num(&f["at"][0]) - 1500.0).abs() < 1e-6 && num(&f["at"][1]) > 1.0, "on the exterior face, at the door's centre: {f}");
        assert!((num(&f["out"][1]) - 1.0).abs() < 1e-9 && (num(&f["along"][0]) - 1.0).abs() < 1e-9);
        assert_eq!((f["facing"].as_bool(), f["hand"].as_bool()), (Some(false), Some(false)));
        // the facing control flips the facing alone: the controls go to the other face
        call(&mut s, "patch_instance", json!({ "id": d, "patch": { "flip_facing": true } }));
        let g = flip(&mut s);
        assert!(num(&g["at"][1]) < -1.0 && (num(&g["out"][1]) + 1.0).abs() < 1e-9, "{g}");
        assert_eq!((g["facing"].as_bool(), g["hand"].as_bool()), (Some(true), Some(false)));
        call(&mut s, "patch_instance", json!({ "id": d, "patch": { "flip_hand": true } }));
        assert_eq!(flip(&mut s)["hand"].as_bool(), Some(true));
        call(&mut s, "undo", json!({}));
        assert_eq!(flip(&mut s)["hand"].as_bool(), Some(false), "each flip is one undo step");
    }

    #[test]
    fn pinned_elements_refuse_delete_and_flip_until_unpinned() {
        let (mut s, lvl, wt, view) = setup();
        let w = call(&mut s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": [0, 0], "end": [6000, 0], "height_mm": 2700 }))["id"].as_u64().unwrap();
        let o = call(&mut s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": [0, 3000], "end": [6000, 3000], "height_mm": 2700 }))["id"].as_u64().unwrap();
        call(&mut s, "pin", json!({ "ids": [w] }));
        let plan = call(&mut s, "plan", json!({ "view_id": view }));
        let pinned: Vec<(u64, bool)> = plan["walls"].as_array().unwrap().iter().map(|x| (x["id"].as_u64().unwrap(), x["pinned"].as_bool().unwrap())).collect();
        assert!(pinned.contains(&(w, true)) && pinned.contains(&(o, false)));
        assert!(s.handle("delete", &json!({ "ids": [w] })).unwrap_err().contains("pinned"));
        assert!(s.handle("flip_walls", &json!({ "ids": [w, o] })).unwrap_err().contains("pinned"));
        call(&mut s, "delete", json!({ "ids": [o] }));
        // unpin through the Properties row, which is a plain patch, and the wall is free again
        call(&mut s, "patch_wall", json!({ "id": w, "patch": { "pinned": false } }));
        call(&mut s, "flip_walls", json!({ "ids": [w] }));
        call(&mut s, "pin", json!({ "ids": [w] }));
        call(&mut s, "undo", json!({}));
        assert!(s.handle("delete", &json!({ "ids": [w] })).is_ok(), "undo of Pin unpins");
    }

    #[test]
    fn modify_commands_move_copy_rotate_mirror_offset_trim_and_align() {
        let (mut s, lvl, wt, view) = setup();
        let add = |s: &mut Session, a: [i32; 2], b: [i32; 2]| call(s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": a, "end": b, "height_mm": 2700 }))["id"].as_u64().unwrap();
        let a = add(&mut s, [0, 0], [4000, 0]);
        let b = add(&mut s, [4000, 0], [4000, 3000]);
        let ends = |s: &mut Session, id: u64| -> (Value, Value) {
            let plan = call(s, "plan", json!({ "view_id": view }));
            let w = plan["walls"].as_array().unwrap().iter().find(|w| w["id"] == id).unwrap().clone();
            (w["start"].clone(), w["end"].clone())
        };
        call(&mut s, "transform", json!({ "ids": [a], "kind": "move", "dx": 0, "dy": 500 }));
        assert_eq!(ends(&mut s, b).0, json!([4000.0, 500.0]), "the joined wall follows");
        let copies = call(&mut s, "transform", json!({ "ids": [a, b], "kind": "move", "copy": true, "dx": 0, "dy": 6000 }))["ids"].as_array().unwrap().len();
        assert_eq!(copies, 2);
        let r = call(&mut s, "transform", json!({ "ids": [a], "kind": "rotate", "cx": 0, "cy": 500, "angle_deg": 90 }));
        assert_eq!(r["ids"], json!([a]));
        call(&mut s, "undo", json!({}));
        let m = call(&mut s, "transform", json!({ "ids": [a], "kind": "mirror", "a": [2000, 0], "b": [2000, 1], "copy": true }))["ids"][0].as_u64().unwrap();
        assert_eq!(ends(&mut s, m).0, json!([4000.0, 500.0]));
        assert!(s.handle("transform", &json!({ "ids": [a], "kind": "scale" })).is_err());
        let o = call(&mut s, "offset", json!({ "ids": [a], "dist": 250, "copy": true }))["ids"][0].as_u64().unwrap();
        assert_eq!(ends(&mut s, o).0, json!([0.0, 750.0]));
        // trim the offset copy back to the second wall's line, then align it onto y = 900
        call(&mut s, "trim", json!({ "mode": "single", "wall": o, "pick": [100, 750], "boundary": b }));
        call(&mut s, "align", json!({ "ids": [o], "reference": [[0, 900], [10, 900]], "target": [[0, 750], [4000, 750]] }));
        assert_eq!(ends(&mut s, o).0, json!([0.0, 900.0]));
        assert!(s.handle("align", &json!({ "ids": [o], "reference": [[0, 900], [10, 900]], "target": [[0, 900], [4000, 900]] })).is_err());
    }

    #[test]
    fn images_go_in_views_and_on_sheets() {
        let (mut s, _, _, view) = setup();
        // a real 1 x 1 PNG
        let png = base64_decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==").unwrap();
        let path = std::env::temp_dir().join(format!("openarch-img-{}.png", std::process::id()));
        std::fs::write(&path, &png).unwrap();
        let i = call(&mut s, "add_image", json!({ "view_id": view, "path": path.to_string_lossy(), "point": [1000, 1000] }))["id"].as_u64().unwrap();
        let plan = call(&mut s, "plan", json!({ "view_id": view }));
        let img = plan["images"].as_array().unwrap().iter().find(|x| x["id"] == i).unwrap().clone();
        assert_eq!((img["width_mm"].as_f64(), img["height_mm"].as_f64()), (Some(10.0), Some(10.0)));
        assert!(img.get("data").is_none(), "the picture is sent on its own");
        let d = call(&mut s, "image_data", json!({ "id": i }));
        assert_eq!((d["mime"].as_str(), base64_decode(d["data"].as_str().unwrap()).unwrap()), (Some("image/png"), png.clone()));
        // width in Properties; the picture can't be swapped by a patch; move and copy; rotate refused
        call(&mut s, "patch_image", json!({ "id": i, "patch": { "width_mm": 40, "data": "AAAA" } }));
        assert_eq!((s.doc.image(i).unwrap().width_mm, s.doc.image(i).unwrap().data.len() > 4), (40.0, true));
        assert!(s.handle("patch_image", &json!({ "id": i, "patch": { "width_mm": 0 } })).is_err());
        call(&mut s, "transform", json!({ "ids": [i], "kind": "move", "dx": 500, "dy": 0, "copy": true }));
        assert!(s.handle("transform", &json!({ "ids": [i], "kind": "rotate", "cx": 0, "cy": 0, "angle_deg": 90 })).is_err());
        // on a sheet; not a picture refused
        let sheet = call(&mut s, "add_sheet", json!({ "name": "Cover" }))["id"].as_u64().unwrap();
        call(&mut s, "add_image", json!({ "view_id": sheet, "path": path.to_string_lossy(), "point": [100, 100], "width_mm": 60 }));
        assert_eq!(call(&mut s, "sheet", json!({ "id": sheet }))["images"][0]["width_mm"], 60.0);
        std::fs::write(&path, b"not a picture").unwrap();
        assert!(s.handle("add_image", &json!({ "view_id": sheet, "path": path.to_string_lossy(), "point": [0, 0] })).is_err());
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn symbols_place_in_views_and_on_sheets() {
        let (mut s, _, _, view) = setup();
        // the North Arrow comes with the first symbol, in the same undo step
        assert!(call(&mut s, "symbol_families", json!({}))["families"].as_array().unwrap().is_empty());
        let n = call(&mut s, "add_symbol", json!({ "view_id": view, "point": [1000, 2000] }))["id"].as_u64().unwrap();
        let fams = call(&mut s, "symbol_families", json!({}))["families"].clone();
        assert_eq!(fams[0]["name"], "North Arrow");
        let plan = call(&mut s, "plan", json!({ "view_id": view }));
        let sym = plan["symbols"].as_array().unwrap().iter().find(|x| x["id"] == n).unwrap().clone();
        assert!(sym["family"]["body"]["strokes"].as_array().unwrap().len() >= 2);
        assert!(sym["labels"].as_array().unwrap().iter().any(|l| l["lines"][0][0] == "N"));
        // rotate turns it; mirror is refused; Properties change the rotation
        call(&mut s, "transform", json!({ "ids": [n], "kind": "rotate", "cx": 1000, "cy": 2000, "angle_deg": 30 }));
        assert!((s.doc.symbol(n).unwrap().rotation_deg - 30.0).abs() < 1e-9);
        assert!(s.handle("transform", &json!({ "ids": [n], "kind": "mirror", "a": [0, 0], "b": [0, 10], "copy": false })).is_err());
        call(&mut s, "patch_symbol", json!({ "id": n, "patch": { "rotation_deg": -15 } }));
        assert!((s.doc.symbol(n).unwrap().rotation_deg - 345.0).abs() < 1e-9);
        // in a plan the North Arrow also turns by the angle to true north
        call(&mut s, "patch_project_location", json!({ "patch": { "angle_true_north_deg": 20.0 } }));
        let rot = call(&mut s, "plan", json!({ "view_id": view }))["symbols"].as_array().unwrap().iter().find(|x| x["id"] == n).unwrap()["rotation_deg"].as_f64().unwrap();
        assert!((rot.rem_euclid(360.0) - 5.0).abs() < 1e-9, "{rot}");
        // a second one reuses the family; on a sheet too
        let fam = fams[0]["id"].as_u64().unwrap();
        let sheet = call(&mut s, "add_sheet", json!({ "name": "Plans" }))["id"].as_u64().unwrap();
        call(&mut s, "add_symbol", json!({ "view_id": sheet, "family_id": fam, "point": [780, 60] }));
        assert_eq!(s.doc.symbol_families().len(), 1);
        assert_eq!(call(&mut s, "sheet", json!({ "id": sheet }))["symbols"].as_array().unwrap().len(), 1);
        // only generic annotation families; delete
        let tb = s.doc.annotation_families().iter().find(|(_, f)| f.kind == openarch_model::annotation::AnnotationKind::TitleBlock).unwrap().0;
        assert!(s.handle("add_symbol", &json!({ "view_id": view, "family_id": tb, "point": [0, 0] })).is_err());
        call(&mut s, "delete", json!({ "ids": [n] }));
        assert!(s.doc.symbol(n).is_none());        // a scale bar reads the view's scale: 5 m at 1:100 (50 mm of paper), 1 m at 1:20; never on a sheet
        let bar = call(&mut s, "add_symbol", json!({ "view_id": view, "builtin": "scale_bar", "point": [0, -3000] }))["id"].as_u64().unwrap();
        let texts = |s: &mut Session| -> Vec<String> {
            let plan = call(s, "plan", json!({ "view_id": view }));
            plan["symbols"].as_array().unwrap().iter().find(|x| x["id"] == bar).unwrap()["labels"].as_array().unwrap().iter().map(|l| l["lines"][0][0].as_str().unwrap_or("").to_string()).collect()
        };
        assert!(texts(&mut s).contains(&"5 m".to_string()) && texts(&mut s).contains(&"1 : 100".to_string()), "{:?}", texts(&mut s));
        call(&mut s, "patch_view", json!({ "id": view, "patch": { "settings": { "scale": 20 } } }));
        assert!(texts(&mut s).contains(&"1 m".to_string()), "{:?}", texts(&mut s));
        assert!(s.handle("add_symbol", &json!({ "view_id": sheet, "builtin": "scale_bar", "point": [0, 0] })).is_err());
        // a new generic annotation family; one in use cannot be deleted
        let datum = call(&mut s, "new_symbol_family", json!({ "name": "Datum" }))["id"].as_u64().unwrap();
        assert!(s.handle("new_symbol_family", &json!({ "name": "Datum" })).is_err());
        call(&mut s, "add_symbol", json!({ "view_id": view, "family_id": datum, "point": [0, 0] }));
        assert!(s.handle("delete_annotation_family", &json!({ "id": fam })).is_err(), "the North Arrow is on the sheet");
    }

    #[test]
    fn insulation_draws_as_loops_along_a_detail_line() {
        let (mut s, _, _, view) = setup();
        let line = |a: [f64; 2], b: [f64; 2]| json!({ "type": "line", "a": { "x": a[0], "y": a[1] }, "b": { "x": b[0], "y": b[1] } });
        let arc = json!({ "type": "arc", "start": { "x": 3000, "y": 0 }, "end": { "x": 0, "y": 3000 }, "centre": { "x": 0, "y": 0 }, "ccw": true });
        let ids = call(&mut s, "set_detail_lines", json!({ "view_id": view, "lines": [{ "curve": line([0.0, 0.0], [2700.0, 0.0]), "insulation": 90 }, { "curve": arc, "insulation": 90 }] }))["ids"].clone();
        let (ins, curved) = (ids[0].as_u64().unwrap(), ids[1].as_u64().unwrap());
        let plan = call(&mut s, "plan", json!({ "view_id": view }));
        let strokes = plan["detail"]["strokes"].as_array().unwrap();
        let pts = |id: u64| strokes.iter().find(|st| st["line"] == id).unwrap()["pts"].as_array().unwrap().clone();
        // 2700 long at 90 wide: 60 crossings (half the width each), 16 points each; it stays within the batt
        assert!(pts(ins).len() > 900, "{}", pts(ins).len());
        let ys: Vec<f64> = pts(ins).iter().map(|p| p[1].as_f64().unwrap() * 100.0).collect();
        assert!(ys.iter().all(|y| y.abs() <= 45.0 + 1e-6) && ys.iter().any(|y| (y.abs() - 45.0).abs() < 1.0));
        // on a curve it is dropped
        assert!(plan["detail_lines"].as_array().unwrap().iter().find(|l| l["id"] == curved).unwrap()["insulation"].is_null());
        // Properties: the width, which can change; bad widths refused
        let rows: Vec<Value> = call(&mut s, "describe", json!({ "id": ins }))["groups"].as_array().unwrap().iter().flat_map(|g| g["rows"].as_array().unwrap().clone()).collect();
        assert!(rows.iter().any(|r| r["label"] == "Insulation Width" && r["raw"] == 90.0));
        call(&mut s, "patch_detail_line", json!({ "id": ins, "patch": { "insulation": 140 } }));
        assert!(s.handle("patch_detail_line", &json!({ "id": ins, "patch": { "insulation": 1 } })).is_err());
        assert!(s.handle("patch_detail_line", &json!({ "id": curved, "patch": { "insulation": 90 } })).is_err());
    }

    #[test]
    fn legends_show_types_and_go_on_several_sheets() {
        let (mut s, _lvl, wt, plan) = setup();
        let info = call(&mut s, "doc_info", json!({}));
        let ft = info["floor_types"][0]["id"].as_u64().unwrap();
        let door = info["family_types"].as_array().unwrap().iter().find(|t| t["label"] == "Single Flush Door - Metal Frame: 820 x 2040").unwrap()["id"].as_u64().unwrap();
        let v = call(&mut s, "add_legend_view", json!({}))["id"].as_u64().unwrap();
        assert_eq!((s.doc.view(v).unwrap().name.as_str(), s.doc.view(v).unwrap().settings.scale), ("Legend 1", 50));
        let types = call(&mut s, "legend_types", json!({}));
        assert!(types["types"].as_array().unwrap().iter().any(|t| t["id"] == wt) && types["types"].as_array().unwrap().iter().any(|t| t["id"] == door));
        // a wall strip, a floor in section, a door in its stub of wall
        let w = call(&mut s, "add_legend_component", json!({ "view_id": v, "type_id": wt, "point": [0, 0], "length_mm": 2000 }))["id"].as_u64().unwrap();
        let f = call(&mut s, "add_legend_component", json!({ "view_id": v, "type_id": ft, "point": [0, -2000] }))["id"].as_u64().unwrap();
        let dr = call(&mut s, "add_legend_component", json!({ "view_id": v, "type_id": door, "point": [4000, 0] }))["id"].as_u64().unwrap();
        assert!(s.handle("add_legend_component", &json!({ "view_id": plan, "type_id": wt, "point": [0, 0] })).is_err(), "only in a legend");
        assert!(s.handle("add_legend_component", &json!({ "view_id": v, "type_id": v, "point": [0, 0] })).is_err(), "not a type");
        let p = call(&mut s, "plan", json!({ "view_id": v }));
        assert_eq!(p["legend"], true);
        let comps = p["legend_components"].as_array().unwrap();
        assert_eq!(comps.len(), 3);
        let ring = |id: u64| comps.iter().find(|c| c["id"] == id).unwrap()["ring"].clone();
        // the wall strip runs 2000 along; the door with its stubs is wider than the door
        assert!((ring(w)[1][0].as_f64().unwrap() - ring(w)[0][0].as_f64().unwrap() - 2000.0).abs() < 1.0, "{}", ring(w));
        let dw = ring(dr)[1][0].as_f64().unwrap() - ring(dr)[0][0].as_f64().unwrap();
        assert!(dw > 820.0 + 1000.0, "door and stubs: {dw}");
        let fills = p["detail"]["fills"].as_array().unwrap().iter().filter(|x| x["region"] == f).count();
        assert!(fills >= 1);
        // Properties: the type list and Host Length; a wall type can't go in section
        let props = call(&mut s, "describe", json!({ "id": w }));
        assert_eq!(props["target"]["method"], "patch_legend_component");
        call(&mut s, "patch_legend_component", json!({ "id": w, "patch": { "length_mm": 3000 } }));
        assert!(s.handle("patch_legend_component", &json!({ "id": w, "patch": { "dir": "section" } })).is_err());
        // move and copy; a rotate is refused
        let c = call(&mut s, "transform", json!({ "ids": [w], "kind": "move", "dx": 0, "dy": 1000, "copy": true }))["ids"][0].as_u64().unwrap();
        assert_eq!(s.doc.legend_component(c).unwrap().at, Point::new(0.0, 1000.0));
        assert!(s.handle("transform", &json!({ "ids": [w], "kind": "rotate", "cx": 0, "cy": 0, "angle_deg": 90 })).is_err());
        // on two sheets at once
        let a = call(&mut s, "add_sheet", json!({ "name": "A" }))["id"].as_u64().unwrap();
        let b = call(&mut s, "add_sheet", json!({ "name": "B" }))["id"].as_u64().unwrap();
        call(&mut s, "place_view", json!({ "sheet": a, "view": v, "centre": [200, 200] }));
        call(&mut s, "place_view", json!({ "sheet": b, "view": v, "centre": [200, 200] }));
        assert!(s.doc.sheet_views(a).len() == 1 && s.doc.sheet_views(b).len() == 1);
        // duplicate takes the components; delete takes them away
        let dup = call(&mut s, "duplicate_view", json!({ "id": v }))["id"].as_u64().unwrap();
        assert_eq!(s.doc.legend_components(dup).len(), 4);
        call(&mut s, "delete", json!({ "ids": [v] }));
        assert!(s.doc.legend_components(v).is_empty());
    }

    #[test]
    fn drafting_views_hold_detailing_duplicate_and_go_on_sheets() {
        let (mut s, lvl, wt, _) = setup();
        call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [6000, 0]}));
        let line = |a: [f64; 2], b: [f64; 2]| json!({ "type": "line", "a": { "x": a[0], "y": a[1] }, "b": { "x": b[0], "y": b[1] } });
        let v = call(&mut s, "add_drafting_view", json!({ "scale": 5 }))["id"].as_u64().unwrap();
        assert_eq!(s.doc.view(v).unwrap().name, "Drafting 1");
        assert!(s.handle("add_drafting_view", &json!({ "name": "Drafting 1" })).is_err());
        assert!(s.handle("add_drafting_view", &json!({ "scale": 0 })).is_err());
        call(&mut s, "set_detail_lines", json!({ "view_id": v, "lines": [{ "curve": line([0.0, 0.0], [1000.0, 0.0]) }, { "curve": line([0.0, 0.0], [0.0, 500.0]) }] }));
        // the plan canvas gets no model, only the view's own lines
        let p = call(&mut s, "plan", json!({ "view_id": v }));
        assert_eq!((p["drafting"].as_bool(), p["walls"].as_array().unwrap().len(), p["detail_lines"].as_array().unwrap().len(), p["view"]["scale"].as_u64()), (Some(true), 0, 2, Some(5)));
        // Duplicate takes the lines along
        let c = call(&mut s, "duplicate_view", json!({ "id": v }))["id"].as_u64().unwrap();
        assert_eq!(call(&mut s, "plan", json!({ "view_id": c }))["detail_lines"].as_array().unwrap().len(), 2);
        assert_eq!(s.doc.view(c).unwrap().view_kind, openarch_model::view::ViewKind::Drafting);
        // on a sheet it is as big as its lines at 1 : 5 with 10 mm round them: 220 x 120 mm
        let sheet = call(&mut s, "add_sheet", json!({ "name": "Details" }))["id"].as_u64().unwrap();
        call(&mut s, "place_view", json!({ "sheet": sheet, "view": v, "centre": [200, 200] }));
        let pv = s.doc.sheet_views(sheet).into_iter().find(|x| x.view == v).unwrap();
        assert_eq!((pv.drawing, pv.paper_size[0].round(), pv.paper_size[1].round()), ("plan", 220.0, 120.0));
        // deleting the view takes its lines (and its viewport)
        call(&mut s, "delete", json!({ "ids": [v] }));
        assert!(s.doc.detail_lines(v).is_empty() && s.doc.sheet_views(sheet).is_empty());
    }

    #[test]
    fn reference_planes_show_in_plans_unless_turned_off() {
        let (mut s, _lvl, _wt, view) = setup();
        let id = call(&mut s, "add_ref_plane", json!({ "a": [0.0, 0.0], "b": [0.0, 4000.0], "name": "A" }))["id"].as_u64().unwrap();
        let plan = call(&mut s, "plan", json!({ "view_id": view }));
        assert_eq!((plan["ref_planes"][0]["id"].as_u64(), plan["ref_planes"][0]["name"].as_str()), (Some(id), Some("A")));
        assert_eq!(call(&mut s, "describe", json!({ "id": id }))["target"]["method"], "patch_ref_plane");
        assert!(s.handle("add_ref_plane", &json!({ "a": [0.0, 0.0], "b": [0.0, 0.0] })).is_err());
        call(&mut s, "patch_ref_plane", json!({ "id": id, "patch": { "name": "Setout" } }));
        assert_eq!(s.doc.ref_plane(id).unwrap().name, "Setout");
        // Visibility/Graphics: the Reference Planes category off
        let mut v = s.doc.view(view).unwrap().clone();
        v.settings.overrides.annotation.insert("Reference Planes".into(), serde_json::from_value(json!({ "visible": false })).unwrap());
        s.doc.transact("vg", |tx| tx.update(view, Element::View(v))).unwrap();
        assert!(call(&mut s, "plan", json!({ "view_id": view }))["ref_planes"].as_array().unwrap().is_empty());
    }

    #[test]
    fn model_lines_are_drawn_in_their_levels_plans_and_in_3d() {
        let (mut s, _lvl, _wt, view) = setup();
        let line = |a: [f64; 2], b: [f64; 2]| json!({ "type": "line", "a": { "x": a[0], "y": a[1] }, "b": { "x": b[0], "y": b[1] } });
        let ids = call(&mut s, "set_model_lines", json!({ "view_id": view, "lines": [{ "curve": line([0.0, 0.0], [2000.0, 0.0]), "style": "Wide Lines" }] }))["ids"].clone();
        let id = ids[0].as_u64().unwrap();
        let plan = call(&mut s, "plan", json!({ "view_id": view }));
        assert_eq!((plan["model_lines"][0]["id"].as_u64(), plan["detail_lines"].as_array().unwrap().len()), (Some(id), 0));
        assert!(plan["detail"]["strokes"].as_array().unwrap().iter().any(|st| st["line"].as_u64() == Some(id)));
        assert_eq!(call(&mut s, "describe", json!({ "id": id }))["target"]["method"], "patch_model_line");
        call(&mut s, "patch_model_line", json!({ "id": id, "patch": { "style": "Thin Lines" } }));
        let scene = call(&mut s, "scene", json!({}));
        assert_eq!(scene["model_lines"][0]["pts"].as_array().unwrap().len(), 2);
        // hidden in the plan: not drawn there, and the session leaves it alone
        call(&mut s, "hide_elements", json!({ "view_id": view, "ids": [id] }));
        assert!(call(&mut s, "plan", json!({ "view_id": view }))["model_lines"].as_array().unwrap().is_empty());
        call(&mut s, "set_model_lines", json!({ "view_id": view, "lines": [] }));
        assert!(s.doc.model_line(id).is_some());
    }

    #[test]
    fn detail_lines_regions_and_text_notes_are_drawn_in_their_view_and_edited_through_the_api() {
        let (mut s, _lvl, _wt, view) = setup();
        let line = |a: [f64; 2], b: [f64; 2]| json!({ "type": "line", "a": { "x": a[0], "y": a[1] }, "b": { "x": b[0], "y": b[1] } });
        let r = call(&mut s, "set_detail_lines", json!({ "view_id": view, "lines": [{ "curve": line([0.0, 0.0], [2000.0, 0.0]), "style": "Wide Lines" }] }));
        let id = r["ids"][0].as_u64().unwrap();
        let plan = call(&mut s, "plan", json!({ "view_id": view }));
        assert_eq!(plan["detail_lines"][0]["id"], id);
        assert_eq!(plan["detail"]["strokes"][0]["line"], id);
        assert_eq!(plan["detail"]["strokes"][0]["pts"][1][0], 20.0, "paper mm at 1:100");
        assert!(plan["line_styles"].as_array().unwrap().iter().any(|x| x == "Thin Lines"));
        let d = call(&mut s, "describe", json!({ "id": id }));
        assert_eq!(d["kind"], "DetailLine");
        let edge = |a: [f64; 2], b: [f64; 2]| json!({ "curve": line(a, b), "subcategory": "Thin Lines" });
        let info = call(&mut s, "doc_info", json!({}));
        let t = info["filled_region_types"][0]["id"].as_u64().unwrap();
        let rid = call(&mut s, "add_detail_region", json!({ "view_id": view, "type_id": t, "edges": [edge([0.0, 0.0], [1000.0, 0.0]), edge([1000.0, 0.0], [1000.0, 1000.0]), edge([1000.0, 1000.0], [0.0, 0.0])] }))["id"].as_u64().unwrap();
        let sk = call(&mut s, "detail_region_sketch", json!({ "id": rid }));
        assert_eq!(sk["edges"].as_array().unwrap().len(), 3);
        assert_eq!(sk["edges"][0]["style"], "Thin Lines");
        let ty = call(&mut s, "describe_any_type", json!({ "id": t }));
        assert_eq!(ty["patch"], "patch_filled_region_type");
        // a text note with a leader, written with a text note type
        let tt = info["text_note_types"][0]["id"].as_u64().unwrap();
        let nid = call(&mut s, "add_text_note", json!({ "note": { "view": view, "at": { "x": 500.0, "y": 500.0 }, "text": "NOTE", "text_type": tt, "leaders": [{ "side": "left", "end": { "x": 0.0, "y": 0.0 } }] } }))["id"].as_u64().unwrap();
        let plan = call(&mut s, "plan", json!({ "view_id": view }));
        assert_eq!(plan["text_notes"][0]["text"]["lines"][0][0], "NOTE");
        assert_eq!(plan["text_notes"][0]["leaders"][0]["end"], json!([0.0, 0.0]));
        assert_eq!(call(&mut s, "describe", json!({ "id": nid }))["kind"], "TextNote");
        assert_eq!(call(&mut s, "describe_any_type", json!({ "id": tt }))["patch"], "patch_text_note_type");
        call(&mut s, "delete", json!({ "ids": [id, rid, nid] }));
        let plan = call(&mut s, "plan", json!({ "view_id": view }));
        assert!(plan["detail"]["strokes"].as_array().unwrap().is_empty() && plan["detail"]["fills"].as_array().unwrap().is_empty() && plan["text_notes"].as_array().unwrap().is_empty());
    }

    #[test]
    fn elevations_hold_detail_items_and_line_styles_are_renamed_and_deleted_through_the_api() {
        let (mut s, _lvl, _wt, _view) = setup();
        let info = call(&mut s, "doc_info", json!({}));
        let ev = info["views"].as_array().unwrap().iter().find(|v| v["view_kind"] == "elevation").unwrap()["id"].as_u64().unwrap();
        // text note types carry their style, so a note can be laid out before it is made
        assert!(info["text_note_types"][0]["style"]["size_mm"].as_f64().unwrap() > 0.0);
        let line = json!({ "type": "line", "a": { "x": -1000.0, "y": 500.0 }, "b": { "x": 1000.0, "y": 500.0 } });
        let id = call(&mut s, "set_detail_lines", json!({ "view_id": ev, "lines": [{ "curve": line, "style": "Thin Lines" }] }))["ids"][0].as_u64().unwrap();
        let tt = info["text_note_types"][0]["id"].as_u64().unwrap();
        call(&mut s, "add_text_note", json!({ "note": { "view": ev, "at": { "x": 0.0, "y": 2000.0 }, "text": "FLASHING", "text_type": tt } }));
        let e = call(&mut s, "elevation", json!({ "view_id": ev }));
        assert_eq!(e["detail_lines"][0]["id"], id);
        assert_eq!(e["detail"]["strokes"][0]["pts"][0], json!([-10.0, 5.0]), "the view's own frame, paper mm at 1:100");
        assert_eq!(e["text_notes"][0]["text"]["lines"][0][0], "FLASHING");
        assert!(e["line_styles"].as_array().unwrap().iter().any(|x| x == "Thin Lines"));
        // a 3D view takes none
        let three = info["views"].as_array().unwrap().iter().find(|v| v["view_kind"] == "three_d").unwrap()["id"].as_u64().unwrap();
        assert!(s.handle("set_detail_lines", &json!({ "view_id": three, "lines": [] })).is_err());
        // Line Styles: a new style, used, renamed, then deleted with its lines moved to another
        call(&mut s, "patch_object_styles", json!({ "patch": { "annotation": { "Lines": { "subcategories": { "Setout": { "projection_weight": 1, "cut_weight": null, "color": [255, 0, 0], "pattern": "Solid", "material": null, "subcategories": {}, "built_in": false } } } } } }));
        call(&mut s, "patch_detail_line", json!({ "id": id, "patch": { "style": "Setout" } }));
        assert_eq!(call(&mut s, "line_style_usage", json!({}))["Setout"], 1);
        call(&mut s, "rename_line_style", json!({ "from": "Setout", "to": "Set Out" }));
        assert_eq!(call(&mut s, "elevation", json!({ "view_id": ev }))["detail_lines"][0]["style"], "Set Out");
        assert!(s.handle("rename_line_style", &json!({ "from": "Thin Lines", "to": "Fine" })).is_err());
        call(&mut s, "delete_line_style", json!({ "name": "Set Out", "replace_with": "Wide Lines" }));
        assert_eq!(call(&mut s, "elevation", json!({ "view_id": ev }))["detail_lines"][0]["style"], "Wide Lines");
        assert!(!call(&mut s, "doc_info", json!({}))["line_styles"].as_array().unwrap().iter().any(|x| x == "Set Out"));
    }

    #[test]
    fn annotation_families_drive_the_level_head_and_marker_through_the_api() {
        let (mut s, _lvl, _wt, _view) = setup();
        let info = call(&mut s, "doc_info", json!({}));
        let fams = info["annotation_families"].as_array().unwrap();
        assert!(fams.iter().any(|f| f["kind"] == "level_head") && fams.iter().any(|f| f["kind"] == "elevation_marker") && fams.iter().any(|f| f["kind"] == "section_marker"));
        let head = fams.iter().find(|f| f["name"] == "Level Head - AHD").unwrap()["id"].as_u64().unwrap();
        let ty = info["level_types"][0]["id"].as_u64().unwrap();
        // the type picks the head; the elevation view sends it with its labels worked out
        call(&mut s, "patch_level_type", json!({ "id": ty, "patch": { "head": head } }));
        let ev = info["views"].as_array().unwrap().iter().find(|v| v["view_kind"] == "elevation").unwrap()["id"].as_u64().unwrap();
        let data = call(&mut s, "elevation", json!({ "view_id": ev }));
        assert_eq!(data["scale"], 100.0);
        let l1 = data["levels"].as_array().unwrap().iter().find(|l| l["name"] == "Level 1").unwrap();
        assert_eq!(l1["head"]["labels"][0]["lines"][0][0], "Level 1");
        assert_eq!(l1["head"]["labels"][1]["lines"][0][0], "3000 AHD");
        // the level type's line: Centre, weight 1, black by default; then weight 5, red, Dash
        assert_eq!((l1["line_pattern"].as_str(), l1["line_color"].clone()), (Some("Centre"), json!([0, 0, 0])));
        let thin = l1["line_width_mm"].as_f64().unwrap();
        call(&mut s, "patch_level_type", json!({ "id": ty, "patch": { "line_weight": 5, "line_color": [200, 0, 0], "line_pattern": "Dash" } }));
        let data = call(&mut s, "elevation", json!({ "view_id": ev }));
        let l = data["levels"].as_array().unwrap().iter().find(|l| l["name"] == "Level 1").unwrap().clone();
        assert!(l["line_width_mm"].as_f64().unwrap() > thin);
        assert_eq!((l["line_pattern"].as_str(), l["line_color"].clone()), (Some("Dash"), json!([200, 0, 0])));
        assert!(s.handle("patch_level_type", &json!({ "id": ty, "patch": { "line_weight": 17 } })).is_err());
        assert!(s.handle("patch_level_type", &json!({ "id": ty, "patch": { "line_pattern": "Wiggly" } })).is_err());
        let rows: Vec<String> = call(&mut s, "describe_any_type", json!({ "id": ty }))["groups"][0]["rows"].as_array().unwrap().iter().map(|r| r["label"].as_str().unwrap().to_string()).collect();
        assert_eq!(rows, ["Symbol", "Line Weight", "Line Color", "Line Pattern"]);
        // the level number is a label parameter; the family editor saves the whole family
        let mut f = call(&mut s, "annotation_family", json!({ "id": head }));
        assert!(f["params"].as_array().unwrap().iter().any(|p| p == "Level Number"));
        f["labels"][0]["params"] = json!([{ "param": "Level Number", "prefix": "L", "suffix": "", "sample": "1", "break": true }, { "param": "Name", "prefix": "", "suffix": "", "sample": "Ground" }]);
        call(&mut s, "set_annotation_family", json!({ "id": head, "family": f }));
        let lid = info["levels"].as_array().unwrap().iter().find(|l| l["name"] == "Level 1").unwrap()["id"].as_u64().unwrap();
        call(&mut s, "patch_level", json!({ "id": lid, "patch": { "number": "2" } }));
        let data = call(&mut s, "elevation", json!({ "view_id": ev }));
        let l1 = data["levels"].as_array().unwrap().iter().find(|l| l["name"] == "Level 1").unwrap();
        assert_eq!(l1["head"]["labels"][0]["lines"], json!([["L2"], ["Level 1"]]));
        let bad = f.clone();
        let mut bad = bad;
        bad["labels"][0]["params"][0]["param"] = json!("Width");
        assert!(s.handle("set_annotation_family", &json!({ "id": head, "family": bad })).is_err());
        // the family editor draws a family it is changing, groups a region's sketch into loops, and describes curves
        let paths = call(&mut s, "annotation_paths", json!({ "family": f }));
        assert!(!paths["body"]["strokes"].as_array().unwrap().is_empty());
        let edge = |a: [f64; 2], b: [f64; 2]| json!({ "curve": { "type": "line", "a": { "x": a[0], "y": a[1] }, "b": { "x": b[0], "y": b[1] } }, "subcategory": "" });
        let loops = call(&mut s, "annotation_region_loops", json!({ "edges": [edge([0.0, 0.0], [4.0, 0.0]), edge([4.0, 3.0], [4.0, 0.0]), edge([4.0, 3.0], [0.0, 0.0])] }));
        assert_eq!(loops["ok"], true);
        assert_eq!(loops["loops"][0].as_array().unwrap().len(), 3);
        let open = call(&mut s, "annotation_region_loops", json!({ "edges": [edge([0.0, 0.0], [4.0, 0.0]), edge([4.0, 0.0], [4.0, 3.0])] }));
        assert_eq!(open["ok"], false);
        let described = call(&mut s, "sketch_describe", json!({ "curves": [{ "type": "circle", "centre": { "x": 0.0, "y": 0.0 }, "radius": 400.0 }] }));
        assert!(described["curves"][0]["closed"] == true && described["curves"][0]["poly"].as_array().unwrap().len() > 8);
        // plan markers carry the family they are drawn with
        let plan = call(&mut s, "plan", json!({ "view_id": info["views"][0]["id"] }));
        assert!(plan["markers"][0]["family"]["pointer"]["fills"].as_array().unwrap().len() >= 1);
        // a level type is chosen in Properties
        let d = call(&mut s, "describe", json!({ "id": lid }));
        assert_eq!(d["type_id"], ty);
    }

    #[test]
    fn elevation_moves_lift_walls_windows_and_copies_in_one_step() {
        let (mut s, lvl, wt, _view) = setup();
        let w = call(&mut s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": [0, 0], "end": [6000, 0], "height_mm": 2700 }))["id"].as_u64().unwrap();
        let info = call(&mut s, "doc_info", json!({}));
        let win = info["family_types"].as_array().unwrap().iter().find(|t| t["label"] == "Fixed Window: 1210 x 1200").unwrap()["id"].as_u64().unwrap();
        let i = call(&mut s, "place_instance", json!({ "type_id": win, "host_id": w, "point": [4000, -50] }))["id"].as_u64().unwrap();
        let sill = |s: &mut Session| call(s, "describe", json!({ "id": i }));
        let before = sill(&mut s).to_string();
        call(&mut s, "move_vertical", json!({ "ids": [i], "dz": 150 }));
        assert_ne!(sill(&mut s).to_string(), before);
        call(&mut s, "undo", json!({}));
        assert_eq!(sill(&mut s).to_string(), before);
        // a wall lifts by its base offset, and a copy moves sideways and up as one step
        call(&mut s, "move_vertical", json!({ "ids": [w], "dz": 300 }));
        assert_eq!(call(&mut s, "describe", json!({ "id": w })).to_string().contains("300"), true);
        let n = call(&mut s, "move_vertical", json!({ "ids": [w], "dz": 0, "dx": 0, "dy": 5000, "copy": true }))["ids"].as_array().unwrap().len();
        // the wall and the window it hosts
        assert_eq!(n, 2);
        call(&mut s, "undo", json!({}));
        // pinned elements refuse, and an element with no height to change says so
        call(&mut s, "pin", json!({ "ids": [w] }));
        assert!(s.handle("move_vertical", &json!({ "ids": [w], "dz": 100 })).unwrap_err().contains("pinned"));
    }

    #[test]
    fn a_window_above_the_cut_plane_draws_overhead_unless_the_family_says_not() {
        let (mut s, lvl, wt, _view) = setup();
        let info = call(&mut s, "doc_info", json!({}));
        let fp = info["views"].as_array().unwrap().iter().find(|v| v["view_kind"] == "floor_plan").unwrap()["id"].clone();
        let w = call(&mut s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": [0, 0], "end": [4000, 0], "height_mm": 3000 }))["id"].as_u64().unwrap();
        let t = info["family_types"].as_array().unwrap().iter().find(|t| t["label"] == "Fixed Window: 1210 x 1200").unwrap().clone();
        let i = call(&mut s, "place_instance", json!({ "type_id": t["id"], "host_id": w, "point": [2000, 0] }))["id"].as_u64().unwrap();
        let ins = |s: &mut Session| call(s, "plan", json!({ "view_id": fp }))["inserts"].as_array().unwrap().iter().find(|x| x["id"] == i).unwrap().clone();
        assert_eq!(ins(&mut s)["display"], "cut");
        // a high window, its sill above the 1200 cut plane: dashed in the Overhead line style
        call(&mut s, "patch_instance", json!({ "id": i, "patch": { "values": { "Sill Height": 1500.0 } } }));
        let high = ins(&mut s);
        assert_eq!(high["display"], "overhead");
        assert_eq!(high["style"]["line"]["pattern"], "Dash", "{}", high["style"]);
        // the family can turn that off, and then it draws as seen
        let fid = t["family_id"].as_u64().unwrap();
        let def = call(&mut s, "family_def", json!({ "id": fid }));
        let mut settings = def["settings"].clone();
        assert_eq!(settings["dashed_above"], true);
        settings["dashed_above"] = json!(false);
        call(&mut s, "set_family_def", json!({ "id": fid, "settings": settings }));
        assert_eq!(ins(&mut s)["display"], "projection");
    }

    #[test]
    fn arrays_repeat_the_selection_linear_and_radial() {
        let (mut s, lvl, wt, _view) = setup();
        let info = call(&mut s, "doc_info", json!({}));
        let fp = info["views"].as_array().unwrap().iter().find(|v| v["view_kind"] == "floor_plan").unwrap()["id"].clone();
        let w = call(&mut s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": [0, 0], "end": [0, 1000], "height_mm": 2700 }))["id"].as_u64().unwrap();
        let starts = |s: &mut Session| {
            let mut v: Vec<(i64, i64)> = call(s, "plan", json!({ "view_id": fp }))["walls"].as_array().unwrap().iter().map(|w| (w["start"][0].as_f64().unwrap().round() as i64, w["start"][1].as_f64().unwrap().round() as i64)).collect();
            v.sort();
            v
        };
        // Move To 2nd: the vector is the spacing
        let out = call(&mut s, "array", json!({ "ids": [w], "kind": "linear", "dx": 1500, "dy": 0, "count": 4, "move_to": "second" }));
        assert_eq!(out["ids"].as_array().unwrap().len(), 3);
        assert_eq!(starts(&mut s), vec![(0, 0), (1500, 0), (3000, 0), (4500, 0)]);
        // one undo step takes the whole array away
        call(&mut s, "undo", json!({}));
        assert_eq!(starts(&mut s).len(), 1);
        // Move To Last: the vector reaches the last member
        call(&mut s, "array", json!({ "ids": [w], "kind": "linear", "dx": 3000, "dy": 0, "count": 4, "move_to": "last" }));
        assert_eq!(starts(&mut s), vec![(0, 0), (1000, 0), (2000, 0), (3000, 0)]);
        call(&mut s, "undo", json!({}));
        // radial, a full circle to the last member: four walls a quarter turn apart, none on the original
        call(&mut s, "array", json!({ "ids": [w], "kind": "radial", "cx": 0, "cy": -2000, "angle_deg": 360, "count": 4, "move_to": "last" }));
        assert_eq!(starts(&mut s), vec![(-2000, -2000), (0, -4000), (0, 0), (2000, -2000)]);
        call(&mut s, "undo", json!({}));
        // radial Move To 2nd: the angle is the step
        call(&mut s, "array", json!({ "ids": [w], "kind": "radial", "cx": 0, "cy": -2000, "angle_deg": 90, "count": 3, "move_to": "second" }));
        assert_eq!(starts(&mut s), vec![(-2000, -2000), (0, -4000), (0, 0)]);
        call(&mut s, "undo", json!({}));
        // refused: too few or too many, a zero vector or angle, pinned elements
        let err = |s: &mut Session, a: Value| s.handle("array", &a).unwrap_err();
        assert!(err(&mut s, json!({ "ids": [w], "kind": "linear", "dx": 100, "dy": 0, "count": 1 })).contains("from 2 to 200"));
        assert!(err(&mut s, json!({ "ids": [w], "kind": "radial", "cx": 0, "cy": 0, "angle_deg": 90, "count": 2 })).contains("from 3 to 200"));
        assert!(err(&mut s, json!({ "ids": [w], "kind": "linear", "dx": 100, "dy": 0, "count": 201 })).contains("200"));
        assert!(err(&mut s, json!({ "ids": [w], "kind": "linear", "dx": 0, "dy": 0, "count": 3 })).contains("two different points"));
        assert!(err(&mut s, json!({ "ids": [w], "kind": "radial", "cx": 0, "cy": 0, "angle_deg": 0, "count": 3 })).contains("zero"));
        assert_eq!(starts(&mut s).len(), 1);
        call(&mut s, "pin", json!({ "ids": [w] }));
        assert!(err(&mut s, json!({ "ids": [w], "kind": "linear", "dx": 100, "dy": 0, "count": 3 })).contains("pinned"));
        call(&mut s, "pin", json!({ "ids": [w], "pinned": false }));
        // a window arrayed past the end of its wall gives the hosting error, and nothing is made
        let long = call(&mut s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": [0, 5000], "end": [4000, 5000], "height_mm": 2700 }))["id"].as_u64().unwrap();
        let win = info["family_types"].as_array().unwrap().iter().find(|t| t["label"] == "Fixed Window: 1210 x 1200").unwrap()["id"].as_u64().unwrap();
        let i = call(&mut s, "place_instance", json!({ "type_id": win, "host_id": long, "point": [1000, 5000] }))["id"].as_u64().unwrap();
        let n = |s: &mut Session| call(s, "plan", json!({ "view_id": fp }))["inserts"].as_array().unwrap().len();
        // each insert names its family and type and the frame it is drawn in, for CAD blocks
        let ins = call(&mut s, "plan", json!({ "view_id": fp }))["inserts"].as_array().unwrap().iter().find(|x| x["id"] == i).unwrap().clone();
        assert_eq!(ins["name"], "Fixed Window - 1210 x 1200");
        assert_eq!((ins["at"][0].as_f64().unwrap(), ins["at"][1].as_f64().unwrap(), ins["dir"][0].as_f64().unwrap()), (1000.0, 5000.0, 1.0));
        let before = n(&mut s);
        assert!(s.handle("array", &json!({ "ids": [i], "kind": "linear", "dx": 1500, "dy": 0, "count": 4 })).is_err());
        assert_eq!(n(&mut s), before);
        call(&mut s, "array", json!({ "ids": [i], "kind": "linear", "dx": 1400, "dy": 0, "count": 2 }));
        assert_eq!(n(&mut s), before + 1);
        // levels array up in an elevation, and refuse a sideways array
        let lv = |s: &mut Session| call(s, "doc_info", json!({}))["levels"].as_array().unwrap().len();
        let l0 = lv(&mut s);
        call(&mut s, "array", json!({ "ids": [lvl], "kind": "linear", "dx": 0, "dy": 0, "dz": 6000, "count": 3, "move_to": "last" }));
        assert_eq!(lv(&mut s), l0 + 2);
        assert!(s.handle("array", &json!({ "ids": [lvl], "kind": "linear", "dx": 500, "dy": 0, "count": 3 })).unwrap_err().contains("up or down"));
    }

    #[test]
    fn model_groups_place_edit_exclude_and_ungroup() {
        let (mut s, lvl, wt, _view) = setup();
        let info = call(&mut s, "doc_info", json!({}));
        let fp = info["views"].as_array().unwrap().iter().find(|v| v["view_kind"] == "floor_plan" && v["level_id"] == lvl).unwrap()["id"].clone();
        let win = info["family_types"].as_array().unwrap().iter().find(|t| t["label"] == "Fixed Window: 1210 x 1200").unwrap()["id"].as_u64().unwrap();
        let wall = |s: &mut Session, a: [i64; 2], b: [i64; 2]| call(s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": a, "end": b, "height_mm": 2700 }))["id"].as_u64().unwrap();
        let a = wall(&mut s, [0, 0], [4000, 0]);
        let b = wall(&mut s, [4000, 0], [4000, 3000]);
        let w = call(&mut s, "place_instance", json!({ "type_id": win, "host_id": a, "point": [2000, 0] }))["id"].as_u64().unwrap();
        let groups = |s: &mut Session| call(s, "doc_info", json!({}))["groups"].as_array().unwrap().clone();
        let walls = |s: &mut Session| {
            let mut v: Vec<(i64, i64, i64, i64)> = call(s, "plan", json!({ "view_id": fp }))["walls"].as_array().unwrap().iter().map(|w| {
                let r = |v: &Value| v.as_f64().unwrap().round() as i64;
                (r(&w["start"][0]), r(&w["start"][1]), r(&w["end"][0]), r(&w["end"][1]))
            }).collect();
            v.sort();
            v
        };
        let inserts = |s: &mut Session| call(s, "plan", json!({ "view_id": fp }))["inserts"].as_array().unwrap().len();

        // levels are left out with a note; the origin is the middle of the members
        let out = call(&mut s, "create_group", json!({ "ids": [a, b, w, lvl] }));
        let g = out["id"].as_u64().unwrap();
        assert!(out["notes"][0].as_str().unwrap().contains("never grouped"));
        let gs = groups(&mut s);
        assert_eq!(gs[0]["name"], "Model Group 1");
        assert_eq!(gs[0]["members"].as_array().unwrap().len(), 3);
        assert_eq!((gs[0]["origin"]["x"].as_f64().unwrap(), gs[0]["origin"]["y"].as_f64().unwrap()), (2000.0, 1500.0));
        // a member cannot go in a second group, and a door needs its wall
        assert!(s.handle("create_group", &json!({ "ids": [a] })).unwrap_err().contains("already in a group"));

        // copying the group makes a second instance of the same type
        let g2 = call(&mut s, "transform", json!({ "ids": [g], "kind": "move", "dx": 10000, "dy": 0, "copy": true }))["ids"][0].as_u64().unwrap();
        assert_eq!(groups(&mut s).len(), 2);
        assert!(walls(&mut s).contains(&(10000, 0, 14000, 0)));
        assert_eq!(inserts(&mut s), 2);
        // turning it carries the members round its origin (12000, 1500)
        call(&mut s, "transform", json!({ "ids": [g2], "kind": "rotate", "cx": 12000, "cy": 1500, "angle_deg": 90 }));
        assert!(walls(&mut s).contains(&(13500, -500, 13500, 3500)));
        let g2_before: Vec<Value> = groups(&mut s)[1]["members"].as_array().unwrap().clone();

        // Edit Group: add a wall to the first instance; Finish adds it to the second, turned with it
        let mark = call(&mut s, "edit_begin", json!({}))["mark"].clone();
        let c = wall(&mut s, [0, 0], [0, 3000]);
        call(&mut s, "add_to_group", json!({ "id": g, "ids": [c] }));
        call(&mut s, "finish_group", json!({ "id": g }));
        call(&mut s, "edit_commit", json!({ "mark": mark, "name": "Edit group" }));
        let gs = groups(&mut s);
        assert_eq!(gs[1]["members"].as_array().unwrap().len(), 4);
        assert!(walls(&mut s).contains(&(13500, -500, 10500, -500)));
        // the second instance's existing members kept their ids
        for m in &g2_before {
            assert!(gs[1]["members"].as_array().unwrap().contains(m));
        }
        // one undo takes the whole edit back
        call(&mut s, "undo", json!({}));
        assert_eq!(groups(&mut s)[1]["members"].as_array().unwrap().len(), 3);
        call(&mut s, "redo", json!({}));
        // Cancel drops everything since the edit began
        let mark = call(&mut s, "edit_begin", json!({}))["mark"].clone();
        call(&mut s, "remove_from_group", json!({ "id": g, "ids": [c] }));
        call(&mut s, "edit_cancel", json!({ "mark": mark }));
        assert_eq!(groups(&mut s)[0]["members"].as_array().unwrap().len(), 4);

        // Exclude the wall with the window in the second instance: the window goes too; Restore brings both back
        let n_ins = inserts(&mut s);
        let a2 = call(&mut s, "plan", json!({ "view_id": fp }))["walls"].as_array().unwrap().iter().find(|x| x["start"][0].as_f64().unwrap().round() == 13500.0 && x["start"][1].as_f64().unwrap().round() == -500.0 && x["end"][1].as_f64().unwrap().round() == 3500.0).unwrap()["id"].as_u64().unwrap();
        call(&mut s, "exclude_members", json!({ "ids": [a2] }));
        assert_eq!(groups(&mut s)[1]["members"].as_array().unwrap().len(), 2);
        assert_eq!(groups(&mut s)[1]["excluded"], 2);
        assert_eq!(inserts(&mut s), n_ins - 1);
        call(&mut s, "restore_excluded", json!({ "ids": [g2] }));
        assert_eq!(groups(&mut s)[1]["members"].as_array().unwrap().len(), 4);
        assert_eq!(inserts(&mut s), n_ins);

        // a pinned group refuses to move
        call(&mut s, "patch_group", json!({ "id": g2, "patch": { "pinned": true } }));
        assert!(s.handle("transform", &json!({ "ids": [g2], "kind": "move", "dx": 100, "dy": 0 })).unwrap_err().contains("pinned"));
        call(&mut s, "patch_group", json!({ "id": g2, "patch": { "pinned": false } }));

        // Ungroup leaves the walls; deleting a group deletes its members
        let n = walls(&mut s).len();
        call(&mut s, "ungroup", json!({ "ids": [g2] }));
        assert_eq!(groups(&mut s).len(), 1);
        assert_eq!(walls(&mut s).len(), n);
        call(&mut s, "delete", json!({ "ids": [g] }));
        assert!(groups(&mut s).is_empty());
        assert_eq!(walls(&mut s).len(), n - 3);
        // the type stays and can be placed again, on another level, with tops moved up a level
        let info = call(&mut s, "doc_info", json!({}));
        let t = info["group_types"][0]["id"].as_u64().unwrap();
        let l2 = info["levels"][1]["id"].as_u64().unwrap();
        let out = call(&mut s, "place_group", json!({ "type_id": t, "at": [0, 20000], "level_id": l2 }));
        let gi = out["id"].as_u64().unwrap();
        let fp2 = info["views"].as_array().unwrap().iter().find(|v| v["view_kind"] == "floor_plan" && v["level_id"] == l2).unwrap()["id"].clone();
        assert_eq!(call(&mut s, "plan", json!({ "view_id": fp2 }))["walls"].as_array().unwrap().len(), 3);
        assert_eq!(call(&mut s, "describe", json!({ "id": gi }))["kind"], "GroupInstance");
        call(&mut s, "rename_group_type", json!({ "id": t, "name": "Bathroom" }));
        assert_eq!(groups(&mut s)[0]["name"], "Bathroom");
    }

    #[test]
    fn detail_groups_live_in_a_view_and_place_in_others() {
        let (mut s, lvl, wt, view) = setup();
        let info = call(&mut s, "doc_info", json!({}));
        let ev = info["views"].as_array().unwrap().iter().find(|v| v["view_kind"] == "elevation").unwrap()["id"].as_u64().unwrap();
        let v3 = info["views"].as_array().unwrap().iter().find(|v| v["view_kind"] == "three_d").unwrap()["id"].as_u64().unwrap();
        let tt = info["text_note_types"][0]["id"].as_u64().unwrap();
        let line = |a: [f64; 2], b: [f64; 2]| json!({ "type": "line", "a": { "x": a[0], "y": a[1] }, "b": { "x": b[0], "y": b[1] } });
        let lines = call(&mut s, "set_detail_lines", json!({ "view_id": view, "lines": [{ "curve": line([0.0, 0.0], [2000.0, 0.0]) }, { "curve": line([0.0, 0.0], [0.0, 1000.0]) }] }))["ids"].clone();
        let note = call(&mut s, "add_text_note", json!({ "note": { "view": view, "at": { "x": 500.0, "y": 500.0 }, "text": "FLASHING", "text_type": tt } }))["id"].as_u64().unwrap();
        let w = call(&mut s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": [0, 5000], "end": [3000, 5000], "height_mm": 2700 }))["id"].as_u64().unwrap();
        let groups = |s: &mut Session| call(s, "doc_info", json!({}))["groups"].as_array().unwrap().clone();
        let n_lines = |s: &mut Session, v: u64| {
            let kind = if v == ev { "elevation" } else { "plan" };
            call(s, kind, json!({ "view_id": v }))["detail_lines"].as_array().unwrap().len()
        };

        // a selection of detail items only makes a detail group in their view
        let out = call(&mut s, "create_group", json!({ "ids": [lines[0], lines[1], note] }));
        let g = out["id"].as_u64().unwrap();
        let gs = groups(&mut s);
        assert_eq!((gs[0]["kind"].as_str().unwrap(), gs[0]["name"].as_str().unwrap()), ("detail", "Detail Group 1"));
        assert_eq!(gs[0]["view_id"], view);
        assert_eq!(call(&mut s, "describe", json!({ "id": g }))["title"], "Detail Groups: Detail Group 1");
        // with model elements in the selection the detail items stay out (attached detail groups come next)
        let mixed = call(&mut s, "create_group", json!({ "ids": [w] }));
        assert_eq!(groups(&mut s).iter().find(|x| x["id"] == mixed["id"]).unwrap()["kind"], "model");
        call(&mut s, "undo", json!({}));
        // a detail item from another view cannot join it
        let other = call(&mut s, "set_detail_lines", json!({ "view_id": ev, "lines": [{ "curve": line([0.0, 0.0], [500.0, 500.0]) }] }))["ids"][0].clone();
        assert!(s.handle("add_to_group", &json!({ "id": g, "ids": [other] })).unwrap_err().contains("own view"));
        assert!(s.handle("add_to_group", &json!({ "id": g, "ids": [w] })).unwrap_err().contains("detail group"));
        assert!(s.handle("create_group", &json!({ "ids": [lines[0], other] })).unwrap_err().contains("in a group"));

        // placed in an elevation, in the plan again, never in 3D
        let t = groups(&mut s)[0]["type_id"].as_u64().unwrap();
        let ge = call(&mut s, "place_group", json!({ "type_id": t, "at": [1000, 3000], "view_id": ev }))["id"].as_u64().unwrap();
        assert_eq!(n_lines(&mut s, ev), 3);
        assert!(s.handle("place_group", &json!({ "type_id": t, "at": [0, 0], "view_id": v3 })).unwrap_err().contains("3D"));
        let g2 = call(&mut s, "transform", json!({ "ids": [g], "kind": "move", "dx": 5000, "dy": 0, "copy": true }))["ids"][0].as_u64().unwrap();
        assert_eq!(n_lines(&mut s, view), 4);
        // Edit Group: a line added to the first instance reaches the elevation and the copy
        let mark = call(&mut s, "edit_begin", json!({}))["mark"].clone();
        let extra = call(&mut s, "set_detail_lines", json!({ "view_id": view, "lines": [{ "curve": line([2000.0, 0.0], [2000.0, 1000.0]) }] }))["ids"][0].clone();
        call(&mut s, "add_to_group", json!({ "id": g, "ids": [extra] }));
        call(&mut s, "finish_group", json!({ "id": g }));
        call(&mut s, "edit_commit", json!({ "mark": mark, "name": "Edit group" }));
        assert_eq!(n_lines(&mut s, view), 6);
        assert_eq!(n_lines(&mut s, ev), 4);
        assert_eq!(groups(&mut s).iter().find(|x| x["id"] == g2).unwrap()["members"].as_array().unwrap().len(), 4);
        // deleting the elevation takes its instance with it
        call(&mut s, "delete", json!({ "ids": [ev] }));
        assert!(groups(&mut s).iter().all(|x| x["id"] != ge));
        assert_eq!(groups(&mut s).len(), 2);
    }

    #[test]
    fn attached_detail_groups_follow_their_model_group() {
        let (mut s, lvl, wt, _view) = setup();
        let info = call(&mut s, "doc_info", json!({}));
        let plan_of = |l: u64| info["views"].as_array().unwrap().iter().find(|v| v["view_kind"] == "floor_plan" && v["level_id"] == l).unwrap()["id"].as_u64().unwrap();
        let (l2, fp) = (info["levels"][1]["id"].as_u64().unwrap(), plan_of(lvl));
        let fp2 = plan_of(info["levels"][1]["id"].as_u64().unwrap());
        let tt = info["text_note_types"][0]["id"].as_u64().unwrap();
        let wall = |s: &mut Session, a: [i64; 2], b: [i64; 2]| call(s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": a, "end": b, "height_mm": 2700 }))["id"].as_u64().unwrap();
        let a = wall(&mut s, [0, 0], [0, 3000]);
        let b = wall(&mut s, [4000, 0], [4000, 3000]);
        let out_w = wall(&mut s, [8000, 0], [8000, 3000]);
        let r = |w: u64, off: f64| json!({"spec": {"kind": "wall", "id": w, "offset": off}, "pick": [0, 1500]});
        let dim = call(&mut s, "add_dimension", json!({"view_id": fp, "kind": "aligned", "refs": [r(a, 100.0), r(b, 0.0)], "line_point": [2000, 3500]}))["id"].as_u64().unwrap();
        let note = call(&mut s, "add_text_note", json!({ "note": { "view": fp, "at": { "x": 1000.0, "y": 1500.0 }, "text": "BED 1", "text_type": tt } }))["id"].as_u64().unwrap();
        let groups = |s: &mut Session| call(s, "doc_info", json!({}))["groups"].as_array().unwrap().clone();
        let dims = |s: &mut Session, v: u64| call(s, "plan", json!({ "view_id": v }))["dimensions"].as_array().unwrap().iter().map(|d| (d["segments"][0]["value_mm"].as_f64().unwrap().round() as i64)).collect::<Vec<_>>();
        let before = dims(&mut s, fp)[0];

        // a dimension measuring a wall outside the selection is refused
        let bad = call(&mut s, "add_dimension", json!({"view_id": fp, "kind": "aligned", "refs": [r(b, 0.0), r(out_w, 0.0)], "line_point": [6000, 3500]}))["id"].as_u64().unwrap();
        assert!(s.handle("create_group", &json!({ "ids": [a, b, dim, bad] })).unwrap_err().contains("outside the group"));
        call(&mut s, "delete", json!({ "ids": [bad] }));

        // walls with the dimension and a note: a model group and its attached detail group
        let g = call(&mut s, "create_group", json!({ "ids": [a, b, dim, note], "name": "Unit A" }))["id"].as_u64().unwrap();
        let gs = groups(&mut s);
        assert_eq!(gs.len(), 2);
        let att = gs.iter().find(|x| x["parent"] == g).unwrap().clone();
        assert_eq!(att["name"], "Unit A - Floor Plan");
        assert_eq!(att["members"].as_array().unwrap().len(), 2);
        let types = call(&mut s, "doc_info", json!({}))["group_types"].clone();
        let at = types.as_array().unwrap().iter().find(|t| t["name"] == "Unit A - Floor Plan").unwrap().clone();
        assert_eq!(at["view_kind"], "floor_plan");
        // it moves only with its model group
        assert!(s.handle("transform", &json!({ "ids": [att["id"]], "kind": "move", "dx": 100, "dy": 0 })).unwrap_err().contains("model group"));
        call(&mut s, "transform", json!({ "ids": [g], "kind": "rotate", "cx": 0, "cy": 0, "angle_deg": 90 }));
        assert_eq!(dims(&mut s, fp), vec![before]);
        call(&mut s, "undo", json!({}));

        // a mirrored copy carries the attached group, measuring the copy's walls the same
        let g2 = call(&mut s, "transform", json!({ "ids": [g], "kind": "mirror", "a": [0, -1000], "b": [1000, -1000], "copy": true }))["ids"][0].as_u64().unwrap();
        assert_eq!(dims(&mut s, fp), vec![before, before]);
        assert_eq!(groups(&mut s).iter().filter(|x| x["parent"] == g2).count(), 1);

        // placed on Level 2 it shows nothing until asked; then the dimension appears there
        let t = gs.iter().find(|x| x["id"] == g).unwrap()["type_id"].as_u64().unwrap();
        let g3 = call(&mut s, "place_group", json!({ "type_id": t, "at": [12000, 1500], "level_id": l2 }))["id"].as_u64().unwrap();
        assert!(dims(&mut s, fp2).is_empty());
        let ch = call(&mut s, "attached_choices", json!({ "id": g3, "view_id": fp2 }));
        assert_eq!((ch[0]["name"].as_str().unwrap(), ch[0]["shown"].as_bool().unwrap()), ("Unit A - Floor Plan", false));
        call(&mut s, "show_attached", json!({ "id": g3, "view_id": fp2, "type_id": at["id"], "show": true }));
        assert_eq!(dims(&mut s, fp2), vec![before]);
        assert!(call(&mut s, "attached_choices", json!({ "id": g3, "view_id": fp2 }))[0]["shown"].as_bool().unwrap());
        assert!(s.handle("place_group", &json!({ "type_id": at["id"], "at": [0, 0], "view_id": fp })).is_err());
        // hidden again, then deleting the model group takes its attached group with it
        call(&mut s, "show_attached", json!({ "id": g3, "view_id": fp2, "type_id": at["id"], "show": false }));
        assert!(dims(&mut s, fp2).is_empty());
        call(&mut s, "delete", json!({ "ids": [g2] }));
        assert_eq!(dims(&mut s, fp), vec![before]);
        assert!(groups(&mut s).iter().all(|x| x["parent"] != g2));
        // ungrouping the model group frees the attached items too
        call(&mut s, "ungroup", json!({ "ids": [g] }));
        assert!(groups(&mut s).iter().all(|x| x["parent"] != g));
        assert_eq!(dims(&mut s, fp), vec![before]);
    }

    #[test]
    fn fix_groups_vary_by_instance_and_nesting() {
        let (mut s, lvl, wt, _view) = setup();
        let info = call(&mut s, "doc_info", json!({}));
        let l2 = info["levels"][1]["id"].as_u64().unwrap();
        let fp = info["views"].as_array().unwrap().iter().find(|v| v["view_kind"] == "floor_plan" && v["level_id"] == lvl).unwrap()["id"].clone();
        let win = info["family_types"].as_array().unwrap().iter().find(|t| t["label"] == "Fixed Window: 1210 x 1200").unwrap()["id"].as_u64().unwrap();
        let wall = |s: &mut Session, l: u64, a: [i64; 2], b: [i64; 2]| call(s, "add_wall", json!({ "type_id": wt, "level_id": l, "start": a, "end": b, "height_mm": 2700 }))["id"].as_u64().unwrap();
        let groups = |s: &mut Session| call(s, "doc_info", json!({}))["groups"].as_array().unwrap().clone();
        let inst = |s: &mut Session, id: u64| groups(s).into_iter().find(|g| g["id"] == id).unwrap();
        let members = |s: &mut Session, id: u64| inst(s, id)["members"].as_array().unwrap().iter().map(|m| m.as_u64().unwrap()).collect::<Vec<_>>();
        let a = wall(&mut s, lvl, [0, 0], [4000, 0]);
        let g = call(&mut s, "create_group", json!({ "ids": [a], "name": "Bay" }))["id"].as_u64().unwrap();
        let t = inst(&mut s, g)["type_id"].as_u64().unwrap();
        let g2 = call(&mut s, "place_group", json!({ "type_id": t, "at": [2000, 10000], "level_id": l2 }))["id"].as_u64().unwrap();

        // Finish with a wall one level up: the copy on the top level has no level for it
        let mark = call(&mut s, "edit_begin", json!({}))["mark"].clone();
        let up = wall(&mut s, l2, [0, 2000], [4000, 2000]);
        call(&mut s, "add_to_group", json!({ "id": g, "ids": [up] }));
        let f = call(&mut s, "finish_group", json!({ "id": g }));
        assert_eq!(f["applied"], false);
        assert_eq!(f["conflicts"][0]["id"], g2);
        assert_eq!(members(&mut s, g2).len(), 1, "nothing changed");
        // Fix Groups excludes the wall from that instance only
        let f = call(&mut s, "finish_group", json!({ "id": g, "resolve": "fix" }));
        assert_eq!(f["applied"], true, "{f}");
        call(&mut s, "edit_commit", json!({ "mark": mark, "name": "Edit group" }));
        assert_eq!((members(&mut s, g).len(), members(&mut s, g2).len()), (2, 1));
        assert_eq!(inst(&mut s, g2)["excluded"], 1);
        // placing on the top level excludes what cannot be built there, and says so
        let out = call(&mut s, "place_group", json!({ "type_id": t, "at": [2000, 20000], "level_id": l2 }));
        assert!(out["notes"][0].as_str().unwrap().contains("excluded"), "{out}");

        // a window in a wall the copy excludes: Ungroup frees that copy instead
        let g3 = call(&mut s, "transform", json!({ "ids": [g], "kind": "move", "dx": 0, "dy": -10000, "copy": true }))["ids"][0].as_u64().unwrap();
        let ground_walls: Vec<Value> = call(&mut s, "plan", json!({ "view_id": fp }))["walls"].as_array().unwrap().iter().map(|w| w["id"].clone()).collect();
        let a3 = members(&mut s, g3).into_iter().find(|m| ground_walls.contains(&json!(m))).unwrap();
        call(&mut s, "exclude_members", json!({ "ids": [a3] }));
        let mark = call(&mut s, "edit_begin", json!({}))["mark"].clone();
        let w = call(&mut s, "place_instance", json!({ "type_id": win, "host_id": a, "point": [2000, 0] }))["id"].as_u64().unwrap();
        call(&mut s, "add_to_group", json!({ "id": g, "ids": [w] }));
        let f = call(&mut s, "finish_group", json!({ "id": g }));
        assert!(f["conflicts"].as_array().unwrap().iter().any(|c| c["id"] == g3 && c["reason"].as_str().unwrap().contains("no wall")), "{f}");
        let f = call(&mut s, "finish_group", json!({ "id": g, "resolve": "ungroup" }));
        call(&mut s, "edit_commit", json!({ "mark": mark, "name": "Edit group" }));
        assert!(f["applied"].as_bool().unwrap());
        assert!(groups(&mut s).iter().all(|x| x["id"] != g3));

        // Comments vary by group instance; outside Edit Group the rest of a member's properties are locked
        let a2 = members(&mut s, g2)[0];
        call(&mut s, "patch_wall", json!({ "id": a2, "patch": { "comments": "Unit 102" } }));
        let d = call(&mut s, "describe", json!({ "id": a2 }));
        assert_eq!(d["group_locked"], true);
        let rows: Vec<Value> = d["groups"].as_array().unwrap().iter().flat_map(|g| g["rows"].as_array().unwrap().clone()).collect();
        assert!(rows.iter().any(|r| r["path"] == "comments" && r["locked"].is_null()));
        assert!(rows.iter().any(|r| r["locked"] == true));
        call(&mut s, "group_edit_state", json!({ "id": g2 }));
        assert!(call(&mut s, "describe", json!({ "id": a2 }))["group_locked"].is_null());
        call(&mut s, "group_edit_state", json!({ "id": null }));
        let mark = call(&mut s, "edit_begin", json!({}))["mark"].clone();
        call(&mut s, "patch_wall", json!({ "id": a, "patch": { "comments": "Unit 101" } }));
        call(&mut s, "finish_group", json!({ "id": g, "resolve": "fix" }));
        call(&mut s, "edit_commit", json!({ "mark": mark }));
        let d2 = call(&mut s, "describe", json!({ "id": a2 })).to_string();
        assert!(d2.contains("Unit 102") && !d2.contains("Unit 101"), "comments stay per instance");

        // nesting: a group of a group and a wall; copies carry the nested group, edits to it reach every copy
        let w1 = wall(&mut s, lvl, [0, 30000], [2000, 30000]);
        let n = call(&mut s, "create_group", json!({ "ids": [w1], "name": "Nested" }))["id"].as_u64().unwrap();
        let w2 = wall(&mut s, lvl, [0, 31000], [2000, 31000]);
        let o = call(&mut s, "create_group", json!({ "ids": [n, w2], "name": "Outer" }))["id"].as_u64().unwrap();
        assert!(members(&mut s, o).contains(&n));
        assert!(s.handle("add_to_group", &json!({ "id": n, "ids": [o] })).is_err(), "a group cannot hold a group that holds it");
        let o2 = call(&mut s, "transform", json!({ "ids": [o], "kind": "move", "dx": 5000, "dy": 0, "copy": true }))["ids"][0].as_u64().unwrap();
        let all: Vec<Value> = groups(&mut s).iter().map(|x| x["id"].clone()).collect();
        let n2 = members(&mut s, o2).into_iter().find(|m| all.contains(&json!(m))).unwrap();
        assert_eq!(members(&mut s, n2).len(), 1);
        // moving the outer group carries the nested one
        let y0 = inst(&mut s, n2)["origin"]["y"].as_f64().unwrap();
        call(&mut s, "transform", json!({ "ids": [o2], "kind": "move", "dx": 0, "dy": 1000 }));
        assert_eq!(inst(&mut s, n2)["origin"]["y"].as_f64().unwrap(), y0 + 1000.0);
        // edit the nested group: the nested group inside the copy follows
        let mark = call(&mut s, "edit_begin", json!({}))["mark"].clone();
        let extra = wall(&mut s, lvl, [0, 30000], [0, 29000]);
        call(&mut s, "add_to_group", json!({ "id": n, "ids": [extra] }));
        call(&mut s, "finish_group", json!({ "id": n }));
        call(&mut s, "edit_commit", json!({ "mark": mark }));
        assert_eq!(members(&mut s, n2).len(), 2);
        // deleting the outer copy deletes the nested group and its walls
        let count = groups(&mut s).len();
        call(&mut s, "delete", json!({ "ids": [o2] }));
        assert_eq!(groups(&mut s).len(), count - 2);
        assert!(groups(&mut s).iter().all(|x| x["id"] != n2));
    }

    #[test]
    fn associated_arrays_keep_number_and_spacing() {
        let (mut s, lvl, wt, _view) = setup();
        let info = call(&mut s, "doc_info", json!({}));
        let fp = info["views"].as_array().unwrap().iter().find(|v| v["view_kind"] == "floor_plan" && v["level_id"] == lvl).unwrap()["id"].clone();
        let starts = |s: &mut Session| {
            let mut v: Vec<(i64, i64)> = call(s, "plan", json!({ "view_id": fp }))["walls"].as_array().unwrap().iter().map(|w| (w["start"][0].as_f64().unwrap().round() as i64, w["start"][1].as_f64().unwrap().round() as i64)).collect();
            v.sort();
            v
        };
        let arrays = |s: &mut Session| call(s, "doc_info", json!({}))["arrays"].as_array().unwrap().clone();
        let w = call(&mut s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": [0, 0], "end": [0, 1000], "height_mm": 2700 }))["id"].as_u64().unwrap();

        // Group and Associate, Move To 2nd: four instances of one group, held as an array
        let out = call(&mut s, "array", json!({ "ids": [w], "kind": "linear", "dx": 1000, "dy": 0, "count": 4, "move_to": "second", "associate": true }));
        let arr = out["array"].as_u64().unwrap();
        assert_eq!(starts(&mut s), vec![(0, 0), (1000, 0), (2000, 0), (3000, 0)]);
        let gs = call(&mut s, "doc_info", json!({}))["groups"].as_array().unwrap().clone();
        assert_eq!(gs.len(), 4);
        assert!(gs.iter().all(|g| g["type_id"] == gs[0]["type_id"]));
        // the number adds and removes members at the end
        call(&mut s, "set_array_count", json!({ "id": arr, "count": 6 }));
        assert_eq!(starts(&mut s).last().unwrap(), &(5000, 0));
        call(&mut s, "set_array_count", json!({ "id": arr, "count": 3 }));
        assert_eq!(starts(&mut s), vec![(0, 0), (1000, 0), (2000, 0)]);
        assert_eq!(arrays(&mut s)[0]["count"], 3);
        // moving the third member respaces the array: the first stays, the third lands where it was put
        let m: Vec<u64> = arrays(&mut s)[0]["members"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap()).collect();
        call(&mut s, "transform", json!({ "ids": [m[2]], "kind": "move", "dx": 1000, "dy": 0 }));
        assert_eq!(starts(&mut s), vec![(0, 0), (1500, 0), (3000, 0)]);
        // the first member carries the whole array; two members but not all are refused
        call(&mut s, "transform", json!({ "ids": [m[0]], "kind": "move", "dx": 0, "dy": 500 }));
        assert_eq!(starts(&mut s), vec![(0, 500), (1500, 500), (3000, 500)]);
        assert!(s.handle("transform", &json!({ "ids": [m[1], m[2]], "kind": "move", "dx": 100, "dy": 0 })).unwrap_err().contains("one member"));
        assert!(s.handle("transform", &json!({ "ids": [m[1]], "kind": "rotate", "cx": 0, "cy": 0, "angle_deg": 90 })).unwrap_err().contains("whole array"));
        // the whole array turns, and keeps spacing along its new direction
        call(&mut s, "transform", json!({ "ids": m, "kind": "rotate", "cx": 0, "cy": 500, "angle_deg": 90 }));
        assert_eq!(starts(&mut s), vec![(0, 500), (0, 2000), (0, 3500)]);
        call(&mut s, "set_array_count", json!({ "id": arr, "count": 4 }));
        assert_eq!(starts(&mut s).last().unwrap(), &(0, 5000));
        // one undo takes the number back
        call(&mut s, "undo", json!({}));
        assert_eq!(starts(&mut s).len(), 3);
        // deleting a member ends the array; the other groups stay
        call(&mut s, "delete", json!({ "ids": [m[1]] }));
        assert!(arrays(&mut s).is_empty());
        assert_eq!(call(&mut s, "doc_info", json!({}))["groups"].as_array().unwrap().len(), 2);

        // Move To Last: a new number shares the same span out again
        let w2 = call(&mut s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": [0, -5000], "end": [0, -4000], "height_mm": 2700 }))["id"].as_u64().unwrap();
        let a2 = call(&mut s, "array", json!({ "ids": [w2], "kind": "linear", "dx": 3000, "dy": 0, "count": 4, "move_to": "last", "associate": true }))["array"].as_u64().unwrap();
        call(&mut s, "set_array_count", json!({ "id": a2, "count": 7 }));
        let row: Vec<i64> = starts(&mut s).into_iter().filter(|p| p.1 == -5000).map(|p| p.0).collect();
        assert_eq!(row, vec![0, 500, 1000, 1500, 2000, 2500, 3000]);
        // Remove Array leaves the groups
        call(&mut s, "remove_array", json!({ "id": a2 }));
        assert!(arrays(&mut s).is_empty());
        assert_eq!(starts(&mut s).iter().filter(|p| p.1 == -5000).count(), 7);

        // radial, a full turn to Last: a new number shares the turn
        let w3 = call(&mut s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": [0, -10000], "end": [0, -9000], "height_mm": 2700 }))["id"].as_u64().unwrap();
        let a3 = call(&mut s, "array", json!({ "ids": [w3], "kind": "radial", "cx": 0, "cy": -12000, "angle_deg": 360, "count": 4, "move_to": "last", "associate": true }))["array"].as_u64().unwrap();
        call(&mut s, "set_array_count", json!({ "id": a3, "count": 3 }));
        let ring: Vec<(i64, i64)> = starts(&mut s).into_iter().filter(|p| p.1 < -8000 && p.1 > -16000).collect();
        assert_eq!(ring.len(), 3);
        assert!(ring.contains(&(-1732, -13000)) && ring.contains(&(1732, -13000)), "{ring:?}");
        // a level cannot be in an associated array
        assert!(s.handle("array", &json!({ "ids": [lvl], "kind": "linear", "dx": 0, "dy": 0, "dz": 3000, "count": 2, "associate": true })).unwrap_err().contains("never grouped"));
    }

    #[test]
    fn a_curtain_panel_becomes_a_door_and_mullions_join_over_the_api() {
        use openarch_model::curtain::{part_id, CurtainRef};
        let (mut s, lvl, _wt, view) = setup();
        let info = call(&mut s, "doc_info", json!({}));
        let sf = info["wall_types"].as_array().unwrap().iter().find(|t| t["name"] == "Storefront").unwrap()["id"].as_u64().unwrap();
        let w = call(&mut s, "add_wall", json!({ "type_id": sf, "level_id": lvl, "start": [0, 0], "end": [3600, 0], "height_mm": 3000 }))["id"].as_u64().unwrap();
        let door = info["family_types"].as_array().unwrap().iter().find(|t| t["label"] == "Single Flush Door - Metal Frame: 820 x 2040").unwrap()["id"].as_u64().unwrap();
        // the panel's types run from the system panels through the basic walls to the doors
        let p0 = part_id(w, CurtainRef::Panel { i: 1, j: 0 });
        let d = call(&mut s, "describe", json!({ "id": p0 }));
        let types: Vec<&str> = d["types"].as_array().unwrap().iter().map(|t| t["category"].as_str().unwrap()).collect();
        assert!(types.starts_with(&["Curtain Panels"; 3]) && types.contains(&"Walls") && types.contains(&"Doors"), "{types:?}");
        call(&mut s, "pin", json!({ "ids": [p0], "pinned": false }));
        call(&mut s, "set_curtain_panel", json!({ "id": p0, "type_id": door }));
        // the door is an element of its own, in plan and in the elevation, and swaps back through its panel
        let fp = info["views"].as_array().unwrap().iter().find(|v| v["id"] == view).unwrap()["id"].clone();
        let inserts = call(&mut s, "plan", json!({ "view_id": fp }))["inserts"].as_array().unwrap().clone();
        assert_eq!(inserts.len(), 1);
        let did = inserts[0]["id"].as_u64().unwrap();
        let dd = call(&mut s, "describe", json!({ "id": did }));
        assert_eq!((dd["curtain_panel"].as_u64(), dd["type_id"].as_u64()), (Some(p0), Some(door)));
        let width = dd["groups"].as_array().unwrap().iter().flat_map(|g| g["rows"].as_array().unwrap().iter()).find(|r| r["label"] == "Width").unwrap()["raw"].as_f64().unwrap();
        assert!(width > 1100.0 && width < 1150.0, "the door inside its frame fills the 1150 wide panel: {width}");
        let e = s.handle("transform", &json!({ "kind": "move", "ids": [did], "dx": 500, "dy": 0 })).unwrap_err();
        assert!(e.contains("stays in its cell"), "{e}");
        let ev = info["views"].as_array().unwrap().iter().find(|v| v["name"] == "South").unwrap()["id"].clone();
        let e = call(&mut s, "elevation", json!({ "view_id": ev }));
        assert!(e["items"].as_array().unwrap().iter().any(|i| i["id"] == did));
        assert_eq!(call(&mut s, "describe", json!({ "id": p0 }))["type_id"], door);
        // a vertical mullion with its crossings: toggle one, then make it continuous again
        let face = &e["curtains"][0];
        let m = face["mullions"].as_array().unwrap().iter().find(|m| m["id"] == part_id(w, CurtainRef::Mullion { vertical: true, k: 2, s: 0 })).unwrap().clone();
        assert_eq!(m["joins"].as_array().unwrap().iter().map(|j| j["through"].as_bool().unwrap()).collect::<Vec<_>>(), vec![false, true, false]);
        assert_eq!(call(&mut s, "toggle_curtain_join", json!({ "wall": w, "k": 2, "j": 1 }))["vertical"], false);
        call(&mut s, "set_mullion_continuous", json!({ "id": m["id"], "continuous": true }));
        let e = call(&mut s, "elevation", json!({ "view_id": ev }));
        let m = e["curtains"][0]["mullions"].as_array().unwrap().iter().find(|x| x["id"] == m["id"]).unwrap().clone();
        assert_eq!((m["s1"].as_u64(), m["joins"][0]["through"].as_bool()), (Some(2), Some(true)));
        // the door goes back to glass, and undo brings it back
        call(&mut s, "set_curtain_panel", json!({ "id": p0, "type_id": 0 }));
        assert!(call(&mut s, "plan", json!({ "view_id": fp }))["inserts"].as_array().unwrap().is_empty());
        call(&mut s, "undo", json!({}));
        assert_eq!(call(&mut s, "plan", json!({ "view_id": fp }))["inserts"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn curtain_parts_are_picked_and_changed_by_their_part_ids() {
        let (mut s, lvl, _wt, _view) = setup();
        let info = call(&mut s, "doc_info", json!({}));
        let sf = info["wall_types"].as_array().unwrap().iter().find(|t| t["name"] == "Storefront").unwrap()["id"].as_u64().unwrap();
        let w = call(&mut s, "add_wall", json!({ "type_id": sf, "level_id": lvl, "start": [0, 0], "end": [3600, 0], "height_mm": 3000 }))["id"].as_u64().unwrap();
        let ev = info["views"].as_array().unwrap().iter().find(|v| v["name"] == "South").unwrap()["id"].clone();
        let elev = |s: &mut Session| call(s, "elevation", json!({ "view_id": ev }));
        // each panel and mullion drawn carries its part id; the wall's grid comes with it
        let e = elev(&mut s);
        let parts: Vec<u64> = e["items"].as_array().unwrap().iter().filter(|i| i["id"] == w).filter_map(|i| i["part"].as_u64()).collect();
        assert_eq!(parts.len(), 6 + 4 + 5, "six panels, four vertical mullions, five horizontal pieces");
        let face = &e["curtains"][0];
        assert_eq!(face["wall"], w);
        let interior: Vec<&Value> = face["lines"].as_array().unwrap().iter().filter(|l| l["edge"] == false).collect();
        assert_eq!(interior.len(), 3, "{face}");
        // Properties of a panel, a mullion and a grid line
        let kinds: Vec<String> = parts.iter().map(|p| call(&mut s, "describe", json!({ "id": p }))["kind"].as_str().unwrap().to_string()).collect();
        assert_eq!(kinds.iter().filter(|k| *k == "CurtainPanel").count(), 6);
        assert_eq!(kinds.iter().filter(|k| *k == "Mullion").count(), 9);
        let line = interior.iter().find(|l| l["vertical"] == true).unwrap()["id"].as_u64().unwrap();
        let d = call(&mut s, "describe", json!({ "id": line }));
        assert_eq!((d["kind"].as_str(), d["typed"].as_bool()), (Some("CurtainGrid"), Some(true)));
        // a line placed by hand, then the type's line at 1200 losing its lower segment
        call(&mut s, "add_curtain_line", json!({ "wall": w, "vertical": true, "at": 600 }));
        let on = call(&mut s, "toggle_curtain_segment", json!({ "id": openarch_model::curtain::part_id(w, openarch_model::curtain::CurtainRef::Line { vertical: true, k: 2 }), "s": 0 }));
        assert_eq!(on["on"], false);
        let e = elev(&mut s);
        let panels = |e: &Value| e["items"].as_array().unwrap().iter().filter_map(|i| i["part"].as_u64()).filter(|p| matches!(openarch_model::curtain::part_of(*p), Some((_, openarch_model::curtain::CurtainRef::Panel { .. })))).collect::<std::collections::BTreeSet<u64>>();
        assert_eq!(panels(&e).len(), 7);
        // the hand-placed line moves through Properties and goes with Delete; the type's line refuses both
        let hand = openarch_model::curtain::part_id(w, openarch_model::curtain::CurtainRef::Line { vertical: true, k: 1 });
        call(&mut s, "patch_curtain_part", json!({ "id": hand, "patch": { "at": 450 } }));
        assert_eq!(call(&mut s, "describe", json!({ "id": hand }))["groups"][0]["rows"][0]["raw"], 450.0);
        let typed = openarch_model::curtain::part_id(w, openarch_model::curtain::CurtainRef::Line { vertical: true, k: 2 });
        assert!(s.handle("delete", &json!({ "ids": [typed] })).is_err());
        assert!(s.handle("patch_curtain_part", &json!({ "id": typed, "patch": { "at": 1300 } })).is_err());
        call(&mut s, "delete", json!({ "ids": [hand] }));
        assert_eq!(panels(&elev(&mut s)).len(), 5);
        // a panel: pinned, it cannot change; unpinned, it swaps; a panel cannot be deleted
        let p0 = openarch_model::curtain::part_id(w, openarch_model::curtain::CurtainRef::Panel { i: 2, j: 1 });
        assert!(s.handle("set_curtain_panel", &json!({ "id": p0, "kind": 2 })).is_err());
        call(&mut s, "pin", json!({ "ids": [p0], "pinned": false }));
        call(&mut s, "set_curtain_panel", json!({ "id": p0, "kind": 2 }));
        assert_eq!(call(&mut s, "describe", json!({ "id": p0 }))["title"], "Empty System Panel: Empty");
        assert_eq!(panels(&elev(&mut s)).len(), 4, "an empty panel draws nothing");
        assert!(s.handle("delete", &json!({ "ids": [p0] })).is_err());
        // a mullion: unpinned through Properties, then deleted
        let m = openarch_model::curtain::part_id(w, openarch_model::curtain::CurtainRef::Mullion { vertical: true, k: 2, s: 1 });
        assert!(s.handle("delete", &json!({ "ids": [m] })).is_err());
        call(&mut s, "patch_curtain_part", json!({ "id": m, "patch": { "pinned": false } }));
        call(&mut s, "delete", json!({ "ids": [m] }));
        assert!(s.handle("describe", &json!({ "id": m })).is_err(), "gone");
        // all of it undoes step by step: eight changes
        for _ in 0..8 {
            call(&mut s, "undo", json!({}));
        }
        assert_eq!(panels(&elev(&mut s)).len(), 6);
    }

    #[test]
    fn curtain_walls_draw_their_panels_and_mullions() {
        let (mut s, lvl, _wt, _view) = setup();
        let info = call(&mut s, "doc_info", json!({}));
        let fp = info["views"].as_array().unwrap().iter().find(|v| v["view_kind"] == "floor_plan" && v["level_id"] == lvl).unwrap()["id"].clone();
        let sf = info["wall_types"].as_array().unwrap().iter().find(|t| t["name"] == "Storefront").unwrap()["id"].as_u64().unwrap();
        let w = call(&mut s, "add_wall", json!({ "type_id": sf, "level_id": lvl, "start": [0, 0], "end": [3600, 0], "height_mm": 3000 }))["id"].as_u64().unwrap();
        let plan = call(&mut s, "plan", json!({ "view_id": fp }));
        let c = &plan["curtains"][0];
        assert_eq!(c["id"], w);
        // cut at 1200: three panels in the bottom row, four vertical mullions
        assert_eq!((c["panels"].as_array().unwrap().len(), c["mullions"].as_array().unwrap().len()), (3, 4), "{c}");
        assert_eq!(plan["walls"].as_array().unwrap().iter().find(|x| x["id"] == w).unwrap()["curtain"], true);
        // the 3D view: six glass panels and the mullions
        let scene = call(&mut s, "scene", json!({}));
        let mine: Vec<&Value> = scene["meshes"].as_array().unwrap().iter().filter(|m| m["id"] == w).collect();
        assert_eq!(mine.iter().filter(|m| m["kind"] == "Glass").count(), 6);
        assert_eq!(mine.iter().filter(|m| m["kind"] == "Wall").count(), 4 + 5);
        // Type Properties: the grid groups; a spacing of 900 makes four bays
        let tp = call(&mut s, "describe_any_type", json!({ "id": sf }));
        let names: Vec<&str> = tp["groups"].as_array().unwrap().iter().map(|g| g["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"Vertical Grid") && names.contains(&"Vertical Mullions"), "{names:?}");
        call(&mut s, "patch_system_type", json!({ "id": sf, "patch": { "curtain": { "u": { "spacing_mm": 900 } } } }));
        let plan = call(&mut s, "plan", json!({ "view_id": fp }));
        assert_eq!(plan["curtains"][0]["panels"].as_array().unwrap().len(), 4);
        // mullions switched off: the type's glazing zone is just the glass
        call(&mut s, "patch_system_type", json!({ "id": sf, "patch": { "curtain": { "u_interior": null, "u_border1": null, "u_border2": null, "v_interior": null, "v_border1": null, "v_border2": null } } }));
        let t = call(&mut s, "doc_info", json!({}))["wall_types"].as_array().unwrap().iter().find(|t| t["id"] == sf).unwrap().clone();
        assert_eq!(t["thickness_mm"].as_f64().or(t["thickness"].as_f64()).unwrap_or(25.0), 25.0, "{t}");
        assert!(s.handle("patch_system_type", &json!({ "id": sf, "patch": { "curtain": { "v": { "spacing_mm": 0 } } } })).is_err());
        // an elevation shows the panels and mullions
        let ev = info["views"].as_array().unwrap().iter().find(|v| v["name"] == "South").unwrap()["id"].clone();
        let e = call(&mut s, "elevation", json!({ "view_id": ev }));
        assert!(e["items"].as_array().unwrap().iter().filter(|i| i["id"] == w).count() >= 4);
    }

    #[test]
    fn levels_are_copied_in_an_elevation() {
        let (mut s, lvl, _wt, _view) = setup();
        let levels = |s: &mut Session| call(s, "doc_info", json!({}))["levels"].as_array().unwrap().clone();
        let (n0, views0) = (levels(&mut s).len(), call(&mut s, "doc_info", json!({}))["views"].as_array().unwrap().len());
        // a copy goes up by dz only (levels do not move sideways), takes the next free name and makes no plan
        let out = call(&mut s, "move_vertical", json!({ "ids": [lvl], "dz": 3000, "dx": 500, "dy": 0, "copy": true }));
        let new = out["ids"][0].as_u64().unwrap();
        let ls = levels(&mut s);
        assert_eq!(ls.len(), n0 + 1);
        let l = ls.iter().find(|l| l["id"] == new).unwrap();
        let src = ls.iter().find(|l| l["id"] == lvl).unwrap();
        assert!((l["elevation_mm"].as_f64().unwrap() - src["elevation_mm"].as_f64().unwrap() - 3000.0).abs() < 1e-6, "{l}");
        assert_ne!(l["name"], src["name"]);
        assert_eq!(call(&mut s, "doc_info", json!({}))["views"].as_array().unwrap().len(), views0);
        // one undo removes it
        call(&mut s, "undo", json!({}));
        assert_eq!(levels(&mut s).len(), n0);
    }

    #[test]
    fn doors_and_windows_place_cut_and_edit_through_the_api() {
        let (mut s, lvl, wt, view) = setup();
        let w = call(&mut s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": [0, 0], "end": [6000, 0], "height_mm": 2700 }))["id"].as_u64().unwrap();
        let info = call(&mut s, "doc_info", json!({}));
        let find = |name: &str| info["family_types"].as_array().unwrap().iter().find(|t| t["label"] == name).unwrap()["id"].as_u64().unwrap();
        let (door, win) = (find("Single Flush Door - Metal Frame: 820 x 2040"), find("Fixed Window: 1210 x 1200"));
        let d1 = call(&mut s, "place_instance", json!({ "type_id": door, "host_id": w, "point": [1500, 200] }))["id"].as_u64().unwrap();
        call(&mut s, "place_instance", json!({ "type_id": win, "host_id": w, "point": [4000, -50] }));
        assert!(s.handle("place_instance", &json!({ "type_id": door, "host_id": w, "point": [1600, 0] })).unwrap_err().contains("overlaps"));

        // plan: the wall breaks at both openings (cut plane 1200 is inside 0..2040 and 900..2100)
        let plan = call(&mut s, "plan", json!({ "view_id": view }));
        assert_eq!(plan["walls"][0]["pieces"].as_array().unwrap().len(), 3);
        let inserts = plan["inserts"].as_array().unwrap();
        assert_eq!(inserts.len(), 2);
        let dr = inserts.iter().find(|i| i["category"] == "Doors").unwrap();
        // the open leaf and its swing arc
        assert_eq!(dr["parts"].as_array().unwrap().iter().filter(|p| p["sub"] == "Plan Swing").count(), 2);
        assert_eq!(dr["display"], "cut");

        // hiding the Doors category hides the symbol but the opening stays
        call(&mut s, "patch_view", json!({ "id": view, "patch": { "settings": { "overrides": { "model": { "Doors": { "visible": false } } } } } }));
        let plan = call(&mut s, "plan", json!({ "view_id": view }));
        assert_eq!(plan["inserts"].as_array().unwrap().len(), 1);
        assert_eq!(plan["walls"][0]["pieces"].as_array().unwrap().len(), 3);

        // 3D: the wall mesh has pieces over and under the openings, plus door and window meshes
        let scene = call(&mut s, "scene", json!({}));
        let kinds: Vec<&str> = scene["meshes"].as_array().unwrap().iter().map(|m| m["kind"].as_str().unwrap()).collect();
        assert!(kinds.contains(&"Wall") && kinds.contains(&"Door") && kinds.contains(&"Window") && kinds.contains(&"Glass"));

        // properties: instance rows edit through patch_instance, type rows through patch_family_type
        let d = call(&mut s, "describe", json!({ "id": d1 }));
        assert_eq!(d["target"]["method"], "patch_instance");
        let rows: Vec<&Value> = d["groups"].as_array().unwrap().iter().flat_map(|g| g["rows"].as_array().unwrap()).collect();
        assert!(rows.iter().any(|r| r["label"] == "Sill Height" && r["kind"] == "number"));
        assert!(rows.iter().any(|r| r["label"] == "Width" && r["kind"] == "ro"), "type values are shown read only");
        call(&mut s, "patch_instance", json!({ "id": d1, "patch": { "mark": "D01" } }));
        let t = call(&mut s, "describe_type", json!({ "id": door }));
        assert_eq!(t["target"]["method"], "patch_family_type");
        assert!(s.handle("patch_family_type", &json!({ "id": door, "patch": { "values": { "Rough Width": 9000.0 } } })).is_err());
        let dup = call(&mut s, "duplicate_family_type", json!({ "id": door, "name": "Custom" }))["id"].as_u64().unwrap();
        call(&mut s, "patch_family_type", json!({ "id": dup, "patch": { "values": { "Width": 1000.0 } } }));

        // quantities: wall area is net of the openings, door and window schedules list the instances
        let sch = call(&mut s, "schedule", json!({}));
        let area: f64 = sch["walls"]["rows"][0][4].as_str().unwrap().parse().unwrap();
        // the door's hole is its frame's rough opening; the window's its stud opening, the 1210 x 1200 frame + 60
        let (dw, dh, _) = match s.doc.get(d1) { Some(Element::FamilyInstance(i)) => s.doc.instance_opening_size(i), _ => panic!() };
        let expect = 6.0 * 2.7 - dw * dh / 1e6 - 1.27 * 1.26;
        assert!((area - expect).abs() < 0.011, "{area} vs {expect}");
        assert_eq!(sch["doors"]["count"], 1);
        assert_eq!(sch["doors"]["rows"][0][0], "D01");
        assert_eq!(sch["windows"]["count"], 1);

        // delete the wall: hosted instances go too, and undo brings everything back
        call(&mut s, "delete", json!({ "ids": [w] }));
        assert_eq!(call(&mut s, "schedule", json!({}))["doors"]["count"], 0);
        call(&mut s, "undo", json!({}));
        assert_eq!(call(&mut s, "schedule", json!({}))["doors"]["count"], 1);
    }

    #[test]
    fn object_styles_set_the_base_look_and_view_overrides_sit_on_top() {
        let (mut s, lvl, wt, view) = setup();
        let w = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [6000, 0], "height_mm": 2700}))["id"].as_u64().unwrap();
        let style = |s: &mut Session| call(s, "plan", json!({"view_id": view}))["walls"][0]["style"].clone();
        // Walls: cut weight 3 is 0.35 mm at 1:100; Concrete 200 cuts with the Concrete material's pattern
        let st = style(&mut s);
        assert_eq!((st["line"]["weight"].as_u64(), st["line"]["width_mm"].as_f64(), st["fill"]["pattern"].as_str()), (Some(3), Some(0.35), Some("Concrete")));
        // the Object Style changes every wall; the view override still wins
        call(&mut s, "patch_object_styles", json!({"patch": {"model": {"Walls": {"cut_weight": 6, "color": [10, 20, 30], "pattern": "Dash"}}}}));
        let st = style(&mut s);
        assert_eq!((st["line"]["weight"].as_u64(), st["line"]["color"].as_str(), st["line"]["pattern"].as_str()), (Some(6), Some("#0a141e"), Some("Dash")));
        assert_eq!(st["line"]["width_mm"], 1.0);
        call(&mut s, "patch_view", json!({"id": view, "patch": {"settings": {"overrides": {"model": {"Walls": {"cut_lines": {"weight": 2}}}}}}}));
        assert_eq!(style(&mut s)["line"]["weight"], 2);
        // a coarse view uses the wall type's coarse fill; the material pattern is for medium and fine
        call(&mut s, "patch_view", json!({"id": view, "patch": {"settings": {"detail_level": "coarse"}}}));
        let st = style(&mut s);
        assert_eq!((st["fill"]["pattern"].as_str(), st["fill"]["color"].as_str()), (Some("Solid fill"), Some("#969ba2")));
        // line weights follow the view scale
        call(&mut s, "patch_view", json!({"id": view, "patch": {"settings": {"scale": 500}}}));
        assert!(style(&mut s)["line"]["width_mm"].as_f64().unwrap() < 0.35);
        // changing a material changes the cut look of walls made of it
        call(&mut s, "patch_view", json!({"id": view, "patch": {"settings": {"detail_level": "medium", "scale": 100}}}));
        let st = call(&mut s, "standards", json!({}));
        let concrete = st["materials"].as_array().unwrap().iter().find(|m| m["material"]["name"] == "Concrete").unwrap()["id"].as_u64().unwrap();
        call(&mut s, "patch_style_item", json!({"id": concrete, "patch": {"graphics": {"cut_foreground": {"pattern": "Horizontal", "color": [200, 0, 0]}}}}));
        let st = style(&mut s);
        assert_eq!((st["fill"]["pattern"].as_str(), st["fill"]["color"].as_str()), (Some("Horizontal"), Some("#c80000")));
        // errors come back as messages, and one undo reverts the last change
        assert!(s.handle("patch_object_styles", &json!({"patch": {"model": {"Walls": {"cut_weight": 40}}}})).is_err());
        call(&mut s, "undo", json!({}));
        assert_eq!(style(&mut s)["fill"]["pattern"], "Concrete");

        // subcategories: the door's swing arc has its own style
        let info = call(&mut s, "doc_info", json!({}));
        let door = info["family_types"].as_array().unwrap().iter().find(|t| t["label"] == "Single Flush Door - Metal Frame: 820 x 2040").unwrap()["id"].as_u64().unwrap();
        call(&mut s, "place_instance", json!({"type_id": door, "host_id": w, "point": [1500, 200]}));
        call(&mut s, "patch_object_styles", json!({"patch": {"model": {"Doors": {"subcategories": {"Plan Swing": {"color": [0, 128, 0], "projection_weight": 2}}}}}}));
        let plan = call(&mut s, "plan", json!({"view_id": view}));
        let swing = &plan["inserts"][0]["sub_styles"]["Plan Swing"]["line"];
        assert_eq!((swing["color"].as_str(), swing["weight"].as_u64()), (Some("#008000"), Some(2)));
        // pattern and hatch definitions travel with the plan for the canvas
        assert!(plan["line_patterns"]["Dash"].as_array().unwrap().len() >= 2);
        assert_eq!(plan["fill_patterns"]["Solid fill"]["solid"], true);
        assert!(!plan["fill_patterns"]["Diagonal crosshatch"]["lines"].as_array().unwrap().is_empty());
        // the dialogs' data
        let std = call(&mut s, "standards", json!({}));
        assert!(std["object_styles"]["model"]["Walls"].is_object() && std["line_weights"]["model"].as_array().unwrap().len() == 16);
        assert!(std["materials"].as_array().unwrap().iter().any(|m| !m["used_by"].as_array().unwrap().is_empty()));
    }

    #[test]
    fn dragging_a_wall_end_moves_only_that_wall_and_a_shared_grip_moves_both() {
        let (mut s, lvl, wt, _view) = setup();
        let mk = |s: &mut Session, a: [i64; 2], b: [i64; 2]| call(s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": a, "end": b }))["id"].as_u64().unwrap();
        let a = mk(&mut s, [0, 0], [4000, 0]);
        let b = mk(&mut s, [4000, 0], [4000, 3000]);
        call(&mut s, "move_wall_end", json!({ "id": a, "end": 1, "point": [5000, 500] }));
        let ends = |s: &mut Session, id: u64| -> Vec<f64> {
            let plan = call(s, "plan", json!({ "view_id": _view }));
            let w = plan["walls"].as_array().unwrap().iter().find(|w| w["id"] == id).unwrap().clone();
            vec![w["start"][0].as_f64().unwrap(), w["start"][1].as_f64().unwrap(), w["end"][0].as_f64().unwrap(), w["end"][1].as_f64().unwrap()]
        };
        assert_eq!(ends(&mut s, a), vec![0.0, 0.0, 5000.0, 500.0]);
        assert_eq!(ends(&mut s, b)[..2], [4000.0, 0.0], "the joined wall stays where it was");
        call(&mut s, "undo", json!({}));
        assert_eq!(ends(&mut s, a), vec![0.0, 0.0, 4000.0, 0.0]);
        // the shared grip at the corner moves both walls
        call(&mut s, "move_wall_ends", json!({ "ends": [{ "id": a, "end": 1 }, { "id": b, "end": 0 }], "point": [4500, 500] }));
        assert_eq!(ends(&mut s, a)[2..], [4500.0, 500.0]);
        assert_eq!(ends(&mut s, b)[..2], [4500.0, 500.0]);
        assert_eq!(ends(&mut s, b)[2..], [4000.0, 3000.0], "the far end of the second wall stays");
        call(&mut s, "undo", json!({}));
        assert!(s.handle("move_wall_end", &json!({ "id": a, "end": 1, "point": [0, 0] })).is_err(), "too short");
        call(&mut s, "pin", json!({ "ids": [a] }));
        assert!(s.handle("move_wall_end", &json!({ "id": a, "end": 1, "point": [5000, 0] })).is_err(), "pinned");
    }

    #[test]
    fn a_shape_of_walls_is_one_undo_step_and_joins_up() {
        let (mut s, lvl, wt, _view) = setup();
        let seg = |a: [i64; 2], b: [i64; 2]| json!([a, b]);
        let r = call(&mut s, "add_walls", json!({ "type_id": wt, "level_id": lvl, "segments": [seg([0, 0], [0, 3000]), seg([0, 3000], [4000, 3000]), seg([4000, 3000], [4000, 0]), seg([4000, 0], [0, 0])] }));
        assert_eq!(r["ids"].as_array().unwrap().len(), 4);
        let walls = |s: &mut Session| call(s, "plan", json!({"view_id": _view}))["walls"].as_array().unwrap().len();
        assert_eq!(walls(&mut s), 4);
        call(&mut s, "undo", json!({}));
        assert_eq!(walls(&mut s), 0, "the whole shape goes in one undo");
        assert!(s.handle("add_walls", &json!({ "type_id": wt, "level_id": lvl, "segments": [seg([0, 0], [0, 0])] })).is_err());
        assert!(s.handle("add_walls", &json!({ "type_id": wt, "level_id": lvl, "segments": [] })).is_err());
    }

    #[test]
    fn a_door_symbol_changes_with_detail_level() {
        let (mut s, lvl, _wt, view) = setup();
        let info = call(&mut s, "doc_info", json!({}));
        let stud = info["wall_types"].as_array().unwrap().iter().find(|t| t["name"] == "Internal Stud 90").unwrap()["id"].as_u64().unwrap();
        let w = call(&mut s, "add_wall", json!({ "type_id": stud, "level_id": lvl, "start": [0, 0], "end": [6000, 0], "height_mm": 2700 }))["id"].as_u64().unwrap();
        let door = info["family_types"].as_array().unwrap().iter().find(|t| t["label"] == "Single Flush Door - Metal Frame: 820 x 2040").unwrap()["id"].as_u64().unwrap();
        let placed = call(&mut s, "place_instance", json!({"type_id": door, "host_id": w, "point": [2000, 200]}));
        assert!(placed.get("warning").is_none(), "nothing picks or checks a frame in code: {placed}");
        // the door's own body draws it: the frame swept round the opening is cut at every level, the open leaf a
        // line at Coarse and Medium and its section (a closed outline) at Fine, the swing arc throughout
        let parts = |s: &mut Session, level: &str| -> Vec<Value> {
            call(s, "patch_view", json!({"id": view, "patch": {"settings": {"detail_level": level}}}));
            call(s, "plan", json!({"view_id": view}))["inserts"][0]["parts"].as_array().unwrap().clone()
        };
        let summary = |p: &[Value]| {
            let frame: Vec<bool> = p.iter().filter(|x| x["sub"] == "Frame/Mullion").map(|x| x["cut"].as_bool().unwrap()).collect();
            let swing = p.iter().filter(|x| x["sub"] == "Plan Swing").count();
            let leaf = p.iter().filter(|x| x["sub"] == "Plan Swing" && x["rings"][0].as_array().is_some_and(|r| r.len() == 5)).count();
            (frame.len(), frame.iter().all(|c| *c), swing, leaf)
        };
        assert_eq!(summary(&parts(&mut s, "coarse")), (2, true, 2, 0));
        assert_eq!(summary(&parts(&mut s, "medium")), (2, true, 2, 0));
        let fine = summary(&parts(&mut s, "fine"));
        assert_eq!(fine, (2, true, 2, 1));
        // a category override on Doors beats the view's level
        call(&mut s, "patch_view", json!({"id": view, "patch": {"settings": {"detail_level": "coarse", "overrides": {"model": {"Doors": {"detail_level": "fine"}}}}}}));
        let plan = call(&mut s, "plan", json!({"view_id": view}));
        assert_eq!(summary(plan["inserts"][0]["parts"].as_array().unwrap()), fine);
    }

    #[test]
    fn temporary_dimensions_over_the_api_edit_the_model_and_the_distance_row_is_gone() {
        let (mut s, lvl, wt, _view) = setup();
        let mk = |s: &mut Session, a: [i64; 2], b: [i64; 2]| call(s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": a, "end": b, "height_mm": 2700 }))["id"].as_u64().unwrap();
        let w = mk(&mut s, [0, 0], [6000, 0]);
        let _n = mk(&mut s, [0, 4000], [6000, 4000]);
        let dims = call(&mut s, "temp_dimensions", json!({ "id": w }))["dims"].as_array().unwrap().clone();
        let up = dims.iter().find(|d| d["key"] == "up").unwrap().clone();
        assert_eq!(up["value"].as_f64().unwrap(), 4000.0);
        call(&mut s, "set_temp_dimension", json!({ "edit": up["edit"], "current": 4000, "value": 3500 }));
        let after = call(&mut s, "temp_dimensions", json!({ "id": w }))["dims"].as_array().unwrap().clone();
        assert_eq!(after.iter().find(|d| d["key"] == "up").unwrap()["value"].as_f64().unwrap(), 3500.0);
        // faces setting
        let faces = call(&mut s, "temp_dimensions", json!({ "id": w, "settings": { "wall_ref": "faces" } }))["dims"].as_array().unwrap().clone();
        assert!(faces.iter().find(|d| d["key"] == "up").unwrap()["value"].as_f64().unwrap() < 3500.0);
        // a door: dimensions while placing (no edit) and once placed (editable), with no Distance from Start row
        let info = call(&mut s, "doc_info", json!({}));
        let door = info["family_types"].as_array().unwrap().iter().find(|t| t["label"] == "Single Flush Door - Metal Frame: 820 x 2040").unwrap()["id"].as_u64().unwrap();
        let pre = call(&mut s, "temp_dimensions", json!({ "type_id": door, "host_id": w, "point": [2000, 100] }))["dims"].as_array().unwrap().clone();
        assert!(pre.iter().any(|d| d["key"] == "left") && pre.iter().all(|d| d["edit"].is_null()));
        let d = call(&mut s, "place_instance", json!({ "type_id": door, "host_id": w, "point": [2000, 100] }))["id"].as_u64().unwrap();
        let desc = call(&mut s, "describe", json!({ "id": d }));
        assert!(!desc.to_string().contains("Distance from Start"));
        let placed = call(&mut s, "temp_dimensions", json!({ "id": d }))["dims"].as_array().unwrap().clone();
        assert!(!placed.iter().find(|d| d["key"] == "left").unwrap()["edit"].is_null());
    }

    #[test]
    fn several_selected_elements_share_rows_change_type_together_and_undo_as_one_step() {
        let (mut s, lvl, wt, _view) = setup();
        let info = call(&mut s, "doc_info", json!({}));
        let other = info["wall_types"].as_array().unwrap().iter().find(|t| t["id"].as_u64().unwrap() != wt).unwrap()["id"].as_u64().unwrap();
        let a = call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [4000, 0], "height_mm": 2700}))["id"].as_u64().unwrap();
        let b = call(&mut s, "add_wall", json!({"type_id": other, "level_id": lvl, "start": [0, 3000], "end": [4000, 3000], "height_mm": 3000}))["id"].as_u64().unwrap();
        let row = |d: &Value, label: &str| d["groups"].as_array().unwrap().iter().flat_map(|g| g["rows"].as_array().unwrap().clone()).find(|r| r["label"] == label);
        let d = call(&mut s, "describe_multi", json!({"ids": [a, b]}));
        assert_eq!(d["title"], "Walls (2)");
        assert_eq!(d["type_kind"], "wall");
        assert!(d["type_id"].is_null(), "different types");
        // heights differ, so the row varies, and one edit sets both
        let h = row(&d, "Unconnected Height").unwrap();
        assert_eq!(h["varies"], true);
        let target = d["target"].clone();
        assert_eq!(target["method"], "patch_multi");
        call(&mut s, "patch_multi", json!({"ids": [a, b], "patch": {"height_mm": 3300}}));
        let d = call(&mut s, "describe_multi", json!({"ids": [a, b]}));
        assert!(row(&d, "Unconnected Height").unwrap().get("varies").is_none());
        assert_eq!(row(&d, "Unconnected Height").unwrap()["raw"], 3300.0);
        // one type for all
        call(&mut s, "set_type_multi", json!({"ids": [a, b], "type_id": wt}));
        let d = call(&mut s, "describe_multi", json!({"ids": [a, b]}));
        assert_eq!(d["type_id"], wt);
        // two steps, each undone in one go
        call(&mut s, "undo", json!({}));
        assert!(call(&mut s, "describe_multi", json!({"ids": [a, b]}))["type_id"].is_null());
        call(&mut s, "undo", json!({}));
        let h = call(&mut s, "describe", json!({"id": b}));
        assert_eq!(row(&h, "Unconnected Height").unwrap()["raw"], 3000.0);
        // a failing patch changes nothing
        assert!(s.handle("patch_multi", &json!({"ids": [a, b], "patch": {"base_level": 99999}})).is_err());
        assert_eq!(row(&call(&mut s, "describe", json!({"id": a})), "Unconnected Height").unwrap()["raw"], 2700.0);
        // a wall and a floor share only what both have
        let ft = info["floor_types"][0]["id"].as_u64().unwrap();
        let f = call(&mut s, "add_floor", json!({"type_id": ft, "level_id": lvl, "points": [[0, 0], [3000, 0], [3000, 3000], [0, 3000]]}))["id"].as_u64().unwrap();
        let d = call(&mut s, "describe_multi", json!({"ids": [a, f]}));
        assert_eq!(d["title"], "Multiple Categories (2)");
        assert!(d["type_kind"].is_null());
    }

    #[test]
    fn a_new_project_has_a_site_plan_and_four_elevations_and_levels_and_points_edit_through_the_palette() {
        let (mut s, lvl, wt, _view) = setup();
        let info = call(&mut s, "doc_info", json!({}));
        let names: Vec<String> = info["views"].as_array().unwrap().iter().map(|v| v["name"].as_str().unwrap().to_string()).collect();
        for n in ["Site", "North", "South", "East", "West"] {
            assert!(names.iter().any(|x| x == n), "missing view {n}");
        }
        let site = info["views"].as_array().unwrap().iter().find(|v| v["name"] == "Site").unwrap()["id"].as_u64().unwrap();
        let plan = call(&mut s, "plan", json!({"view_id": site}));
        assert_eq!(plan["markers"].as_array().unwrap().len(), 4);
        for m in plan["markers"].as_array().unwrap() {
            assert_eq!(m["slots"].as_array().unwrap().iter().filter(|x| !x["view_id"].is_null()).count(), 1);
        }
        assert_eq!(plan["site_points"]["base"]["id"], crate::SITE_BASE_ID);
        // every other plan hides both points until its Visibility/Graphics turns them on, one at a time
        let ground = info["views"].as_array().unwrap().iter().find(|v| v["name"] == "Ground").unwrap()["id"].as_u64().unwrap();
        assert!(call(&mut s, "plan", json!({"view_id": ground}))["site_points"].is_null());
        call(&mut s, "patch_view", json!({"id": ground, "patch": {"settings": {"overrides": {"model": {"Survey Point": {"visible": true}}}}}}));
        let gp = call(&mut s, "plan", json!({"view_id": ground}));
        assert!(gp["site_points"]["base"].is_null() && gp["site_points"]["survey"]["id"] == crate::SITE_SURVEY_ID);
        // an elevation draws a wall in front of it
        call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [6000, 0], "height_mm": 2700}));
        let north = info["views"].as_array().unwrap().iter().find(|v| v["name"] == "North").unwrap()["id"].as_u64().unwrap();
        let e = call(&mut s, "elevation", json!({"view_id": north}));
        assert!(!e["items"].as_array().unwrap().is_empty());
        assert!(e["levels"].as_array().unwrap().len() >= 2);
        // levels: add, rename through the palette, refuse a duplicate name
        let l3 = call(&mut s, "add_level", json!({"elevation": 6000.0}))["id"].as_u64().unwrap();
        let d = call(&mut s, "describe", json!({"id": l3}));
        assert_eq!(d["kind"], "Level");
        call(&mut s, "patch_level", json!({"id": l3, "patch": {"name": "Roof"}}));
        assert!(s.handle("patch_level", &json!({"id": l3, "patch": {"name": "Level 1"}})).is_err());
        assert!(call(&mut s, "doc_info", json!({}))["levels"].as_array().unwrap().iter().any(|l| l["name"] == "Roof"));
        call(&mut s, "delete_level", json!({"id": l3}));
        // the base point reads shared coordinates; typing new ones moves the shared origin, not the point
        let d = call(&mut s, "describe", json!({"id": crate::SITE_BASE_ID}));
        assert_eq!(d["kind"], "SitePoint");
        call(&mut s, "patch_project_location", json!({"patch": {"base_shared_x": 5000.0, "base_shared_y": 7000.0, "angle_true_north_deg": 12.0}}));
        let d = call(&mut s, "describe", json!({"id": crate::SITE_BASE_ID}));
        let rows: Vec<Value> = d["groups"].as_array().unwrap().iter().flat_map(|g| g["rows"].as_array().unwrap().clone()).collect();
        let raw = |l: &str| rows.iter().find(|r| r["label"] == l).unwrap()["raw"].as_f64().unwrap();
        assert_eq!(raw("E/W"), 5000.0);
        assert_eq!(raw("N/S"), 7000.0);
        assert_eq!(raw("Angle to True North"), 12.0);
        let plan = call(&mut s, "plan", json!({"view_id": site}));
        assert_eq!(plan["site_points"]["base"]["x"], 0.0);
        // a plan turns by the angle to true north only when set to True North, as the Site plan starts
        assert_eq!(plan["north_turn_deg"], 12.0);
        call(&mut s, "patch_view", json!({"id": site, "patch": {"settings": {"orientation": "project_north"}}}));
        assert_eq!(call(&mut s, "plan", json!({"view_id": site}))["north_turn_deg"], 0.0);
        call(&mut s, "patch_view", json!({"id": site, "patch": {"settings": {"orientation": "true_north"}}}));
        // pinned points refuse to move; undo walks back
        call(&mut s, "patch_project_location", json!({"patch": {"base_pinned": true}}));
        assert!(s.handle("move_site_point", &json!({"which": "base", "point": [100.0, 100.0]})).is_err());
        call(&mut s, "patch_project_location", json!({"patch": {"base_pinned": false}}));
        call(&mut s, "move_site_point", json!({"which": "base", "point": [100.0, 100.0]}));
        let plan = call(&mut s, "plan", json!({"view_id": site}));
        assert_eq!(plan["site_points"]["base"]["x"], 100.0);
        // an unclipped survey point moves by typing shared coordinates; a clipped one refuses
        assert!(s.handle("patch_project_location", &json!({"patch": {"survey_shared_x": 10.0}})).is_err());
        call(&mut s, "patch_project_location", json!({"patch": {"survey_clipped": false}}));
        call(&mut s, "patch_project_location", json!({"patch": {"survey_shared_x": 2500.0}}));
        let plan = call(&mut s, "plan", json!({"view_id": site}));
        assert_eq!(plan["site_points"]["survey"]["x"], -2500.0); // shared origin x is -5000 after the base point edit above
        // marker: turn a pointer off through the palette, then rotate it
        let m = call(&mut s, "add_elevation_marker", json!({"level_id": lvl, "point": [3000.0, -9000.0], "slots": [true, true, true, true]}))["id"].as_u64().unwrap();
        let find = |plan: &Value| plan["markers"].as_array().unwrap().iter().find(|x| x["id"] == m).unwrap().clone();
        let plan = call(&mut s, "plan", json!({"view_id": site}));
        assert!(!find(&plan)["slots"][2]["view_id"].is_null());
        call(&mut s, "patch_marker", json!({"id": m, "patch": {"slot_on": {"2": false}}}));
        let plan = call(&mut s, "plan", json!({"view_id": site}));
        assert!(find(&plan)["slots"][2]["view_id"].is_null());
        call(&mut s, "patch_marker", json!({"id": m, "patch": {"rotation_deg": 30.0}}));
        let plan = call(&mut s, "plan", json!({"view_id": site}));
        assert_eq!(find(&plan)["rotation_deg"], 30.0);
    }

    #[test]
    fn level_and_grid_ends_lock_through_the_api() {
        let (mut s, _lvl, _wt, _view) = setup();
        let info = call(&mut s, "doc_info", json!({}));
        let north = info["views"].as_array().unwrap().iter().find(|v| v["name"] == "North").unwrap()["id"].as_u64().unwrap();
        let levels: Vec<u64> = info["levels"].as_array().unwrap().iter().map(|l| l["id"].as_u64().unwrap()).collect();
        let (l1, l2) = (levels[0], levels[1]);
        let ext = json!([[-2000.0, 0.0], [9000.0, 0.0]]);
        // the first drag of a level that fits the view gives it an extent from the view's ends
        call(&mut s, "set_level_end", json!({"id": l1, "end": 1, "point": [10000.0, 0.0], "extent": ext}));
        call(&mut s, "set_level_end", json!({"id": l2, "end": 1, "point": [10000.0, 0.0], "extent": ext}));
        call(&mut s, "lock_ends", json!({"a": {"id": l1, "end": 1}, "b": {"id": l2, "end": 1}}));
        call(&mut s, "set_level_end", json!({"id": l1, "end": 1, "point": [12000.0, 0.0]}));
        let e = call(&mut s, "elevation", json!({"view_id": north}));
        let line = |id: u64| e["levels"].as_array().unwrap().iter().find(|l| l["id"] == id).unwrap().clone();
        assert_eq!(line(l1)["u0"].as_f64().unwrap().abs(), line(l2)["u0"].as_f64().unwrap().abs());
        assert_eq!(line(l1)["locks"][1][0]["id"], l2);
        call(&mut s, "unlock_ends", json!({"a": {"id": l1, "end": 1}, "b": {"id": l2, "end": 1}}));
        assert!(call(&mut s, "elevation", json!({"view_id": north}))["levels"].as_array().unwrap().iter().all(|l| l["locks"][1].as_array().unwrap().is_empty()));
    }

    #[test]
    fn deleting_markers_views_and_levels_and_pinning_them() {
        let (mut s, lvl, _wt, _view) = setup();
        let info = call(&mut s, "doc_info", json!({}));
        let view_named = |info: &Value, n: &str| info["views"].as_array().unwrap().iter().find(|v| v["name"] == n).map(|v| v["id"].as_u64().unwrap());
        // deleting one elevation view turns that pointer off; the other three stay
        let north = view_named(&info, "North").unwrap();
        call(&mut s, "delete", json!({"ids": [north]}));
        let after = call(&mut s, "doc_info", json!({}));
        assert!(view_named(&after, "North").is_none());
        assert!(view_named(&after, "South").is_some());
        // one undo brings it back
        call(&mut s, "undo", json!({}));
        assert!(view_named(&call(&mut s, "doc_info", json!({})), "North").is_some());
        // a marker goes with all its views, and pinning it blocks that
        let m = call(&mut s, "add_elevation_marker", json!({"level_id": lvl, "point": [0.0, -8000.0], "slots": [true, true, false, false]}))["id"].as_u64().unwrap();
        call(&mut s, "pin", json!({"ids": [m], "pinned": true}));
        assert!(s.handle("delete", &json!({"ids": [m]})).is_err());
        assert!(s.handle("patch_marker", &json!({"id": m, "patch": {"rotation_deg": 90.0}})).is_err());
        call(&mut s, "pin", json!({"ids": [m], "pinned": false}));
        let n_views = call(&mut s, "doc_info", json!({}))["views"].as_array().unwrap().len();
        call(&mut s, "delete", json!({"ids": [m]}));
        assert_eq!(call(&mut s, "doc_info", json!({}))["views"].as_array().unwrap().len(), n_views - 2);
        // base and survey points pin through the same command and cannot be deleted
        call(&mut s, "pin", json!({"ids": [crate::SITE_BASE_ID], "pinned": true}));
        assert!(s.handle("move_site_point", &json!({"which": "base", "point": [5.0, 5.0]})).is_err());
        assert!(s.handle("delete", &json!({"ids": [crate::SITE_BASE_ID]})).is_err());
        // a pinned level cannot move or go
        let l2 = call(&mut s, "add_level", json!({"elevation": 3000.0}))["id"].as_u64().unwrap();
        call(&mut s, "pin", json!({"ids": [l2], "pinned": true}));
        assert!(s.handle("patch_level", &json!({"id": l2, "patch": {"display_elevation_mm": 3300.0}})).is_err());
        assert!(s.handle("delete", &json!({"ids": [l2]})).is_err());
        call(&mut s, "pin", json!({"ids": [l2], "pinned": false}));
        call(&mut s, "delete", json!({"ids": [l2]}));
    }

    #[test]
    fn grids_draw_in_plan_and_elevation_and_edit_through_the_palette() {
        let (mut s, lvl, wt, view) = setup();
        let line = |a: [f64; 2], b: [f64; 2]| json!({"type": "line", "a": {"x": a[0], "y": a[1]}, "b": {"x": b[0], "y": b[1]}});
        let g1 = call(&mut s, "add_grid", json!({"curves": [line([0.0, -1000.0], [0.0, 9000.0])]}))["id"].as_u64().unwrap();
        let g2 = call(&mut s, "add_grid", json!({"curves": [line([6000.0, -1000.0], [6000.0, 9000.0])]}))["id"].as_u64().unwrap();
        call(&mut s, "add_wall", json!({"type_id": wt, "level_id": lvl, "start": [0, 0], "end": [6000, 0], "height_mm": 2700}));
        let plan = call(&mut s, "plan", json!({"view_id": view}));
        let grids = plan["grids"].as_array().unwrap();
        assert_eq!(grids.len(), 2);
        assert_eq!(grids[0]["name"], "1");
        assert_eq!(grids[1]["name"], "2");
        assert_eq!(grids[0]["path"].as_array().unwrap().len(), 2);
        assert_eq!(grids[0]["style"]["line"]["pattern"], "Centre");
        // properties: name, type selector, length
        let d = call(&mut s, "describe", json!({"id": g1}));
        assert_eq!(d["kind"], "Grid");
        assert!(d["type_id"].is_u64());
        let info = call(&mut s, "doc_info", json!({}));
        assert_eq!(info["grid_types"].as_array().unwrap().len(), 1);
        call(&mut s, "patch_grid", json!({"id": g1, "patch": {"name": "A"}}));
        assert!(s.handle("patch_grid", &json!({"id": g2, "patch": {"name": "A"}})).is_err());
        // type properties edit the head size and the default heads
        let t = info["grid_types"][0]["id"].as_u64().unwrap();
        let td = call(&mut s, "describe_grid_type", json!({"id": t}));
        assert_eq!(td["kind"], "GridType");
        call(&mut s, "patch_grid_type", json!({"id": t, "patch": {"bubble_dia_mm": 10.0, "bubble_default": {"0": true}}}));
        let g3 = call(&mut s, "add_grid", json!({"curves": [line([9000.0, 0.0], [9000.0, 8000.0])]}))["id"].as_u64().unwrap();
        let plan = call(&mut s, "plan", json!({"view_id": view}));
        let new = plan["grids"].as_array().unwrap().iter().find(|g| g["id"] == g3).unwrap();
        assert_eq!(new["bubbles"], json!([true, true]));
        assert_eq!(new["bubble_dia_mm"], 10.0);
        let dup = call(&mut s, "duplicate_grid_type", json!({"id": t, "name": "Grid 12mm Bubble"}))["id"].as_u64().unwrap();
        call(&mut s, "patch_grid", json!({"id": g3, "patch": {"grid_type": dup}}));
        // several grids edit together
        call(&mut s, "patch_multi", json!({"ids": [g1, g2], "patch": {"pinned": true}}));
        assert!(s.handle("set_grid_end", &json!({"id": g1, "end": 1, "point": [0.0, 12000.0]})).is_err());
        call(&mut s, "patch_multi", json!({"ids": [g1, g2], "patch": {"pinned": false}}));
        call(&mut s, "set_grid_end", json!({"id": g1, "end": 1, "point": [0.0, 12000.0]}));
        let m = call(&mut s, "describe_multi", json!({"ids": [g1, g2]}));
        assert_eq!(m["title"], "Grids (2)");
        assert_eq!(m["type_kind"], "grid");
        // pick lines: a grid along the wall, offset to the north
        let w = call(&mut s, "plan", json!({"view_id": view}))["walls"][0]["id"].as_u64().unwrap();
        let g4 = call(&mut s, "grid_from_line", json!({"source": w, "offset": 2000.0, "point": [3000.0, 500.0]}))["id"].as_u64().unwrap();
        let plan = call(&mut s, "plan", json!({"view_id": view}));
        let p4 = plan["grids"].as_array().unwrap().iter().find(|g| g["id"] == g4).unwrap()["path"].clone();
        assert_eq!(p4[0][1], 2000.0);
        // elevations show the north-south grids
        let north = info["views"].as_array().unwrap().iter().find(|v| v["name"] == "North").unwrap()["id"].as_u64().unwrap();
        let e = call(&mut s, "elevation", json!({"view_id": north}));
        assert_eq!(e["grids"].as_array().unwrap().len(), 3);
        // in the Grids object style, as plans draw them (Centre by default)
        assert!(e["grids"].as_array().unwrap().iter().all(|g| g["style"]["line"]["pattern"] == "Centre" && g["style"]["line"]["width_mm"].as_f64().is_some()), "{}", e["grids"]);
        // an elbow in this elevation only: South keeps the head on the line; null takes it off
        let south = info["views"].as_array().unwrap().iter().find(|v| v["name"] == "South").unwrap()["id"].as_u64().unwrap();
        call(&mut s, "patch_grid", json!({"id": g1, "patch": {"view_head_offsets": {north.to_string(): 10.0}}}));
        let off = |s: &mut Session, v: u64| call(s, "elevation", json!({"view_id": v}))["grids"].as_array().unwrap().iter().find(|g| g["id"] == g1).unwrap()["head_offset"].clone();
        assert_eq!((off(&mut s, north), off(&mut s, south)), (json!(10.0), Value::Null));
        call(&mut s, "patch_grid", json!({"id": g1, "patch": {"view_head_offsets": {north.to_string(): null}}}));
        assert_eq!(off(&mut s, north), Value::Null);
        // hide the Grids category in a view: they leave the plan
        call(&mut s, "patch_view", json!({"id": view, "patch": {"settings": {"overrides": {"annotation": {"Grids": {"visible": false}}}}}}));
        assert!(call(&mut s, "plan", json!({"view_id": view}))["grids"].as_array().unwrap().is_empty());
        // delete and undo
        call(&mut s, "delete", json!({"ids": [g4]}));
        call(&mut s, "undo", json!({}));
        assert!(call(&mut s, "describe", json!({"id": g4}))["kind"] == "Grid");
    }

    #[test]
    fn roofs_draw_in_plan_3d_and_elevation_and_edit_through_the_palette() {
        let (mut s, _lvl, wt, _view) = setup();
        let info = call(&mut s, "doc_info", json!({}));
        let l2 = info["levels"][1]["id"].as_u64().unwrap();
        let rt = info["roof_types"][0]["id"].as_u64().unwrap();
        assert!(info["roof_types"].as_array().unwrap().len() >= 3);
        let line = |a: [f64; 2], b: [f64; 2]| json!({ "curve": {"type": "line", "a": {"x": a[0], "y": a[1]}, "b": {"x": b[0], "y": b[1]}}, "defines_slope": true, "slope_deg": 22.5, "overhang_mm": 0.0 });
        let edges = vec![line([0.0, 0.0], [10000.0, 0.0]), line([10000.0, 0.0], [10000.0, 6000.0]), line([10000.0, 6000.0], [0.0, 6000.0]), line([0.0, 6000.0], [0.0, 0.0])];
        // a wall for the roof to sit on, so the model has something under it
        call(&mut s, "add_wall", json!({"type_id": wt, "level_id": l2, "start": [0, 0], "end": [10000, 0], "height_mm": 2700}));
        let id = call(&mut s, "add_roof_sketch", json!({"type_id": rt, "level_id": l2, "edges": edges}))["id"].as_u64().unwrap();
        // plan: the outline, hips and ridge, and a slope symbol on each edge
        let views = call(&mut s, "doc_info", json!({}))["views"].clone();
        let v2 = views.as_array().unwrap().iter().find(|v| v["name"] == "Level 1").unwrap()["id"].as_u64().unwrap();
        let plan = call(&mut s, "plan", json!({"view_id": v2}));
        let roofs = plan["roofs"].as_array().unwrap();
        assert_eq!(roofs.len(), 1);
        assert_eq!(roofs[0]["ridges"].as_array().unwrap().len(), 5);
        assert_eq!(roofs[0]["marks"].as_array().unwrap().len(), 4);
        assert_eq!(roofs[0]["rings"].as_array().unwrap().len(), 1);
        // 3D: the roof has a mesh
        let scene = call(&mut s, "scene", json!({}));
        assert!(scene["meshes"].as_array().unwrap().iter().any(|m| m["id"] == id && m["kind"] == "Roof"));
        // properties
        let d = call(&mut s, "describe", json!({"id": id}));
        assert_eq!(d["kind"], "Roof");
        assert_eq!(d["target"]["method"], "patch_roof");
        let row = |label: &str| d["groups"].as_array().unwrap().iter().flat_map(|g| g["rows"].as_array().unwrap().iter()).find(|r| r["label"] == label).unwrap().clone();
        assert_eq!(row("Slope (degrees)")["raw"], 22.5);
        assert_eq!(row("Base Level")["value"], "Level 1");
        call(&mut s, "patch_roof", json!({"id": id, "patch": {"slope_deg": 35.0, "base_offset_mm": 100.0}}));
        let d = call(&mut s, "describe", json!({"id": id}));
        let slope = d["groups"].as_array().unwrap().iter().flat_map(|g| g["rows"].as_array().unwrap().iter()).find(|r| r["label"] == "Slope (degrees)").unwrap().clone();
        assert_eq!(slope["raw"], 35.0);
        // the footprint comes back as a sketch with the edge settings, and edits as one
        let sk = call(&mut s, "roof_sketch", json!({"id": id}));
        assert_eq!(sk["curves"].as_array().unwrap().len(), 4);
        assert_eq!(sk["curves"][0]["attr"]["slope_deg"], 35.0);
        let mut edges: Vec<Value> = sk["curves"].as_array().unwrap().iter().map(|c| json!({"curve": c["curve"], "defines_slope": c["attr"]["defines_slope"], "slope_deg": c["attr"]["slope_deg"], "overhang_mm": 0.0})).collect();
        edges[1]["defines_slope"] = json!(false);
        edges[3]["defines_slope"] = json!(false);
        call(&mut s, "set_roof_sketch", json!({"id": id, "edges": edges}));
        let plan = call(&mut s, "plan", json!({"view_id": v2}));
        assert_eq!(plan["roofs"][0]["marks"].as_array().unwrap().len(), 2);
        // a roof shows in elevations, from the east end the gable is face on
        let north = call(&mut s, "doc_info", json!({}))["views"].as_array().unwrap().iter().find(|v| v["name"] == "North").unwrap()["id"].as_u64().unwrap();
        let e = call(&mut s, "elevation", json!({"view_id": north}));
        assert!(e["items"].as_array().unwrap().iter().any(|i| i["category"] == "Roofs"));
        // the roof type changes, alone or with others
        let rt2 = call(&mut s, "doc_info", json!({}))["roof_types"][1]["id"].as_u64().unwrap();
        call(&mut s, "set_type_multi", json!({"ids": [id], "type_id": rt2}));
        let m = call(&mut s, "describe_multi", json!({"ids": [id]}));
        assert_eq!(m["type_kind"], "roof");
        // pin, move, delete and undo
        call(&mut s, "pin", json!({"ids": [id], "pinned": true}));
        assert!(s.handle("delete", &json!({"ids": [id]})).is_err());
        call(&mut s, "pin", json!({"ids": [id], "pinned": false}));
        call(&mut s, "transform", json!({"ids": [id], "kind": "move", "dx": 1000.0, "dy": 0.0}));
        let moved = call(&mut s, "plan", json!({"view_id": v2}));
        assert_eq!(moved["roofs"][0]["points"][0][0], 1000.0);
        call(&mut s, "delete", json!({"ids": [id]}));
        assert!(call(&mut s, "plan", json!({"view_id": v2}))["roofs"].as_array().unwrap().is_empty());
        call(&mut s, "undo", json!({}));
        assert_eq!(call(&mut s, "plan", json!({"view_id": v2}))["roofs"].as_array().unwrap().len(), 1);
        // hiding the Roofs category takes it out of plan and 3D
        call(&mut s, "patch_view", json!({"id": v2, "patch": {"settings": {"overrides": {"model": {"Roofs": {"visible": false}}}}}}));
        assert!(call(&mut s, "plan", json!({"view_id": v2}))["roofs"].as_array().unwrap().is_empty());
    }

    #[test]
    fn a_custom_door_family_is_made_edited_placed_and_exported_through_the_api() {
        let mut s = Session::new();
        let fid = call(&mut s, "new_family", json!({ "name": "Cottage Door", "category": "doors", "host": "wall" }))["id"].as_u64().unwrap();
        let def = call(&mut s, "family_def", json!({ "id": fid }));
        assert_eq!(def["types"].as_array().unwrap().len(), 1);
        let tid = def["types"][0]["id"].as_u64().unwrap();
        let mut body = def["body"].clone();
        let planes = body["planes"].as_array_mut().unwrap();
        planes.push(json!({ "id": 20, "name": "Left", "axis": "x", "anchor": { "type": "offset", "from": 1, "by": "-[Width]/2" } }));
        planes.push(json!({ "id": 21, "name": "Right", "axis": "x", "anchor": { "type": "offset", "from": 1, "by": "[Width]/2" } }));
        planes.push(json!({ "id": 22, "name": "Top", "axis": "z", "anchor": { "type": "offset", "from": 3, "by": "[Height]" } }));
        let rect = json!([{ "nodes": [
            { "u": { "plane": 20 }, "v": { "plane": 3 } }, { "u": { "plane": 21 }, "v": { "plane": 3 } },
            { "u": { "plane": 21 }, "v": { "plane": 22 } }, { "u": { "plane": 20 }, "v": { "plane": 22 } } ] }]);
        body["forms"] = json!([
            { "id": 30, "name": "Leaf", "shape": { "type": "extrusion", "plane": 2, "start": "0", "end": "35", "profile": rect }, "material": "Timber", "subcategory": "Panel" },
            { "id": 31, "name": "Opening", "void": true, "shape": { "type": "extrusion", "plane": 2, "start": "-120", "end": "120", "profile": rect } }
        ]);
        // the editor previews an unsaved body, flexed to another size
        let pv = call(&mut s, "family_preview", json!({ "id": fid, "type": tid, "body": body, "values": { "Width": 1000.0 } }));
        assert!(pv.get("error").is_none(), "{pv}");
        assert_eq!(pv["cut_box"][0][0], -500.0);
        assert_eq!(pv["cut_box"][1][2], 2040.0);
        assert_eq!(pv["views"]["front"].as_array().unwrap().len(), 2);
        // a body with a bad reference reports instead of failing
        let mut bad = body.clone();
        bad["forms"][0]["shape"]["plane"] = json!(99);
        assert!(call(&mut s, "family_preview", json!({ "id": fid, "body": bad }))["error"].is_string());
        // save it, place it in a wall and read the opening from the plan
        call(&mut s, "set_family_def", json!({ "id": fid, "body": body }));
        let info = call(&mut s, "doc_info", json!({}));
        let (lvl, wt) = (info["levels"][0]["id"].as_u64().unwrap(), info["wall_types"][0]["id"].as_u64().unwrap());
        let w = call(&mut s, "add_wall", json!({ "type_id": wt, "level_id": lvl, "start": [0, 0], "end": [6000, 0], "height_mm": 2700 }))["id"].as_u64().unwrap();
        let inst = call(&mut s, "place_instance", json!({ "type_id": tid, "host_id": w, "point": [3000, 0] }))["id"].as_u64().unwrap();
        let view = call(&mut s, "plan", json!({ "level_id": lvl }));
        let ins = view["inserts"].as_array().unwrap().iter().find(|i| i["id"] == inst).unwrap();
        assert!(ins["parts"].as_array().unwrap().iter().any(|p| p["sub"] == "Panel" && p["cut"] == true), "{ins}");
        // export and load back under another name
        let mut file = call(&mut s, "export_family", json!({ "id": fid }));
        assert_eq!(file["openarch_family"], 1);
        assert!(s.handle("import_family", &json!({ "file": file.clone() })).is_err(), "same name is refused");
        file["family"]["name"] = json!("Cottage Door 2");
        let id2 = call(&mut s, "import_family", json!({ "file": file }))["id"].as_u64().unwrap();
        assert!(call(&mut s, "family_def", json!({ "id": id2 }))["body"]["forms"].as_array().unwrap().len() == 2);
        // a file written before the rename carries the old format marker and still loads
        let mut old = call(&mut s, "export_family", json!({ "id": fid }));
        let n = old.as_object_mut().unwrap();
        let marker = n.remove("openarch_family").unwrap();
        n.insert("ironbark_family".into(), marker);
        old["family"]["name"] = json!("Cottage Door 3");
        assert!(s.handle("import_family", &json!({ "file": old })).is_ok());
    }

    #[test]
    fn a_family_sketch_turns_into_loops_with_its_locks_and_back() {
        let mut s = Session::new();
        let planes = json!({ "1": 0.0, "2": 0.0, "3": 0.0, "50": 300.0 });
        let line = |a: [f64; 2], b: [f64; 2]| json!({ "type": "line", "a": { "x": a[0], "y": a[1] }, "b": { "x": b[0], "y": b[1] } });
        let curves = json!([line([0.0, 0.0], [300.0, 0.0]), line([300.0, 0.0], [300.0, 200.0]), line([300.0, 200.0], [0.0, 200.0]), line([0.0, 200.0], [0.0, 0.0])]);
        let r = call(&mut s, "family_sketch_loops", json!({ "curves": curves, "locks": [{ "curve": 1, "plane": 50, "coord": "u", "on": true }], "planes": planes }));
        assert_eq!(r["ok"], true);
        let nodes = r["loops"][0]["nodes"].as_array().unwrap();
        assert_eq!(nodes.iter().filter(|n| n["u"]["plane"] == 50).count(), 2);
        let back = call(&mut s, "family_sketch_of", json!({ "loops": r["loops"], "planes": planes }));
        assert_eq!(back["curves"].as_array().unwrap().len(), 4);
        assert_eq!(back["locks"].as_array().unwrap().len(), 1);
        // an open sketch is refused with the place it is open
        let open = call(&mut s, "family_sketch_loops", json!({ "curves": [line([0.0, 0.0], [300.0, 0.0]), line([300.0, 0.0], [300.0, 200.0])], "planes": planes }));
        assert_eq!(open["ok"], false);
        assert!(open["error"]["message"].as_str().unwrap().len() > 3);
    }

    #[test]
    fn wall_floor_and_roof_types_edit_in_type_properties_and_cancel_drops_the_edits() {
        let mut s = Session::new();
        let info = call(&mut s, "doc_info", json!({}));
        let wt = info["wall_types"].as_array().unwrap().iter().find(|t| t["name"] == "Brick Veneer").unwrap()["id"].as_u64().unwrap();
        let d = call(&mut s, "describe_any_type", json!({ "id": wt }));
        assert_eq!((d["family"].as_str(), d["patch"].as_str()), (Some("Basic Wall"), Some("patch_system_type")));
        let rows: Vec<&str> = d["groups"].as_array().unwrap().iter().flat_map(|g| g["rows"].as_array().unwrap().iter().map(|r| r["label"].as_str().unwrap())).collect();
        for want in ["Structure", "Wrapping at Inserts", "Wrapping at Ends", "Width", "Function", "Coarse Scale Fill Pattern", "Thermal Resistance (R)", "Thermal Mass", "Type Mark", "Fire Rating"] {
            assert!(rows.contains(&want), "{want} missing from {rows:?}");
        }
        assert!(d["values"]["r_m2k_w"].as_f64().unwrap() > 0.5);
        // the preview of a wrapped assembly: the face brick turns into the opening
        let mut layers = d["layers"].clone();
        let flat = call(&mut s, "assembly_info", json!({ "kind": "wall", "layers": layers, "wrap_inserts": "none" }));
        let wrapped = call(&mut s, "assembly_info", json!({ "kind": "wall", "layers": layers, "wrap_inserts": "exterior" }));
        assert!(flat["error"].is_null() && flat["plan"]["layers"].as_array().unwrap().len() == 4);
        let pts = |v: &Value| v["plan"]["layers"][0]["shapes"].to_string().len();
        assert_ne!(pts(&flat), pts(&wrapped), "wrapping changes the outer leaf");
        layers[0]["thickness_mm"] = json!(0.0);
        assert!(call(&mut s, "assembly_info", json!({ "kind": "wall", "layers": layers }))["error"].as_str().unwrap().contains("membrane"));
        // edits in a session: Cancel puts everything back, including a duplicate and a rename
        let undo_before = call(&mut s, "doc_info", json!({}))["undo"].clone();
        let mark = call(&mut s, "edit_begin", json!({}))["mark"].clone();
        call(&mut s, "patch_system_type", json!({ "id": wt, "patch": { "info": { "type_mark": "W1" }, "wrap_ends": "interior" } }));
        let dup = call(&mut s, "duplicate_system_type", json!({ "id": wt, "name": "Brick Veneer 2" }))["id"].as_u64().unwrap();
        call(&mut s, "rename_type", json!({ "id": dup, "name": "Brick Veneer Custom" }));
        call(&mut s, "edit_cancel", json!({ "mark": mark }));
        let info = call(&mut s, "doc_info", json!({}));
        assert!(!info["wall_types"].as_array().unwrap().iter().any(|t| t["name"] == "Brick Veneer Custom"));
        assert_eq!(info["undo"], undo_before);
        assert_eq!(call(&mut s, "describe_any_type", json!({ "id": wt }))["wall"]["wrap_ends"], "none");
        // Apply then OK: one undo step per commit
        let mark = call(&mut s, "edit_begin", json!({}))["mark"].clone();
        call(&mut s, "patch_system_type", json!({ "id": wt, "patch": { "info": { "type_mark": "W1" } } }));
        call(&mut s, "patch_system_type", json!({ "id": wt, "patch": { "function": "interior" } }));
        call(&mut s, "edit_commit", json!({ "mark": mark, "name": "Type Properties" }));
        assert_eq!(call(&mut s, "doc_info", json!({}))["undo"], "Type Properties");
        call(&mut s, "undo", json!({}));
        assert_eq!(call(&mut s, "describe_any_type", json!({ "id": wt }))["groups"][4]["rows"][8]["value"], "");
        // floors and roofs
        let ft = info["floor_types"][0]["id"].as_u64().unwrap();
        let fd = call(&mut s, "describe_any_type", json!({ "id": ft }));
        assert_eq!(fd["family"], "Floor");
        let rt = info["roof_types"][0]["id"].as_u64().unwrap();
        assert_eq!(call(&mut s, "describe_any_type", json!({ "id": rt }))["family"], "Basic Roof");
        // every kind of type answers the one describe call
        let lt = info["level_types"][0]["id"].as_u64().unwrap();
        assert_eq!(call(&mut s, "describe_any_type", json!({ "id": lt }))["patch"], "patch_level_type");
        let ty = info["family_types"][0]["id"].as_u64().unwrap();
        assert_eq!(call(&mut s, "describe_any_type", json!({ "id": ty }))["duplicate"], "duplicate_family_type");
    }

    #[test]
    fn components_place_free_and_plans_are_made_on_request() {
        let mut s = Session::new();
        let info = call(&mut s, "doc_info", json!({}));
        let lvl = info["levels"][0]["id"].as_u64().unwrap();
        let fid = call(&mut s, "new_family", json!({ "name": "Bench", "category": "furniture", "host": "none" }))["id"].as_u64().unwrap();
        let mut body = call(&mut s, "family_def", json!({ "id": fid }))["body"].clone();
        let pt = |x: f64, y: f64| json!({ "u": { "plane": null, "off": x }, "v": { "plane": null, "off": y } });
        body["forms"] = json!([{ "id": 50, "name": "Seat", "shape": { "type": "extrusion", "plane": 3, "start": "0", "end": "450", "profile": [{ "nodes": [pt(-900.0, -200.0), pt(900.0, -200.0), pt(900.0, 200.0), pt(-900.0, 200.0)], "bulges": [], "closed": true }] }, "void": false, "cuts_host": false, "cut_by": [], "material": "", "subcategory": "", "vis": {} }]);
        call(&mut s, "set_family_def", json!({ "id": fid, "body": body }));
        let info = call(&mut s, "doc_info", json!({}));
        let tid = info["family_types"].as_array().unwrap().iter().find(|t| t["family_id"].as_u64() == Some(fid)).unwrap()["id"].as_u64().unwrap();
        let pv = call(&mut s, "type_plan_preview", json!({ "type_id": tid }));
        assert_eq!(pv["footprint"].as_array().unwrap().len(), 4, "{pv}");
        let id = call(&mut s, "place_free_instance", json!({ "type_id": tid, "level_id": lvl, "point": [1000, 2000], "rotation": 0 }))["id"].as_u64().unwrap();
        let plan_view = info["views"].as_array().unwrap().iter().find(|v| v["view_kind"] == "floor_plan" && v["level_id"].as_u64() == Some(lvl)).unwrap()["id"].as_u64().unwrap();
        let plan = call(&mut s, "plan", json!({ "view_id": plan_view }));
        assert!(plan["inserts"].as_array().unwrap().iter().any(|i| i["id"].as_u64() == Some(id) && i["category"] == "Furniture"));
        let d = call(&mut s, "describe", json!({ "id": id }));
        assert!(d.to_string().contains("Elevation from Level"));
        call(&mut s, "patch_instance", json!({ "id": id, "patch": { "offset_mm": 300.0 } }));
        let scene = call(&mut s, "scene", json!({}));
        assert!(scene["meshes"].as_array().unwrap().iter().any(|m| m["id"].as_u64() == Some(id) && m["kind"] == "Component"));
        // plans: a level makes none until asked
        let l2 = call(&mut s, "add_level", json!({ "elevation": 7000.0, "name": "Roof" }))["id"].as_u64().unwrap();
        let info = call(&mut s, "doc_info", json!({}));
        assert!(!info["views"].as_array().unwrap().iter().any(|v| v["level_id"].as_u64() == Some(l2)));
        let fp = info["view_types"].as_array().unwrap().iter().find(|t| t["view_kind"] == "floor_plan").unwrap()["id"].as_u64().unwrap();
        let made = call(&mut s, "create_plan_views", json!({ "view_type": fp, "levels": [l2], "scale": 50 }));
        assert_eq!(made["ids"].as_array().unwrap().len(), 1);
        assert!(s.handle("create_plan_views", &json!({ "view_type": fp, "levels": [l2] })).is_err());
    }

    #[test]
    fn components_on_offer_leave_out_the_family_itself_and_any_that_hold_it() {
        let mut s = Session::new();
        let a = call(&mut s, "new_family", json!({ "name": "Alpha", "category": "generic_models", "host": "none" }))["id"].as_u64().unwrap();
        let b = call(&mut s, "new_family", json!({ "name": "Beta", "category": "generic_models", "host": "none" }))["id"].as_u64().unwrap();
        let names = |s: &mut Session, id: u64| -> Vec<String> { call(s, "family_components", json!({ "id": id }))["families"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap().to_string()).collect() };
        assert!(names(&mut s, a).contains(&"Beta".to_string()) && !names(&mut s, a).contains(&"Alpha".to_string()));
        // Beta holds Alpha: Alpha cannot be offered Beta any more
        let mut body = call(&mut s, "family_def", json!({ "id": b }))["body"].clone();
        body["nested"] = json!([{ "id": 40, "family": "Alpha", "origin": [{ "off": 0.0 }, { "off": 0.0 }, { "off": 0.0 }] }]);
        call(&mut s, "set_family_def", json!({ "id": b, "body": body }));
        assert!(!names(&mut s, a).contains(&"Beta".to_string()));
        assert!(names(&mut s, b).contains(&"Alpha".to_string()));
        let one = call(&mut s, "family_components", json!({ "id": b }))["families"].as_array().unwrap().iter().find(|f| f["name"] == "Alpha").unwrap().clone();
        assert!(one["params"].is_array() && one["types"].is_array());
    }

    #[test]
    fn shared_parameter_files_are_made_edited_and_read() {
        let mut s = Session::new();
        let dir = std::env::temp_dir().join(format!("openarch_shared_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Shared").to_string_lossy().to_string();
        let r = call(&mut s, "shared_params", json!({ "path": path, "op": "create" }));
        let file = r["path"].as_str().unwrap().to_string();
        assert!(file.ends_with("Shared.txt") && r["groups"].as_array().unwrap().is_empty());
        assert!(s.handle("shared_params", &json!({ "path": file, "op": "create" })).unwrap_err().contains("already exists"));
        let g = call(&mut s, "shared_params", json!({ "path": file, "op": "add_group", "name": "Dimensions" }))["made"].as_u64().unwrap();
        let r = call(&mut s, "shared_params", json!({ "path": file, "op": "add_param", "group": g, "name": "Rough Width", "kind": "length", "description": "Opening width" }));
        let guid = r["made"].as_str().unwrap().to_string();
        let q = &r["params"][0];
        assert_eq!(q["name"], "Rough Width");
        assert_eq!(q["kind"], "length");
        assert_eq!(q["datatype"], "LENGTH");
        assert!(s.handle("shared_params", &json!({ "path": file, "op": "add_param", "group": g, "name": "rough width", "kind": "text" })).unwrap_err().contains("already"));
        let r = call(&mut s, "shared_params", json!({ "path": file, "op": "edit_param", "guid": guid, "name": "Opening Width" }));
        assert_eq!(r["params"][0]["name"], "Opening Width");
        // read again from disk: the same
        let again = call(&mut s, "shared_params", json!({ "path": file }));
        assert_eq!(again["params"][0]["guid"], guid.as_str());
        assert!(s.handle("shared_params", &json!({ "path": file, "op": "remove_group", "group": g })).is_err());
        call(&mut s, "shared_params", json!({ "path": file, "op": "remove_param", "guid": guid }));
        call(&mut s, "shared_params", json!({ "path": file, "op": "remove_group", "group": g }));
        assert!(s.handle("shared_params", &json!({ "path": dir.join("Missing.txt").to_string_lossy(), "op": "read" })).unwrap_err().contains("could not read"));
    }

    #[test]
    fn lookup_tables_import_export_and_drive_a_plane() {
        let mut s = Session::new();
        let dir = std::env::temp_dir().join(format!("openarch_lookup_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let csv = dir.join("Sizes.csv");
        std::fs::write(&csv, "Name,Pick##number,Width##length##centimeters\nA,1,70\nB,2,100\n").unwrap();
        let r = call(&mut s, "read_lookup_csv", json!({ "path": csv.to_string_lossy() }));
        assert_eq!(r["table"]["name"], "Sizes", "the file name is the table name");
        assert_eq!(r["table"]["rows"][1][2], 1000.0, "centimetres come in as millimetres");
        let bad = dir.join("Bad.csv");
        std::fs::write(&bad, "Name,Pick##number\nA,x\n").unwrap();
        assert!(s.handle("read_lookup_csv", &json!({ "path": bad.to_string_lossy() })).unwrap_err().contains("not a number"));
        let out = call(&mut s, "write_lookup_csv", json!({ "path": dir.join("Out").to_string_lossy(), "table": r["table"] }));
        assert!(out["path"].as_str().unwrap().ends_with("Out.csv"));
        let back = std::fs::read_to_string(dir.join("Out.csv")).unwrap();
        assert!(back.contains("Width##length##centimeters") && back.contains("A,1,70"), "{back}");
        // a body that holds the table solves a plane from size_lookup
        let fid = call(&mut s, "new_family", json!({ "name": "Tbl", "category": "generic_models", "host": "none" }))["id"].as_u64().unwrap();
        let mut body = call(&mut s, "family_def", json!({ "id": fid }))["body"].clone();
        body["planes"].as_array_mut().unwrap().push(json!({ "id": 90, "name": "P", "axis": "x", "anchor": { "type": "offset", "from": 1, "by": "size_lookup(Sizes, \"Width\", 5, 2)" }, "ref_kind": "weak" }));
        body["lookup_tables"] = json!([r["table"]]);
        let pv = call(&mut s, "family_preview", json!({ "id": fid, "body": body }));
        assert_eq!(pv["planes"]["90"], 1000.0, "{pv}");
        body["lookup_tables"] = json!([]);
        assert!(call(&mut s, "family_preview", json!({ "id": fid, "body": body }))["error"].as_str().unwrap().contains("no lookup table"));
    }

    #[test]
    fn family_files_save_and_load_without_linking() {
        let mut s = Session::new();
        let fid = call(&mut s, "new_family", json!({ "name": "Gate", "category": "doors", "host": "wall" }))["id"].as_u64().unwrap();
        let def = call(&mut s, "family_def", json!({ "id": fid }));
        assert!(def["source_path"].is_null(), "a new family has no file yet");
        let tid = def["types"][0]["id"].as_u64().unwrap();
        let dir = std::env::temp_dir().join(format!("openarch_famfile_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Gate");
        // save: the editor's unsaved value goes into the file, the project copy is not changed, the path is remembered
        let r = call(&mut s, "save_family_file", json!({ "id": fid, "path": path.to_string_lossy(), "values": { tid.to_string(): { "Width": 1234 } }, "loaded_at": "2026-10-20" }));
        let written = std::path::PathBuf::from(r["path"].as_str().unwrap());
        assert_eq!(written.extension().unwrap(), "oaf", "the extension is added");
        let text = std::fs::read_to_string(&written).unwrap();
        assert!(text.contains("1234") && !text.contains("source_path\": \"") , "the file holds the value and not the path");
        let def = call(&mut s, "family_def", json!({ "id": fid }));
        assert_eq!(def["source_path"].as_str().unwrap(), written.to_string_lossy());
        assert_ne!(def["types"][0]["values"]["Width"], json!(1234.0), "the project copy is untouched by Save");
        let st = call(&mut s, "family_file_status", json!({ "id": fid }));
        assert_eq!(st["found"], json!(true));
        // loading the same file over the copy is refused until a mode is given
        let info = call(&mut s, "family_file_info", json!({ "path": written.to_string_lossy() }));
        assert_eq!(info["name"], json!("Gate"));
        assert_eq!(info["exists"].as_u64(), Some(fid));
        assert!(s.handle("import_family_file", &json!({ "path": written.to_string_lossy() })).is_err());
        let r = call(&mut s, "import_family_file", json!({ "path": written.to_string_lossy(), "mode": "overwrite" }));
        assert_eq!(r["replaced"], json!(true));
        assert_eq!(call(&mut s, "family_def", json!({ "id": fid }))["types"][0]["values"]["Width"], json!(1234.0));
        // a missing file is reported, and the status says it cannot be found
        std::fs::remove_file(&written).unwrap();
        assert_eq!(call(&mut s, "family_file_status", json!({ "id": fid }))["found"], json!(false));
        assert!(s.handle("family_file_info", &json!({ "path": written.to_string_lossy() })).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn family_edit_adds_labels_and_moves_planes() {
        let mut s = Session::new();
        let id = call(&mut s, "new_family", json!({"name": "Panel", "category": "generic_models", "host": "none"}))["id"].as_u64().unwrap();
        let def = call(&mut s, "family_def", json!({"id": id}));
        let mut body = def["body"].clone();
        let mut params = def["params"].clone();
        // two planes 600 apart, then a dimension across both
        let planes = body["planes"].as_array_mut().unwrap();
        planes.push(json!({"id": 50, "name": "A", "axis": "x", "anchor": {"type": "offset", "from": 1, "by": "100"}}));
        planes.push(json!({"id": 51, "name": "B", "axis": "x", "anchor": {"type": "offset", "from": 1, "by": "700"}}));
        let r = call(&mut s, "family_edit", json!({"id": id, "body": body, "params": params, "op": "add_dim", "refs": [51, 50], "view": "plan", "at": -400}));
        let dim = r["dim"].as_u64().unwrap();
        assert_eq!(r["body"]["dims"][0]["a"], 50);
        assert_eq!(r["body"]["dims"][0]["at"], -400.0);
        body = r["body"].clone();
        // label it with a new length parameter: the far plane follows the parameter
        params.as_array_mut().unwrap().push(json!({"name": "Gap", "param_kind": "length", "default": 250.0}));
        let r = call(&mut s, "family_edit", json!({"id": id, "body": body, "params": params, "op": "patch_dim", "dim": dim, "patch": {"label": "Gap"}}));
        assert_eq!(r["body"]["dims"][0]["drives"], json!([51]));
        body = r["body"].clone();
        let pv = call(&mut s, "family_preview", json!({"id": id, "body": body, "params": params, "values": {"Gap": 300.0}}));
        assert_eq!(pv["planes"]["51"], 400.0);
        // a plane held by the dimension cannot be moved; a free one can
        let held = s.handle("family_edit", &json!({"id": id, "body": body, "params": params, "op": "move_plane", "plane": 51, "to": 900.0}));
        assert!(held.unwrap_err().contains("held by a dimension"));
        let r = call(&mut s, "family_edit", json!({"id": id, "body": body, "params": params, "op": "move_plane", "plane": 50, "to": -100.0}));
        assert_eq!(r["body"]["planes"][3]["anchor"]["by"], "-100");
        // an unknown label is refused
        assert!(s.handle("family_edit", &json!({"id": id, "body": body, "params": params, "op": "patch_dim", "dim": dim, "patch": {"label": "Nope"}})).is_err());
    }

    #[test]
    fn family_parameters_rename_and_report_their_uses() {
        let mut s = Session::new();
        let id = call(&mut s, "new_family", json!({"name": "Panel", "category": "generic_models", "host": "none"}))["id"].as_u64().unwrap();
        let def = call(&mut s, "family_def", json!({"id": id}));
        let mut body = def["body"].clone();
        let mut params = def["params"].clone();
        assert_eq!(def["settings"]["part_type"], "Normal");
        assert!(def["categories"].as_array().unwrap().iter().any(|c| c["discipline"] == "structure"));
        body["planes"].as_array_mut().unwrap().push(json!({"id": 50, "name": "A", "axis": "x", "anchor": {"type": "offset", "from": 1, "by": "Width/2"}}));
        let u = call(&mut s, "family_param_uses", json!({"params": params, "body": body, "name": "Width"}));
        assert_eq!(u["uses"], json!(["reference plane 'A'"]));
        // renaming moves the type value, the expression and a formula with it
        params.as_array_mut().unwrap().push(json!({"name": "Half", "param_kind": "length", "formula": "Width / 2", "default": 0.0}));
        let r = call(&mut s, "family_rename_param", json!({"params": params, "body": body, "old": "Width", "new": "Overall Width"}));
        assert_eq!(r["body"]["planes"][3]["anchor"]["by"], "[Overall Width]/2");
        let half = r["params"].as_array().unwrap().iter().find(|p| p["name"] == "Half").unwrap();
        assert_eq!(half["formula"], "[Overall Width] / 2");
        assert!(s.handle("family_rename_param", &json!({"params": params, "body": body, "old": "Width", "new": "Height"})).is_err());
        let tid = def["types"][0]["id"].as_u64().unwrap();
        call(&mut s, "patch_family_type", json!({"id": tid, "patch": {"values": {"Width": 700.0}}}));
        call(&mut s, "set_family_def", json!({"id": id, "params": r["params"], "body": r["body"], "renames": [["Width", "Overall Width"]]}));
        let def = call(&mut s, "family_def", json!({"id": id}));
        assert_eq!(def["types"][0]["values"]["Overall Width"], 700.0);
        assert!(def["types"][0]["values"].get("Width").is_none());
        let v = call(&mut s, "family_param_values", json!({"id": id, "type": tid}));
        let get = |n: &str| v["values"].as_array().unwrap().iter().find(|x| x["name"] == n).unwrap()["value"].clone();
        assert_eq!(get("Overall Width"), 700.0);
        assert_eq!(get("Half"), 350.0);
    }
}

#[cfg(test)]
#[path = "materials_tests.rs"]
mod materials_tests;
