use std::{
    io,
    path::{Path, PathBuf},
};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    model::Family,
    portable_backup::{BackupKey, EXTENSION, PortableBackup},
    storage,
};

const RETRY_SECONDS: i64 = 5 * 60;

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Frequency {
    Daily,
    #[default]
    Weekly,
    Every30Days,
}

impl Frequency {
    pub fn label(self) -> &'static str {
        match self {
            Self::Daily => "Daily",
            Self::Weekly => "Weekly",
            Self::Every30Days => "Every 30 days",
        }
    }

    fn seconds(self) -> i64 {
        86_400
            * match self {
                Self::Daily => 1,
                Self::Weekly => 7,
                Self::Every30Days => 30,
            }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct BackupTree {
    pub path: PathBuf,
    pub name: String,
    pub sample: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct BackupSchedule {
    pub tree: BackupTree,
    pub folder: PathBuf,
    pub frequency: Frequency,
    pub enabled: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct BackupStatus {
    pub schedule: BackupSchedule,
    pub last_saved: Option<i64>,
    pub failure: Option<BackupFailure>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct BackupFailure {
    at: i64,
    pub message: String,
}

impl BackupStatus {
    fn due(&self, now: i64) -> bool {
        self.schedule.enabled
            && self
                .last_saved
                .is_none_or(|last| now >= last.saturating_add(self.schedule.frequency.seconds()))
            && self
                .failure
                .as_ref()
                .is_none_or(|failure| now >= failure.at.saturating_add(RETRY_SECONDS))
    }
}

#[derive(Serialize, Deserialize)]
struct StoredSchedule {
    status: BackupStatus,
    key: BackupKey,
}

pub(crate) fn schedule_path(data_file: &Path) -> PathBuf {
    data_file.with_extension("automatic-backup.json")
}

fn load(path: &Path) -> io::Result<Option<StoredSchedule>> {
    match storage::read_encrypted_json(path) {
        Ok(schedule) => Ok(Some(schedule)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub(crate) fn read_status(path: &Path) -> io::Result<Option<BackupStatus>> {
    if !cfg!(windows) {
        return Ok(None);
    }
    Ok(load(path)?.map(|stored| stored.status))
}

pub(crate) fn configure(
    path: &Path,
    schedule: BackupSchedule,
    password: Option<&[u8]>,
) -> io::Result<()> {
    if !cfg!(windows) {
        return Err(io::Error::other(
            "Automatic backups require Windows account protection.",
        ));
    }
    if schedule.enabled && !schedule.folder.is_dir() {
        return Err(io::Error::other(
            "Choose a backup folder that is available.",
        ));
    }
    let new_key = password.map(BackupKey::new).transpose()?;
    let _lock = storage::lock(&path.with_extension("lock"))?;
    let previous = load(path)?;
    let last_saved = previous
        .as_ref()
        .filter(|stored| {
            stored.status.schedule.tree.path == schedule.tree.path
                && stored.status.schedule.folder == schedule.folder
                && new_key.is_none()
        })
        .and_then(|stored| stored.status.last_saved);
    let key = match (new_key, previous) {
        (Some(key), _) => key,
        (None, Some(previous)) if previous.status.schedule.tree.path == schedule.tree.path => {
            previous.key
        }
        _ => return Err(io::Error::other("Enter a backup password for this tree.")),
    };
    let status = BackupStatus {
        schedule,
        last_saved,
        failure: None,
    };
    storage::save_local_json(&StoredSchedule { status, key }, path, true)
}

pub(crate) fn run_due(path: &Path, now: DateTime<Utc>) -> io::Result<Option<BackupStatus>> {
    if !cfg!(windows) {
        return Ok(None);
    }
    let Some(stored) = load(path)? else {
        return Ok(None);
    };
    if !stored.status.due(now.timestamp()) {
        return Ok(Some(stored.status));
    }
    // Recheck under the same lock used by Settings and other Geyn instances.
    let _lock = storage::lock(&path.with_extension("lock"))?;
    let Some(mut stored) = load(path)? else {
        return Ok(None);
    };
    if stored.status.due(now.timestamp()) {
        match write_backup(&stored, now) {
            Ok(()) => {
                stored.status.last_saved = Some(now.timestamp());
                stored.status.failure = None;
            }
            Err(error) => {
                stored.status.failure = Some(BackupFailure {
                    at: now.timestamp(),
                    message: error.to_string(),
                });
            }
        }
        storage::save_local_json(&stored, path, true)?;
    }
    Ok(Some(stored.status))
}

fn write_backup(stored: &StoredSchedule, now: DateTime<Utc>) -> io::Result<()> {
    let schedule = &stored.status.schedule;
    if !schedule.folder.is_dir() {
        return Err(io::Error::other("The backup folder is unavailable."));
    }
    let family: Family = match storage::read_json(&schedule.tree.path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound && schedule.tree.sample => {
            Family::sample()
        }
        result => result?,
    };
    family.validate().map_err(io::Error::other)?;
    let backup = PortableBackup {
        name: schedule.tree.name.clone(),
        family,
    };
    let mut suffix = [0; 8];
    getrandom::fill(&mut suffix).map_err(|error| io::Error::other(error.to_string()))?;
    let filename = format!(
        "Geyn backup - {} UTC - {:016x}.{EXTENSION}",
        now.format("%Y-%m-%d %H%M%S"),
        u64::from_be_bytes(suffix),
    );
    backup.write_with_key(&schedule.folder.join(filename), &stored.key)
}

#[cfg(all(test, windows))]
mod tests {
    use std::{fs, thread};

    use chrono::TimeDelta;

    use super::*;

    #[test]
    fn schedule_is_protected_and_due_backups_are_portable_and_keep_older_copies() {
        let directory = tempfile::tempdir().unwrap();
        let path = schedule_path(&directory.path().join("tree.json"));
        let folder = directory.path().join("backups");
        fs::create_dir(&folder).unwrap();
        let tree_path = directory.path().join("selected-tree.json");
        let family = Family::sample();
        storage::save_local_json(&family, &tree_path, false).unwrap();
        let password = b"Portable test passphrase for automatic backups";
        let mut schedule = BackupSchedule {
            tree: BackupTree {
                path: tree_path.clone(),
                name: "Selected tree".into(),
                sample: false,
            },
            folder: folder.clone(),
            frequency: Frequency::Daily,
            enabled: true,
        };
        configure(&path, schedule.clone(), Some(password)).unwrap();
        assert!(crate::encryption::is_encrypted(&fs::read(&path).unwrap()));

        let now = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        let first = run_due(&path, now).unwrap().unwrap();
        assert_eq!(first.last_saved, Some(now.timestamp()));
        assert_eq!(first.schedule.tree.path, tree_path);
        let file = fs::read_dir(&folder)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let restored = PortableBackup::read(&file, password).unwrap();
        assert_eq!(restored.name, "Selected tree");
        assert_eq!(restored.family, family);
        let original_file = fs::read(&file).unwrap();

        let mut updated = family;
        updated.people[0].name.push_str(" Updated");
        storage::save_local_json(&updated, &tree_path, true).unwrap();
        let due = now + TimeDelta::days(1);
        let not_due = run_due(&path, due - TimeDelta::seconds(1))
            .unwrap()
            .unwrap();
        assert_eq!(not_due.last_saved, Some(now.timestamp()));

        let disconnected = directory.path().join("disconnected");
        fs::rename(&folder, &disconnected).unwrap();
        assert!(run_due(&path, due).unwrap().unwrap().failure.is_some());
        assert!(!folder.exists());
        fs::rename(&disconnected, &folder).unwrap();
        let retried = due + TimeDelta::seconds(RETRY_SECONDS);
        assert!(
            run_due(&path, retried - TimeDelta::seconds(1))
                .unwrap()
                .unwrap()
                .failure
                .is_some()
        );
        thread::scope(|scope| {
            let first_worker = scope.spawn(|| run_due(&path, retried).unwrap().unwrap());
            let second_worker = scope.spawn(|| run_due(&path, retried).unwrap().unwrap());
            for worker in [first_worker, second_worker] {
                let result = worker.join().unwrap();
                assert!(result.failure.is_none());
                assert_eq!(result.last_saved, Some(retried.timestamp()));
            }
        });
        let files = fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect::<Vec<_>>();
        assert_eq!(files.len(), 2);
        let latest = files.iter().find(|candidate| **candidate != file).unwrap();
        assert_eq!(
            PortableBackup::read(latest, password).unwrap().family,
            updated
        );
        assert_eq!(fs::read(file).unwrap(), original_file);

        schedule.enabled = false;
        configure(&path, schedule, None).unwrap();
        let paused = run_due(&path, now + TimeDelta::days(60)).unwrap().unwrap();
        assert!(!paused.schedule.enabled);
        assert_eq!(paused.last_saved, Some(retried.timestamp()));
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
    }

    #[test]
    fn cadence_changes_apply_to_the_last_success() {
        let mut status = BackupStatus {
            schedule: BackupSchedule {
                tree: BackupTree {
                    path: "tree.json".into(),
                    name: "Tree".into(),
                    sample: false,
                },
                folder: "backups".into(),
                frequency: Frequency::default(),
                enabled: true,
            },
            last_saved: Some(1_000),
            failure: None,
        };
        for (frequency, days) in [
            (Frequency::Daily, 1),
            (Frequency::Weekly, 7),
            (Frequency::Every30Days, 30),
        ] {
            status.schedule.frequency = frequency;
            let deadline = 1_000 + days * 86_400;
            assert!(!status.due(deadline - 1));
            assert!(status.due(deadline));
        }
    }
}
