//! Duplicate View (Duplicate, Duplicate with Detailing, Duplicate as Dependent) and dependent views.
//!
//! A dependent view shows its primary view through its own crop region: the primary's view settings (graphics,
//! range, scale, detail level, template, phase) and its annotations are shared, and a change to either made from a
//! dependent lands on the primary. A dependent keeps its own name, crop, scope box and title on sheet, so a large
//! plan can be split across sheets. Convert to Independent gives it copies of the settings and the annotations.
//! Deleting a primary view deletes its dependents.

use serde::{Deserialize, Serialize};

use crate::element::Element;
use crate::view::View;
use crate::{Document, Id};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DuplicateMode {
    /// The view and its settings, without view-specific elements.
    Duplicate,
    /// The view with copies of its detail lines, regions, text, images and symbols.
    WithDetailing,
    /// A dependent of the view (of its primary, for a dependent).
    Dependent,
}

/// What a dependent view keeps for itself: everything else in a patch goes to its primary.
const OWN_KEYS: &[&str] = &["name", "crop", "scope_box", "title_on_sheet", "rotation_on_sheet"];

impl Document {
    /// The primary view of a dependent view, if it is one (and its primary is still there).
    pub fn primary_of(&self, view: Id) -> Option<Id> {
        self.view(view)?.parent.filter(|p| self.view(*p).is_some())
    }

    /// The view whose settings and annotations a view shows: its primary for a dependent, else itself.
    pub fn annotation_view(&self, view: Id) -> Id {
        self.primary_of(view).unwrap_or(view)
    }

    /// The dependents of a view, in name order.
    pub fn dependents_of(&self, view: Id) -> Vec<Id> {
        let mut out: Vec<(Id, &View)> = self.views().into_iter().filter(|(_, v)| v.parent == Some(view)).collect();
        out.sort_by(|a, b| a.1.name.cmp(&b.1.name));
        out.into_iter().map(|(id, _)| id).collect()
    }

    /// A patch to a dependent view split into what it keeps and what goes to its primary.
    pub(crate) fn split_dependent_patch(&self, id: Id, patch: &serde_json::Value) -> Option<(Id, serde_json::Value, serde_json::Value)> {
        let primary = self.primary_of(id)?;
        let o = patch.as_object()?;
        let (own, shared): (serde_json::Map<_, _>, serde_json::Map<_, _>) = o.clone().into_iter().partition(|(k, _)| OWN_KEYS.contains(&k.as_str()));
        if shared.is_empty() {
            return None;
        }
        Some((primary, serde_json::Value::Object(own), serde_json::Value::Object(shared)))
    }

    /// Duplicate a view the way the Duplicate View menu does.
    pub fn duplicate_view_as(&mut self, id: Id, mode: DuplicateMode) -> Result<Id, String> {
        match mode {
            DuplicateMode::Duplicate => self.duplicate_view(id),
            DuplicateMode::WithDetailing => {
                let source = self.annotation_view(id);
                let extra = self.detail_copies(source, source);
                self.grouped("Duplicate with Detailing", |d| {
                    let nid = d.duplicate_view(id)?;
                    // a dependent duplicated with detailing stands on its own, with its primary's settings
                    if d.view(nid).is_some_and(|v| v.parent.is_some()) {
                        let mut v = d.view(nid).cloned().unwrap();
                        let p = d.view(source).cloned().unwrap();
                        v.parent = None;
                        v.settings = p.settings;
                        v.template = p.template;
                        v.phase = p.phase;
                        d.transact("Duplicate with Detailing", |tx| tx.update(nid, Element::View(v)))?;
                    }
                    if !extra.is_empty() {
                        d.transact("Duplicate with Detailing", |tx| {
                            for e in extra {
                                tx.add(crate::doc::with_view(e, nid));
                            }
                            Ok(())
                        })?;
                    }
                    Ok(nid)
                })
            }
            DuplicateMode::Dependent => {
                let primary = self.annotation_view(id);
                let p = self.view(primary).cloned().ok_or("not a view")?;
                // elevations and sections draw their crop where they are worked out, so they wait for their own pass
                if !p.view_kind.is_plan() {
                    return Err("Only plan views can have dependent views so far.".into());
                }
                let mut n = 1;
                let name = loop {
                    let c = format!("{} - Dependent {n}", p.name);
                    if !self.view_name_taken(&c, p.view_kind, None) {
                        break c;
                    }
                    n += 1;
                };
                // the source's crop (a dependent's own, when duplicating one), turned on and shown
                let mut crop = self.view(id).map(|v| v.crop.clone()).unwrap_or_default();
                crop.enabled = true;
                crop.region_visible = true;
                let v = View { name, parent: Some(primary), crop, title_on_sheet: String::new(), ..p };
                self.transact("Duplicate as Dependent", |tx| Ok(tx.add(Element::View(v))))
            }
        }
    }

    /// Convert to Independent: the dependent takes copies of its primary's settings and annotations.
    pub fn convert_to_independent(&mut self, id: Id) -> Result<(), String> {
        let primary = self.primary_of(id).ok_or("The view is not a dependent view.")?;
        let p = self.view(primary).cloned().ok_or("not a view")?;
        let mut v = self.view(id).cloned().ok_or("not a view")?;
        v.parent = None;
        v.settings = p.settings.clone();
        v.template = p.template;
        v.phase = p.phase;
        v.underlay = p.underlay.clone();
        v.element_overrides = p.element_overrides.clone();
        v.hidden_elements = p.hidden_elements.clone();
        let extra = self.detail_copies(primary, primary);
        self.transact("Convert to Independent", |tx| {
            tx.update(id, Element::View(v))?;
            for e in extra {
                tx.add(crate::doc::with_view(e, id));
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Point;

    #[test]
    fn a_dependent_shares_its_primarys_settings_and_keeps_its_own_crop() {
        let mut d = Document::new_project();
        let plan = d.views().into_iter().find(|(_, v)| v.view_kind == crate::view::ViewKind::FloorPlan).map(|(id, _)| id).unwrap();
        let name = d.view(plan).unwrap().name.clone();
        let dep = d.duplicate_view_as(plan, DuplicateMode::Dependent).unwrap();
        assert_eq!(d.view(dep).unwrap().name, format!("{name} - Dependent 1"));
        assert_eq!(d.primary_of(dep), Some(plan));
        assert_eq!(d.dependents_of(plan), vec![dep]);
        // a dependent of a dependent hangs off the primary
        let dep2 = d.duplicate_view_as(dep, DuplicateMode::Dependent).unwrap();
        assert_eq!(d.primary_of(dep2), Some(plan));
        // its crop is its own; its scale goes to the primary and shows in every dependent
        d.patch_view(dep, &serde_json::json!({ "crop": { "region": [[0.0, 0.0], [5000.0, 5000.0]] }, "settings": { "scale": 50 } })).unwrap();
        assert_eq!(d.view(plan).unwrap().settings.scale, 50);
        assert_eq!(d.effective_settings(dep2).unwrap().scale, 50);
        assert!(d.view(dep).unwrap().crop.region.is_some() && d.view(plan).unwrap().crop.region.is_none());
        d.undo().unwrap();
        assert_ne!(d.view(plan).unwrap().settings.scale, 50, "one undo step");
        // annotations of the primary are what a dependent shows; converting copies them
        let ty = d.text_note_types()[0].0;
        use crate::annotation::{HAlign, VAlign};
        use crate::detail::TextNote;
        let note = d.add_text_note(TextNote { view: plan, at: Point::new(1000.0, 1000.0), text: "Hello".into(), text_type: ty, halign: HAlign::Left, valign: VAlign::Top, width_mm: 0.0, leaders: vec![], left_attach: VAlign::Top, right_attach: VAlign::Bottom, keep_readable: true, pinned: false, rotation_deg: 0.0 }).unwrap();
        assert_eq!(d.annotation_view(dep), plan);
        d.convert_to_independent(dep).unwrap();
        assert_eq!(d.primary_of(dep), None);
        assert_eq!(d.text_notes(dep).len(), 1);
        assert!(d.text_notes(plan).iter().any(|(id, _)| *id == note));
        // with detailing copies the notes; deleting the primary takes its dependents
        let det = d.duplicate_view_as(plan, DuplicateMode::WithDetailing).unwrap();
        assert_eq!(d.text_notes(det).len(), 1);
        d.delete_items(&[plan]).unwrap();
        assert!(d.view(dep2).is_none());
        assert!(d.view(dep).is_some(), "an independent view stays");
    }
}
