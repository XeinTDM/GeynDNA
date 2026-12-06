use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{model::Family, storage};

const KEEP: usize = 8;
const BYTE_BUDGET: u64 = 256 * 1024 * 1024;

#[derive(Clone)]
pub struct RecoveryPoint {
    pub sequence: u64,
    pub captured: u64,
    bytes: u64,
    path: PathBuf,
}

impl RecoveryPoint {
    pub fn load(&self) -> io::Result<Family> {
        let family: Family = storage::read_json(&self.path)?;
        family
            .validate()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        Ok(family)
    }
}

fn history_path(tree: &Path) -> PathBuf {
    let mut name = OsString::from(tree.file_name().unwrap_or_default());
    name.push(".history");
    tree.with_file_name(name)
}

fn parse_recovery_name(filename: &str) -> Option<(u64, u64)> {
    let name = filename.strip_prefix("point-")?.strip_suffix(".json")?;
    let (sequence, captured) = name.split_once('-')?;
    if sequence.len() != 20
        || !sequence.bytes().all(|byte| byte.is_ascii_digit())
        || captured.is_empty()
        || !captured.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let id = sequence.parse::<u64>().ok()?;
    let captured_seconds = captured.parse::<u64>().ok()?;
    (id != 0 && captured_seconds.to_string() == captured).then_some((id, captured_seconds))
}

pub fn list(tree: &Path) -> io::Result<Vec<RecoveryPoint>> {
    let directory = history_path(tree);
    match fs::symlink_metadata(&directory) {
        Ok(metadata) if metadata.file_type().is_dir() => {}
        Ok(_) => return Err(io::Error::other("The recovery path is not a directory.")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    }
    let entries = fs::read_dir(directory)?;
    let mut points = Vec::new();
    for entry in entries {
        let entry = entry?;
        let filename = entry.file_name();
        let Some((sequence, captured)) = filename.to_str().and_then(parse_recovery_name) else {
            continue;
        };
        if !entry.file_type()?.is_file() {
            continue;
        }
        let bytes = entry.metadata()?.len();
        points.push(RecoveryPoint {
            sequence,
            captured,
            bytes,
            path: entry.path(),
        });
    }
    points.sort_unstable_by_key(|point| std::cmp::Reverse(point.sequence));
    Ok(points)
}

/// Called while the tree's save lock is held.
pub fn capture(tree: &Path, previous: &[u8]) -> io::Result<RecoveryPoint> {
    let latest = list(tree)?;
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let captured = timestamp.as_secs();
    let last = latest.first().map_or(0, |point| point.sequence);
    let sequence = last
        .checked_add(1)
        .ok_or_else(|| io::Error::other("Recovery history is out of IDs."))?
        .max(u64::try_from(timestamp.as_micros()).unwrap_or_default());
    let path = history_path(tree).join(format!("point-{sequence:020}-{captured}.json"));
    storage::write_local_bytes(previous, &path, false)?;
    Ok(RecoveryPoint {
        sequence,
        captured,
        bytes: previous.len() as u64,
        path,
    })
}

#[cfg(windows)]
pub fn protect_existing(tree: &Path) -> io::Result<()> {
    for point in list(tree)? {
        storage::protect_existing(&point.path)?;
    }
    Ok(())
}

pub fn discard(point: RecoveryPoint) -> io::Result<()> {
    fs::remove_file(point.path)
}

/// Pruning never addresses paths other than regular files with our recovery-point filenames.
pub fn prune(tree: &Path) -> io::Result<()> {
    let points = list(tree)?;
    prune_points(points, KEEP, BYTE_BUDGET)
}

fn prune_points(points: Vec<RecoveryPoint>, keep: usize, budget: u64) -> io::Result<()> {
    let mut usage = 0u64;
    let mut reached_limit = false;
    let mut failure = None;
    for (index, point) in points.into_iter().enumerate() {
        usage = usage.saturating_add(point.bytes);
        // Keep the latest version even when this tree alone is over budget.
        reached_limit |= index > 0 && (index >= keep || usage > budget);
        if reached_limit
            && let Err(error) = discard(point)
            && error.kind() != io::ErrorKind::NotFound
            && failure.is_none()
        {
            failure = Some(error);
        }
    }
    failure.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::{KEEP, history_path, list, prune_points};
    use crate::{library::Library, model::Family, research::ResearchTask, storage};

    #[test]
    fn recovery_copy_keeps_photos_and_research_in_a_separate_tree() {
        let directory = tempfile::tempdir().unwrap();
        let personal = directory.path().join("tree.json");
        let mut library = Library::open(&personal).unwrap();
        let mut before = Family::sample();
        before.people[0]
            .save_research_task(ResearchTask {
                question: "Find the baptism register".into(),
                notes: "Checked the archived index.".into(),
                ..ResearchTask::default()
            })
            .unwrap();
        let live_id = library.add("Family".into(), &before).unwrap();
        let mut after = before.clone();
        after.people[0].name.push_str(" II");
        after.people[0].profile.research.clear();
        library.save(live_id, &before, &after).unwrap();

        let points = list(&library.tree_path(live_id)).unwrap();
        assert_eq!(points.len(), 1);
        let recovered = points[0].load().unwrap();
        assert_eq!(recovered, before);
        assert!(recovered.people[0].portrait.is_some());
        assert_eq!(recovered.people[0].profile.research.len(), 1);

        let copy = library.add("Recovered family".into(), &recovered).unwrap();
        assert_ne!(copy, live_id);
        assert_eq!(library.load(live_id).unwrap(), after);
        assert_eq!(library.load(copy).unwrap(), before);
        assert!(list(&library.tree_path(copy)).unwrap().is_empty());
        assert!(!personal.exists());
    }

    #[test]
    fn prunes_owned_recovery_files_by_count_and_bytes_and_skips_stale_edits() {
        let directory = tempfile::tempdir().unwrap();
        let tree = directory.path().join("tree.json");
        storage::save_json(&0u64, &tree, false).unwrap();
        for revision in 0..(KEEP as u64 + 3) {
            assert!(
                storage::save_if_unchanged(&revision, &(revision + 1), &tree)
                    .unwrap()
                    .is_none()
            );
        }
        let unrelated = history_path(&tree).join("archive-notes.txt");
        std::fs::write(&unrelated, "Separate notes").unwrap();
        let points = list(&tree).unwrap();
        assert_eq!(points.len(), KEEP);
        assert_eq!(
            storage::read_json::<u64>(&points[0].path).unwrap(),
            KEEP as u64 + 2
        );
        assert!(storage::save_if_unchanged(&0u64, &100u64, &tree).is_err());
        assert_eq!(list(&tree).unwrap()[0].sequence, points[0].sequence);
        assert_eq!(storage::read_json::<u64>(&tree).unwrap(), KEEP as u64 + 3);

        prune_points(points, KEEP, 0).unwrap();
        assert_eq!(list(&tree).unwrap().len(), 1);
        assert_eq!(
            std::fs::read_to_string(unrelated).unwrap(),
            "Separate notes"
        );
    }

    #[test]
    fn unavailable_history_reports_a_notice_and_preserves_a_successful_save() {
        let directory = tempfile::tempdir().unwrap();
        let tree = directory.path().join("tree.json");
        storage::save_json(&"first".to_owned(), &tree, false).unwrap();
        std::fs::write(history_path(&tree), "Unrelated local file").unwrap();
        let notice = storage::save_if_unchanged(&"first".to_owned(), &"second".to_owned(), &tree)
            .unwrap()
            .unwrap();
        assert!(notice.contains("Could not create a recovery point"));
        assert_eq!(storage::read_json::<String>(&tree).unwrap(), "second");
        assert_eq!(
            std::fs::read_to_string(history_path(&tree)).unwrap(),
            "Unrelated local file"
        );
    }
}
