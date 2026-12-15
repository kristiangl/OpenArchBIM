//! Camera views (View > 3D View > Camera): a perspective 3D view placed by picking the eye and the point it looks
//! at in a plan. The eye and target are kept with the view so Properties can set their heights, and they follow
//! the view when it is orbited.

use crate::sectionbox::Xyz;
use serde::{Deserialize, Serialize};

fn yes() -> bool {
    true
}
fn far() -> f64 {
    30000.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    /// mm, absolute.
    pub eye: Xyz,
    pub target: Xyz,
    #[serde(default = "yes")]
    pub perspective: bool,
    #[serde(default)]
    pub far_clip_active: bool,
    #[serde(default = "far")]
    pub far_clip_mm: f64,
}

/// Eye height above the level for a camera placed in a plan.
pub const EYE_HEIGHT_MM: f64 = 1750.0;

impl Camera {
    pub fn new(eye: Xyz, target: Xyz) -> Camera {
        Camera { eye, target, perspective: true, far_clip_active: false, far_clip_mm: far() }
    }

    /// The 3D viewport's orbit (turn, tilt, distance in metres, the point looked at in metres) that puts the eye
    /// here looking at the target.
    pub fn orbit(&self) -> [f64; 6] {
        let (dx, dy, dz) = ((self.eye.x - self.target.x) / 1000.0, (self.eye.y - self.target.y) / 1000.0, (self.eye.z - self.target.z) / 1000.0);
        let dist = (dx * dx + dy * dy + dz * dz).sqrt().max(0.01);
        let el = (dz / dist).clamp(-1.0, 1.0).asin();
        let az = dy.atan2(dx);
        [az, el, dist, self.target.x / 1000.0, self.target.y / 1000.0, self.target.z / 1000.0]
    }

    /// The camera where an orbit puts it, keeping the other settings.
    pub fn from_orbit(&self, o: [f64; 6]) -> Camera {
        let (az, el, dist) = (o[0], o[1], o[2]);
        let t = Xyz { x: o[3] * 1000.0, y: o[4] * 1000.0, z: o[5] * 1000.0 };
        let eye = Xyz { x: t.x + dist * 1000.0 * el.cos() * az.cos(), y: t.y + dist * 1000.0 * el.cos() * az.sin(), z: t.z + dist * 1000.0 * el.sin() };
        Camera { eye, target: t, ..self.clone() }
    }

    pub fn check(&self) -> Result<(), String> {
        let ok = [self.eye.x, self.eye.y, self.eye.z, self.target.x, self.target.y, self.target.z, self.far_clip_mm].iter().all(|v| v.is_finite());
        if !ok {
            return Err("camera positions are numbers".into());
        }
        let d = ((self.eye.x - self.target.x).powi(2) + (self.eye.y - self.target.y).powi(2) + (self.eye.z - self.target.z).powi(2)).sqrt();
        if d < 10.0 {
            return Err("the camera's eye and target are in the same place".into());
        }
        if self.far_clip_mm <= 0.0 {
            return Err("the far clip offset is more than zero".into());
        }
        Ok(())
    }
}

impl crate::doc::Document {
    /// A camera view from `eye` looking at `target`, both at eye height above `level`. Returns the view's id.
    pub fn add_camera_view(&mut self, level: crate::element::Id, eye: crate::geom::Point, target: crate::geom::Point) -> Result<crate::element::Id, String> {
        let z = self.level(level).ok_or("no such level")?.elevation_mm + EYE_HEIGHT_MM;
        let cam = Camera::new(Xyz { x: eye.x, y: eye.y, z }, Xyz { x: target.x, y: target.y, z });
        cam.check()?;
        let mut n = 1;
        let name = loop {
            let name = format!("3D View {n}");
            if !self.view_name_taken(&name, crate::view::ViewKind::ThreeD, None) {
                break name;
            }
            n += 1;
        };
        let mut v = crate::view::View::three_d(&name);
        v.orbit = Some(cam.orbit());
        v.camera = Some(cam);
        v.settings.visual_style = crate::view::VisualStyle::Shaded;
        self.transact("Camera", |tx| Ok(tx.add(crate::element::Element::View(v))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Point;

    #[test]
    fn a_camera_round_trips_through_its_orbit() {
        let c = Camera::new(Xyz { x: 1000.0, y: -5000.0, z: 1750.0 }, Xyz { x: 4000.0, y: 2000.0, z: 1200.0 });
        let back = c.from_orbit(c.orbit());
        assert!((back.eye.x - c.eye.x).abs() < 1e-6 && (back.eye.y - c.eye.y).abs() < 1e-6 && (back.eye.z - c.eye.z).abs() < 1e-6);

        let mut d = crate::doc::Document::new_project();
        let lv = d.levels()[1].0;
        let id = d.add_camera_view(lv, Point::new(0.0, -8000.0), Point::new(0.0, 0.0)).unwrap();
        let v = d.view(id).unwrap();
        assert!((v.camera.as_ref().unwrap().eye.z - 4750.0).abs() < 1e-6);
        // raising the eye in Properties moves the orbit; orbiting moves the eye
        d.patch_view(id, &serde_json::json!({ "camera": { "eye": { "z": 9000.0 } } })).unwrap();
        assert!(d.view(id).unwrap().orbit.unwrap()[1] > 0.3);
        let mut o = d.view(id).unwrap().orbit.unwrap();
        o[0] += 0.5;
        d.patch_view(id, &serde_json::json!({ "orbit": o })).unwrap();
        let e = &d.view(id).unwrap().camera.as_ref().unwrap().eye;
        assert!(e.x.abs() > 100.0);
        assert!(d.add_camera_view(lv, Point::new(0.0, 0.0), Point::new(0.0, 0.0)).is_err());
    }
}
