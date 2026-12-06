use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{Workspace, model::Family, storage};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TreeEntry {
    pub id: u64,
    pub name: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Index {
    trees: Vec<TreeEntry>,
    selected: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    selected_builtin: Option<BuiltinTree>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum BuiltinTree {
    Sample,
    Personal,
}

#[derive(Clone)]
pub struct Library {
    index: Index,
    root: PathBuf,
}

impl Library {
    pub fn open(personal: &Path) -> io::Result<Self> {
        let root = personal.with_extension("library");
        let index_path = root.join("index.json");
        #[cfg(windows)]
        if index_path.try_exists()? {
            let _lock = storage::lock(&root.join("index.lock"))?;
            storage::protect_existing(&index_path)?;
        }
        let index: Index = storage::read_or_default(&index_path)?;
        let mut ids = HashSet::new();
        if index
            .trees
            .iter()
            .any(|entry| entry.id == 0 || !ids.insert(entry.id) || entry.name.trim().is_empty())
            || index.selected.is_some_and(|id| !ids.contains(&id))
        {
            return Err(io::Error::other(
                "The tree library index contains invalid entries.",
            ));
        }
        let library = Self { index, root };
        for entry in library.entries() {
            storage::protect_tree(&library.tree_path(entry.id))?;
        }
        Ok(library)
    }

    pub fn entries(&self) -> &[TreeEntry] {
        &self.index.trees
    }

    pub fn active(&self) -> Option<Workspace> {
        self.index.selected.map(Workspace::Named).or_else(|| {
            self.index.selected_builtin.map(|tree| match tree {
                BuiltinTree::Sample => Workspace::Sample,
                BuiltinTree::Personal => Workspace::Personal,
            })
        })
    }

    pub fn get(&self, id: u64) -> Option<&TreeEntry> {
        self.entries().iter().find(|entry| entry.id == id)
    }

    pub fn load(&self, id: u64) -> io::Result<Family> {
        if self.get(id).is_none() {
            return Err(io::Error::other("This tree is missing from the library."));
        }
        let family: Family = storage::read_json(&self.tree_path(id))?;
        family.validate().map_err(io::Error::other)?;
        Ok(family)
    }

    #[cfg(test)]
    pub fn save(&self, id: u64, expected: &Family, family: &Family) -> io::Result<Option<String>> {
        storage::save_if_unchanged(expected, family, &self.saved_tree_path(id)?)
    }

    pub(crate) fn saved_tree_path(&self, id: u64) -> io::Result<PathBuf> {
        self.get(id)
            .map(|_| self.tree_path(id))
            .ok_or_else(|| io::Error::other("This tree is missing from the library."))
    }

    #[cfg(test)]
    pub fn add(&mut self, name: String, family: &Family) -> io::Result<u64> {
        self.add_when(name, family, || Ok(()))
    }

    pub(crate) fn add_when(
        &mut self,
        name: String,
        family: &Family,
        before_commit: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<u64> {
        if name.trim().is_empty() {
            return Err(io::Error::other("Enter a name for the tree."));
        }
        family.validate().map_err(io::Error::other)?;
        let _lock = storage::lock(&self.root.join("index.lock"))?;
        self.index = storage::read_or_default(&self.root.join("index.json"))?;
        let mut id = self
            .index
            .trees
            .iter()
            .map(|tree| tree.id)
            .max()
            .unwrap_or(0);
        // A previous interrupted write may have reserved an orphaned file.
        let path = loop {
            id = id
                .checked_add(1)
                .ok_or_else(|| io::Error::other("The library has no available tree IDs."))?;
            let path = self.tree_path(id);
            if !path.try_exists()? {
                break path;
            }
        };
        let mut index = self.index.clone();
        index.trees.push(TreeEntry { id, name });
        index.selected = Some(id);
        index.selected_builtin = None;
        storage::save_local_json_when(family, &path, false, before_commit)?;
        if let Err(error) = storage::save_local_json(&index, &self.root.join("index.json"), true) {
            let _ = fs::remove_file(path);
            return Err(error);
        }
        self.index = index;
        Ok(id)
    }

    pub fn set_active(&mut self, active: Workspace) -> io::Result<()> {
        let _lock = storage::lock(&self.root.join("index.lock"))?;
        self.index = storage::read_or_default(&self.root.join("index.json"))?;
        if self.active() == Some(active) {
            return Ok(());
        }
        if matches!(active, Workspace::Named(id) if self.get(id).is_none()) {
            return Err(io::Error::other("This tree is missing from the library."));
        }
        let mut index = self.index.clone();
        (index.selected, index.selected_builtin) = match active {
            Workspace::Named(id) => (Some(id), None),
            Workspace::Sample => (None, Some(BuiltinTree::Sample)),
            Workspace::Personal => (None, Some(BuiltinTree::Personal)),
        };
        storage::save_local_json(&index, &self.root.join("index.json"), true)?;
        self.index = index;
        Ok(())
    }

    pub(crate) fn tree_path(&self, id: u64) -> PathBuf {
        self.root.join(format!("tree-{id}.json"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_trees_are_isolated_from_each_other_and_the_personal_file() {
        let directory = tempfile::tempdir().unwrap();
        let personal = directory.path().join("tree.json");
        storage::save_json(&Family::sample(), &personal, true).unwrap();
        let mut library = Library::open(&personal).unwrap();
        let one = library
            .add("Imported tree".into(), &Family::sample())
            .unwrap();
        let two = library
            .add("Empty tree".into(), &Family::default())
            .unwrap();
        assert_ne!(one, two);
        let mut library = Library::open(&personal).unwrap();
        assert!(library.active() == Some(Workspace::Named(two)));
        assert!(library.load(two).unwrap().people.is_empty());
        library
            .save(one, &library.load(one).unwrap(), &Family::default())
            .unwrap();
        assert_eq!(Family::load(&personal).unwrap().people.len(), 8);
        library.set_active(Workspace::Sample).unwrap();
        assert!(Library::open(&personal).unwrap().active() == Some(Workspace::Sample));
        library.set_active(Workspace::Named(one)).unwrap();
        assert!(Library::open(&personal).unwrap().active() == Some(Workspace::Named(one)));
    }
}
