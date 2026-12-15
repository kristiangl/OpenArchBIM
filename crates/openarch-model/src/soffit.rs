//! Roof soffits (Architecture > Roof > Roof: Soffit): the lining under the eaves, sketched like a floor's boundary at
//! a height above its level, flat or sloped with a slope arrow. The soffit type's layers build up from the underside
//! (the last layer faces down, as a ceiling's does). Soffits are in the Roofs category, subcategory Soffits.
//!
//! The geometry is a ceiling's: a slab whose top lies at the underside plus the type's thickness (`as_slab`), so the
//! floor surface, slope and mesh code serve it.

use serde::{Deserialize, Serialize};

use crate::curve::Curve;
use crate::element::{default_coarse_fill, Floor, IfcParams, Layer, LayerFunction, SlopeArrow, TypeInfo};
use crate::geom::Region;
use crate::styles::PatternGraphics;
use crate::{Document, Element, Id};

/// A new soffit's underside above its level when none is given (mm): a typical eave lining height.
pub const DEFAULT_HEIGHT_MM: f64 = 2550.0;

fn default_height() -> f64 {
    DEFAULT_HEIGHT_MM
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoffitType {
    pub name: String,
    /// Top first; the last faces down.
    #[serde(default)]
    pub layers: Vec<Layer>,
    #[serde(default = "default_coarse_fill")]
    pub coarse_fill: PatternGraphics,
    #[serde(default)]
    pub info: TypeInfo,
}

impl SoffitType {
    pub fn thickness_mm(&self) -> f64 {
        self.layers.iter().map(|l| l.thickness_mm).sum()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Soffit {
    pub soffit_type: Id,
    pub level: Id,
    /// Closed loops of curves; loops inside others are holes.
    pub loops: Vec<Vec<Curve>>,
    /// Height Offset From Level: where the underside sits above the level.
    #[serde(default = "default_height")]
    pub offset_mm: f64,
    #[serde(default)]
    pub slope: Option<SlopeArrow>,
    #[serde(default)]
    pub room_bounding: bool,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub comments: String,
    #[serde(default)]
    pub mark: String,
    #[serde(default)]
    pub ifc: IfcParams,
}

impl Soffit {
    pub fn new(soffit_type: Id, level: Id, loops: Vec<Vec<Curve>>, offset_mm: f64) -> Soffit {
        Soffit {
            soffit_type,
            level,
            loops,
            offset_mm,
            slope: None,
            room_bounding: false,
            pinned: false,
            comments: String::new(),
            mark: String::new(),
            ifc: IfcParams { guid: crate::element::new_ifc_guid(), ..Default::default() },
        }
    }

    /// The soffit as a slab `thickness` thick: its top at the underside plus the thickness.
    pub fn as_slab(&self, thickness: f64) -> Floor {
        let mut f = Floor::new(self.soffit_type, self.level, self.loops.clone());
        f.offset_mm = self.offset_mm + thickness;
        f.slope = self.slope.clone();
        f.room_bounding = self.room_bounding;
        f
    }

    pub fn regions(&self, tol: f64) -> Vec<Region> {
        self.as_slab(0.0).regions(tol)
    }
}

/// The starter soffit types: a 4.5 fibre cement sheet, and the same on 35 battens.
pub(crate) fn starter_soffit_types() -> Vec<SoffitType> {
    let fc = || Layer::new("Fibre Cement", 4.5, LayerFunction::Finish2, true);
    vec![
        SoffitType { name: "Fibre Cement 4.5".into(), layers: vec![fc()], coarse_fill: default_coarse_fill(), info: TypeInfo::default() },
        SoffitType {
            name: "Fibre Cement on Battens".into(),
            layers: vec![Layer::new("Timber Batten", 35.0, LayerFunction::Substrate, false), fc()],
            coarse_fill: default_coarse_fill(),
            info: TypeInfo::default(),
        },
    ]
}

impl Document {
    pub fn soffit_types(&self) -> Vec<(Id, &SoffitType)> {
        self.iter().filter_map(|(i, e)| if let Element::SoffitType(t) = e { Some((i, t)) } else { None }).collect()
    }

    pub fn soffit_type(&self, id: Id) -> Option<&SoffitType> {
        match self.get(id)? {
            Element::SoffitType(t) => Some(t),
            _ => None,
        }
    }

    pub fn soffits(&self) -> Vec<(Id, &Soffit)> {
        self.iter().filter_map(|(i, e)| if let Element::Soffit(s) = e { Some((i, s)) } else { None }).collect()
    }

    pub fn soffit(&self, id: Id) -> Option<&Soffit> {
        match self.get(id)? {
            Element::Soffit(s) => Some(s),
            _ => None,
        }
    }

    pub fn soffit_thickness(&self, s: &Soffit) -> f64 {
        self.soffit_type(s.soffit_type).map_or(0.0, |t| t.thickness_mm())
    }

    /// The soffit's slab, for meshes, sections and quantities.
    pub fn soffit_slab(&self, s: &Soffit) -> Floor {
        s.as_slab(self.soffit_thickness(s))
    }

    /// The starter soffit types (and the fibre cement they use), added to a project that has none.
    pub fn ensure_soffit_types(&mut self) -> Result<(), String> {
        if !self.soffit_types().is_empty() {
            return Ok(());
        }
        let material = if self.material("Fibre Cement").is_none() {
            crate::styles::starter_materials().into_iter().find(|m| m.name == "Plasterboard").map(|mut m| {
                m.name = "Fibre Cement".into();
                m.class = "Cement".into();
                m.graphics.shading_color = [214, 212, 204];
                m
            })
        } else {
            None
        };
        self.transact("Soffit types", |tx| {
            if let Some(m) = material {
                tx.add(Element::Material(m));
            }
            for t in starter_soffit_types() {
                tx.add(Element::SoffitType(t));
            }
            Ok(())
        })
    }

    fn check_soffit(&self, s: &Soffit) -> Result<(), String> {
        if self.soffit_type(s.soffit_type).is_none() {
            return Err("unknown soffit type".into());
        }
        if self.level(s.level).is_none() {
            return Err("unknown level".into());
        }
        if !s.offset_mm.is_finite() {
            return Err("the height offset must be a number".into());
        }
        self.check_floor_sketch(&s.loops.concat())?;
        Ok(())
    }

    /// A soffit from a finished sketch's curves, its underside `offset_mm` above the level.
    pub fn add_soffit_sketch(&mut self, soffit_type: Id, level: Id, curves: Vec<Curve>, offset_mm: f64, slope: Option<SlopeArrow>) -> Result<Id, String> {
        let loops = self.check_floor_sketch(&curves)?;
        let mut s = Soffit::new(soffit_type, level, loops, offset_mm);
        s.slope = slope;
        self.check_soffit(&s)?;
        self.transact("Create soffit", |tx| Ok(tx.add(Element::Soffit(s))))
    }

    /// Edit Boundary's Finish: the soffit's new sketch, one undo step.
    pub fn set_soffit_sketch(&mut self, id: Id, curves: Vec<Curve>, slope: Option<SlopeArrow>) -> Result<(), String> {
        let mut s = self.soffit(id).cloned().ok_or("not a soffit")?;
        self.refuse_pinned(&[id], "edited")?;
        s.loops = self.check_floor_sketch(&curves)?;
        s.slope = slope;
        self.check_soffit(&s)?;
        self.transact("Edit soffit boundary", |tx| tx.update(id, Element::Soffit(s)))
    }

    pub fn patch_soffit(&mut self, id: Id, patch: &serde_json::Value) -> Result<(), String> {
        let old = self.soffit(id).cloned().ok_or("not a soffit")?;
        let s: Soffit = crate::doc::apply_patch(&old, patch)?;
        if old.pinned && s.pinned && (s.loops != old.loops || s.level != old.level || s.offset_mm != old.offset_mm) {
            return Err("Unpin the soffit before moving it.".into());
        }
        self.check_soffit(&s)?;
        self.transact("Soffit properties", |tx| tx.update(id, Element::Soffit(s)))
    }

    /// Type Properties edits go through the system-type checks (layers, unique name).
    pub fn patch_soffit_type(&mut self, id: Id, patch: &serde_json::Value) -> Result<(), String> {
        self.soffit_type(id).ok_or("not a soffit type")?;
        self.patch_system_type(id, patch)
    }

    pub fn duplicate_soffit_type(&mut self, id: Id, name: &str) -> Result<Id, String> {
        self.soffit_type(id).ok_or("not a soffit type")?;
        self.duplicate_system_type(id, name)
    }

    /// The sketch a soffit's Edit Boundary starts from: its loops as loose curves.
    pub fn soffit_sketch_curves(&self, id: Id) -> Option<Vec<Curve>> {
        Some(self.soffit(id)?.loops.concat())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Point;

    #[test]
    fn a_soffit_is_sketched_and_sits_at_its_height() {
        let mut d = Document::new_project();
        d.ensure_soffit_types().unwrap();
        assert!(d.material("Fibre Cement").is_some());
        let t = d.soffit_types()[0].0;
        let lv = d.levels()[0].0;
        let pts = [Point::new(0.0, -600.0), Point::new(8000.0, -600.0), Point::new(8000.0, 0.0), Point::new(0.0, 0.0)];
        let curves: Vec<Curve> = (0..4).map(|i| Curve::line(pts[i], pts[(i + 1) % 4])).collect();
        let id = d.add_soffit_sketch(t, lv, curves, 2550.0, None).unwrap();
        let s = d.soffit(id).unwrap().clone();
        let slab = d.soffit_slab(&s);
        assert!((slab.offset_mm - 2554.5).abs() < 1e-6, "the top is the underside plus the lining");
        d.patch_soffit(id, &serde_json::json!({ "offset_mm": 2700.0 })).unwrap();
        assert!((d.soffit(id).unwrap().offset_mm - 2700.0).abs() < 1e-6);
        assert!(crate::mesh::soffit_layer_meshes(&d, d.soffit(id).unwrap()).iter().any(|(_, m)| !m.is_empty()));
        let dup = d.duplicate_soffit_type(t, "Other").unwrap();
        d.patch_soffit(id, &serde_json::json!({ "soffit_type": dup })).unwrap();
        d.delete_items(&[id]).unwrap();
        assert!(d.soffit(id).is_none());
    }
}
