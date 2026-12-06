use std::{
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::Path,
};

use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::{encryption, history};

pub fn read_json<T: DeserializeOwned>(path: &Path) -> io::Result<T> {
    decode_json(Zeroizing::new(fs::read(path)?))
}

pub fn read_encrypted_json<T: DeserializeOwned>(path: &Path) -> io::Result<T> {
    let bytes = Zeroizing::new(fs::read(path)?);
    if !encryption::is_encrypted(&bytes) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "The backup schedule is missing local encryption.",
        ));
    }
    decode_json(bytes)
}

fn decode_json<T: DeserializeOwned>(bytes: Zeroizing<Vec<u8>>) -> io::Result<T> {
    let bytes = if encryption::is_encrypted(&bytes) {
        encryption::decrypt(bytes)?
    } else {
        bytes
    };
    Ok(serde_json::from_slice(&bytes)?)
}

pub fn read_or_default<T: DeserializeOwned + Default>(path: &Path) -> io::Result<T> {
    match read_json(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        result => result,
    }
}

#[cfg(test)]
pub fn save_json<T: Serialize>(value: &T, path: &Path, replace: bool) -> io::Result<()> {
    write_atomic(path, replace, |file| write_pretty_json(value, file))
}

pub(crate) fn write_pretty_json<T: Serialize>(value: &T, file: &mut File) -> io::Result<()> {
    #[cfg(test)]
    crate::large_tree_benchmark::stage("JSON export: open output");
    let mut buffer = BufWriter::with_capacity(64 * 1024, file);
    serde_json::to_writer_pretty(&mut buffer, value)?;
    buffer.flush()?;
    #[cfg(test)]
    crate::large_tree_benchmark::stage("JSON export: serialize and write");
    Ok(())
}

pub fn save_local_json<T: Serialize>(value: &T, path: &Path, replace: bool) -> io::Result<()> {
    save_local_json_when(value, path, replace, || Ok(()))
}

pub(crate) fn save_local_json_when<T: Serialize>(
    value: &T,
    path: &Path,
    replace: bool,
    before_commit: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let bytes = Zeroizing::new(serde_json::to_vec(value)?);
    write_local_bytes_when(&bytes, path, replace, before_commit)
}

pub fn write_local_bytes(bytes: &[u8], path: &Path, replace: bool) -> io::Result<()> {
    write_local_bytes_when(bytes, path, replace, || Ok(()))
}

fn write_local_bytes_when(
    bytes: &[u8],
    path: &Path,
    replace: bool,
    before_commit: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    write_atomic_when(
        path,
        replace,
        |file| write_local_payload(bytes, file),
        before_commit,
    )
}

fn write_local_payload(bytes: &[u8], output: &mut impl Write) -> io::Result<()> {
    #[cfg(windows)]
    if !encryption::is_encrypted(bytes) {
        return encryption::encrypt(bytes, output);
    }
    output.write_all(bytes)
}

/// Fingerprint of the last file written for the active in-memory tree.
#[derive(Clone, Copy, Default)]
pub(crate) struct SaveRevision(Option<[u8; 32]>);

struct RevisionWriter<W> {
    output: W,
    digest: Sha256,
}

impl<W: Write> Write for RevisionWriter<W> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let written = self.output.write(buffer)?;
        self.digest.update(&buffer[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

#[cfg(windows)]
pub fn protect_existing(path: &Path) -> io::Result<()> {
    use std::io::{Read, Seek};

    let mut file = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_file() => File::open(path)?,
        Ok(_) => {
            return Err(io::Error::other(
                "A local data file must be a regular file.",
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let mut prefix = [0; encryption::MAGIC.len()];
    match file.read_exact(&mut prefix) {
        Ok(()) if encryption::is_encrypted(&prefix) => return Ok(()),
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {}
        Err(error) => return Err(error),
    }
    let mut bytes = Zeroizing::new(Vec::new());
    file.rewind()?;
    file.read_to_end(&mut bytes)?;
    drop(file);
    write_local_bytes(&bytes, path, true)
}

pub fn protect_tree(path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        let _lock = lock(&path.with_extension("lock"))?;
        protect_existing(path)?;
        history::protect_existing(path)?;
        for extension in ["views.json", "resume.json"] {
            let metadata = path.with_extension(extension);
            let _lock = lock(&metadata.with_extension("lock"))?;
            protect_existing(&metadata)?;
        }
    }
    #[cfg(not(windows))]
    let _ = path;
    Ok(())
}

pub fn write_atomic(
    path: &Path,
    replace: bool,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    write_atomic_when(path, replace, write, || Ok(()))
}

pub(crate) fn write_atomic_when(
    path: &Path,
    replace: bool,
    write: impl FnOnce(&mut File) -> io::Result<()>,
    before_commit: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let directory = path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(directory)?;
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    write(temporary.as_file_mut())?;
    temporary.as_file().sync_all()?;
    before_commit()?;
    if replace {
        temporary.persist(path)?;
    } else {
        temporary.persist_noclobber(path)?;
    }
    Ok(())
}

pub fn lock(path: &Path) -> io::Result<File> {
    if let Some(directory) = path.parent().filter(|path| !path.as_os_str().is_empty()) {
        fs::create_dir_all(directory)?;
    }
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    file.lock()?;
    Ok(file)
}

#[cfg(test)]
pub fn save_if_unchanged<T>(expected: &T, value: &T, path: &Path) -> io::Result<Option<String>>
where
    T: Serialize + DeserializeOwned + Default + PartialEq,
{
    save_if_unchanged_from(expected, value, path, T::default)
}

#[cfg(test)]
pub fn save_if_unchanged_from<T>(
    expected: &T,
    value: &T,
    path: &Path,
    initial: impl FnOnce() -> T,
) -> io::Result<Option<String>>
where
    T: Serialize + DeserializeOwned + PartialEq,
{
    save_if_unchanged_when(expected, value, path, initial, || Ok(()))
}

#[cfg(test)]
pub(crate) fn save_if_unchanged_when<T>(
    expected: &T,
    value: &T,
    path: &Path,
    initial: impl FnOnce() -> T,
    before_commit: impl FnOnce() -> io::Result<()>,
) -> io::Result<Option<String>>
where
    T: Serialize + DeserializeOwned + PartialEq,
{
    save_if_unchanged_with_revision(expected, value, path, initial, before_commit, None)
}

pub(crate) fn save_if_unchanged_with_revision<T>(
    expected: &T,
    value: &T,
    path: &Path,
    initial: impl FnOnce() -> T,
    before_commit: impl FnOnce() -> io::Result<()>,
    revision: Option<&mut SaveRevision>,
) -> io::Result<Option<String>>
where
    T: Serialize + DeserializeOwned + PartialEq,
{
    let lock_path = path.with_extension("lock");
    let _lock = lock(&lock_path)?;
    let previous = match fs::read(path) {
        Ok(bytes) => Some(Zeroizing::new(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let cached = revision.as_ref().and_then(|revision| revision.0);
    let unchanged_on_disk = previous
        .as_ref()
        .zip(cached)
        .is_some_and(|(bytes, cached)| {
            let actual: [u8; 32] = Sha256::digest(bytes.as_slice()).into();
            actual == cached
        });
    if !unchanged_on_disk {
        let saved: T = if let Some(bytes) = &previous {
            decode_json(bytes.clone())?
        } else {
            initial()
        };
        if saved != *expected {
            return Err(io::Error::other(
                "This tree changed in another window. Reopen it before saving.",
            ));
        }
    }
    if previous
        .as_ref()
        .is_some_and(|bytes| !cfg!(windows) || encryption::is_encrypted(bytes))
        && value == expected
    {
        return Ok(None);
    }
    #[cfg(test)]
    crate::large_tree_benchmark::stage("Verify expected file");
    let mut point = Ok(None);
    let mut written_revision = None;
    let bytes = Zeroizing::new(serde_json::to_vec(value)?);
    #[cfg(test)]
    crate::large_tree_benchmark::stage("Serialize tree and scans");
    let result = write_atomic_when(
        path,
        true,
        |file| {
            if revision.is_some() {
                let mut writer = RevisionWriter {
                    output: file,
                    digest: Sha256::new(),
                };
                write_local_payload(&bytes, &mut writer)?;
                written_revision = Some(writer.digest.finalize().into());
            } else {
                write_local_payload(&bytes, file)?;
            }
            Ok(())
        },
        || {
            #[cfg(test)]
            crate::large_tree_benchmark::stage("Encrypt, write and sync staging file");
            before_commit()?;
            point = previous
                .as_ref()
                .map(|bytes| history::capture(path, bytes))
                .transpose();
            Ok(())
        },
    );
    if let Err(error) = result {
        if let Ok(Some(point)) = point {
            let _ = history::discard(point);
        }
        return Err(error);
    }
    if let Some(revision) = revision {
        revision.0 = written_revision;
    }
    #[cfg(test)]
    crate::large_tree_benchmark::stage("Capture recovery point and commit");
    let notice = match point {
        Ok(Some(_)) => history::prune(path)
            .err()
            .map(|error| format!("Could not trim older recovery points. {error}")),
        Err(error) => Some(format!("Could not create a recovery point. {error}")),
        Ok(None) => None,
    };
    Ok(notice)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_save_still_checks_external_changes_and_can_retry() {
        let directory = tempfile::tempdir().unwrap();
        let tree = directory.path().join("tree.json");
        let mut revision = SaveRevision::default();
        let save = |expected: &Vec<u64>, next: &Vec<u64>, revision: &mut SaveRevision| {
            save_if_unchanged_with_revision(
                expected,
                next,
                &tree,
                Vec::new,
                || Ok(()),
                Some(revision),
            )
        };
        save(&vec![], &vec![1], &mut revision).unwrap();

        // A logically equivalent external rewrite is allowed.
        save_json(&vec![1_u64], &tree, true).unwrap();
        save(&vec![1], &vec![2], &mut revision).unwrap();

        // A different value is rejected even when the file has the same length.
        save_local_json(&vec![3_u64], &tree, true).unwrap();
        assert!(save(&vec![2], &vec![4], &mut revision).is_err());
        assert_eq!(read_json::<Vec<u64>>(&tree).unwrap(), [3]);

        // Reopening establishes a new expected value and permits a retry.
        revision = SaveRevision::default();
        save(&vec![3], &vec![4], &mut revision).unwrap();
        save(&vec![4], &vec![5], &mut revision).unwrap();
        assert_eq!(read_json::<Vec<u64>>(&tree).unwrap(), [5]);
    }

    #[cfg(windows)]
    #[test]
    fn windows_local_saves_are_authenticated_and_legacy_files_upgrade() {
        let directory = tempfile::tempdir().unwrap();
        let tree = directory.path().join("tree.json");
        let initial = String::from("Unique family information");
        save_json(&initial, &tree, false).unwrap();
        let history_dir = directory.path().join("tree.json.history");
        fs::create_dir(&history_dir).unwrap();
        let point = history_dir.join("point-00000000000000000001-1.json");
        save_json(&initial, &point, false).unwrap();
        let views = tree.with_extension("views.json");
        save_json(&initial, &views, false).unwrap();
        protect_tree(&tree).unwrap();
        for path in [&tree, &point, &views] {
            let bytes = fs::read(path).unwrap();
            assert!(encryption::is_encrypted(&bytes));
            assert!(
                !bytes
                    .windows(initial.len())
                    .any(|window| window == initial.as_bytes())
            );
            assert_eq!(read_json::<String>(path).unwrap(), initial);
        }
        protect_tree(&tree).unwrap();
        save_if_unchanged(&initial, &"Changed".to_string(), &tree).unwrap();
        assert_eq!(read_json::<String>(&tree).unwrap(), "Changed");
        let mut bytes = fs::read(&tree).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(&tree, bytes).unwrap();
        assert_eq!(
            read_json::<String>(&tree).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn concurrent_edits_and_repeated_exports_preserve_disk_data() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("tree.json");
        save_json(&vec![1], &path, false).unwrap();
        assert!(save_json(&vec![2], &path, false).is_err());
        assert_eq!(read_json::<Vec<u32>>(&path).unwrap(), [1]);
        save_if_unchanged(&vec![1], &vec![3], &path).unwrap();
        assert!(save_if_unchanged(&vec![1], &vec![4], &path).is_err());
        assert_eq!(read_json::<Vec<u32>>(&path).unwrap(), [3]);
    }
}
