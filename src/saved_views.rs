use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    lineage::Lineage, model::PersonId, profile::ProfileTab, relationship_trace::TraceRequest,
    storage, tags::TagFilter,
};

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewScope {
    FullTree,
    Lineage(Lineage),
    FamilyGroup(PersonId),
    Relationship {
        request: TraceRequest,
        show_context: bool,
    },
}

impl ViewScope {
    pub fn label(self) -> String {
        match self {
            Self::FullTree => "Full tree".into(),
            Self::Lineage(lineage) => format!(
                "{} · up to {} generations",
                lineage.direction.label(),
                lineage.depth.saturating_add(1)
            ),
            Self::FamilyGroup(_) => "Family group".into(),
            Self::Relationship { .. } => "Relationship path".into(),
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct CameraAnchor {
    pub person: PersonId,
    pub offset: [f32; 2],
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct SavedCamera {
    pub pan: [f32; 2],
    pub zoom: Option<f32>,
    pub overview: Option<bool>,
    pub anchor: Option<CameraAnchor>,
}

impl SavedCamera {
    fn valid(self) -> bool {
        self.pan.iter().all(|coordinate| coordinate.is_finite())
            && self
                .zoom
                .is_none_or(|zoom| zoom.is_finite() && zoom > 0. && zoom <= 3.)
            && self.anchor.is_none_or(|anchor| {
                anchor.person != 0 && anchor.offset.iter().all(|value| value.is_finite())
            })
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct CanvasSnapshot {
    pub scope: ViewScope,
    pub camera: SavedCamera,
    pub focused_person: Option<PersonId>,
    #[serde(default, skip_serializing_if = "TagFilter::is_empty")]
    pub tag_filter: TagFilter,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag_cursor: Option<PersonId>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct LastCanvas {
    pub snapshot: CanvasSnapshot,
    pub full_tree_camera: Option<SavedCamera>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<LastPage>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LastPage {
    Profile { person: PersonId, tab: ProfileTab },
    Pedigree(PersonId),
    Review,
}

pub fn load_last_canvas(tree: &Path) -> io::Result<Option<LastCanvas>> {
    let view: Option<LastCanvas> = storage::read_or_default(&tree.with_extension("resume.json"))?;
    if view.as_ref().is_some_and(|view| {
        !view.snapshot.camera.valid() || view.full_tree_camera.is_some_and(|camera| !camera.valid())
    }) {
        return Err(io::Error::other("The last canvas position is invalid."));
    }
    Ok(view)
}

pub fn save_last_canvas(tree: &Path, view: &LastCanvas) -> io::Result<()> {
    let path = tree.with_extension("resume.json");
    let _lock = storage::lock(&path.with_extension("lock"))?;
    storage::save_local_json(view, &path, true)
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SavedView {
    pub id: u64,
    pub name: String,
    pub snapshot: CanvasSnapshot,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedCatalog {
    serial: u64,
    pub views: Vec<SavedView>,
}

impl SavedCatalog {
    pub fn save_view(&mut self, name: &str, snapshot: CanvasSnapshot) -> Result<(), &'static str> {
        let name = self.checked_name(name, None)?;
        if !snapshot.camera.valid() {
            return Err("The current camera position could not be saved.");
        }
        self.serial = self
            .serial
            .checked_add(1)
            .ok_or("The saved views have run out of IDs.")?;
        self.views.push(SavedView {
            id: self.serial,
            name,
            snapshot,
        });
        Ok(())
    }

    pub fn rename(&mut self, id: u64, name: &str) -> Result<(), &'static str> {
        let name = self.checked_name(name, Some(id))?;
        let view = self
            .views
            .iter_mut()
            .find(|view| view.id == id)
            .ok_or("This saved view is no longer available.")?;
        view.name = name;
        Ok(())
    }

    pub fn remove(&mut self, id: u64) -> Result<(), &'static str> {
        let position = self
            .views
            .iter()
            .position(|view| view.id == id)
            .ok_or("This saved view is no longer available.")?;
        self.views.remove(position);
        Ok(())
    }

    fn checked_name(&self, name: &str, except: Option<u64>) -> Result<String, &'static str> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Enter a name for this view.");
        }
        if self
            .views
            .iter()
            .any(|view| Some(view.id) != except && view.name.to_lowercase() == name.to_lowercase())
        {
            return Err("A saved view already has that name.");
        }
        Ok(name.to_owned())
    }

    fn validate(&self) -> io::Result<()> {
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        if self.views.iter().any(|view| {
            view.id == 0
                || view.id > self.serial
                || !ids.insert(view.id)
                || view.name.trim().is_empty()
                || !names.insert(view.name.to_lowercase())
                || !view.snapshot.camera.valid()
        }) {
            return Err(io::Error::other(
                "The saved views file contains invalid entries.",
            ));
        }
        Ok(())
    }
}

pub fn catalog_path(tree: &Path) -> PathBuf {
    tree.with_extension("views.json")
}

pub fn load(tree: &Path) -> io::Result<SavedCatalog> {
    let catalog: SavedCatalog = storage::read_or_default(&catalog_path(tree))?;
    catalog.validate()?;
    Ok(catalog)
}

pub fn change(
    tree: &Path,
    edit: impl FnOnce(&mut SavedCatalog) -> Result<(), &'static str>,
) -> io::Result<SavedCatalog> {
    let path = catalog_path(tree);
    let _lock = storage::lock(&path.with_extension("lock"))?;
    let mut catalog = load(tree)?;
    edit(&mut catalog).map_err(io::Error::other)?;
    storage::save_local_json(&catalog, &path, true)?;
    Ok(catalog)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_views_are_scoped_to_the_tree_and_edits_read_the_latest_catalog() {
        let directory = tempfile::tempdir().unwrap();
        let personal = directory.path().join("tree.json");
        let another = directory.path().join("another.json");
        let snapshot = CanvasSnapshot {
            scope: ViewScope::FamilyGroup(4),
            camera: SavedCamera {
                pan: [32., -150.],
                zoom: Some(0.82),
                overview: Some(true),
                anchor: Some(CameraAnchor {
                    person: 4,
                    offset: [11., 23.],
                }),
            },
            focused_person: Some(4),
            tag_filter: TagFilter {
                keys: std::collections::BTreeSet::from(["census checked".into()]),
                rule: crate::tags::TagMatch::All,
            },
            tag_cursor: Some(4),
        };
        let first = change(&personal, |catalog| {
            catalog.save_view("Iris's family", snapshot.clone())
        })
        .unwrap();
        let first_id = first.views[0].id;
        change(&personal, |catalog| {
            catalog.save_view("Other branch", snapshot.clone())
        })
        .unwrap();
        assert!(
            change(&personal, |catalog| catalog
                .rename(first_id, "Other branch"))
            .is_err()
        );
        change(&personal, |catalog| {
            catalog.rename(first_id, "Iris and relatives")
        })
        .unwrap();
        let restored = load(&personal).unwrap();
        assert_eq!(restored.views[0].name, "Iris and relatives");
        assert!(matches!(
            restored.views[0].snapshot.scope,
            ViewScope::FamilyGroup(4)
        ));
        assert_eq!(
            restored.views[0].snapshot.camera.anchor.unwrap().offset,
            [11., 23.]
        );
        assert_eq!(restored.views.len(), 2);
        assert!(restored.views[0].snapshot.tag_filter == snapshot.tag_filter);
        assert_eq!(restored.views[0].snapshot.tag_cursor, Some(4));
        assert!(load(&another).unwrap().views.is_empty());
        assert!(load_last_canvas(&personal).unwrap().is_none());
        let last = LastCanvas {
            snapshot: snapshot.clone(),
            page: None,
            full_tree_camera: Some(SavedCamera {
                pan: [19., 48.],
                zoom: Some(0.75),
                overview: None,
                anchor: None,
            }),
        };
        save_last_canvas(&personal, &last).unwrap();
        assert!(load_last_canvas(&another).unwrap().is_none());
        assert_eq!(
            load_last_canvas(&personal)
                .unwrap()
                .unwrap()
                .full_tree_camera
                .unwrap()
                .pan,
            [19., 48.]
        );
        assert_eq!(load(&personal).unwrap().views.len(), 2);
        let mut invalid = last.clone();
        invalid.snapshot.camera.zoom = Some(8.);
        save_last_canvas(&personal, &invalid).unwrap();
        assert!(load_last_canvas(&personal).is_err());
        assert_eq!(load(&personal).unwrap().views.len(), 2);
        change(&personal, |catalog| catalog.remove(first_id)).unwrap();
        let saved = change(&personal, |catalog| {
            catalog.save_view("Back to Iris", snapshot)
        })
        .unwrap();
        assert_eq!(
            saved.views.iter().map(|view| view.id).collect::<Vec<_>>(),
            [2, 3]
        );
        assert!(!personal.exists());
    }
}
