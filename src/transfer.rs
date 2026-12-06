use std::{
    io,
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status {
    Working(&'static str, Option<(usize, usize)>),
    Cancelled,
    Committing,
}

#[derive(Clone)]
pub(crate) struct Transfer(Arc<Mutex<Status>>);

impl Transfer {
    pub fn new(stage: &'static str) -> Self {
        Self(Arc::new(Mutex::new(Status::Working(stage, None))))
    }

    pub fn status(&self) -> Status {
        *self.0.lock().unwrap()
    }

    pub fn same_job(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn cancel(&self) -> bool {
        let mut status = self.0.lock().unwrap();
        if matches!(*status, Status::Working(..)) {
            *status = Status::Cancelled;
            true
        } else {
            false
        }
    }

    pub fn advance(&self, stage: &'static str) -> io::Result<()> {
        self.transition(Status::Working(stage, None))
    }

    pub fn progress(&self, stage: &'static str, done: usize, total: usize) -> io::Result<()> {
        self.transition(Status::Working(stage, Some((done, total))))
    }

    pub fn check(&self) -> io::Result<()> {
        if self.status() == Status::Cancelled {
            return Err(io::Error::other("Transfer cancelled."));
        }
        Ok(())
    }

    pub fn commit(&self) -> io::Result<()> {
        self.transition(Status::Committing)
    }

    fn transition(&self, next: Status) -> io::Result<()> {
        let mut status = self.0.lock().unwrap();
        if *status == Status::Cancelled {
            return Err(io::Error::other("Transfer cancelled."));
        }
        debug_assert!(matches!(*status, Status::Working(..)));
        *status = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, io::Write};

    use super::*;
    use crate::{library::Library, model::Family, storage};

    #[test]
    fn cancelled_export_leaves_existing_destination_and_removes_staging_file() {
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("tree.ged");
        fs::write(&destination, b"original").unwrap();
        let job = Transfer::new("Exporting");
        let result = storage::write_atomic_when(
            &destination,
            false,
            |file| {
                file.write_all(b"new tree")?;
                assert!(job.cancel());
                Ok(())
            },
            || job.commit(),
        );
        assert_eq!(result.unwrap_err().to_string(), "Transfer cancelled.");
        assert_eq!(fs::read(&destination).unwrap(), b"original");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn cancelled_import_does_not_publish_a_tree_or_create_a_recovery_point() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tree.json");
        let original = Family::default();
        let incoming = Family::sample();
        storage::save_local_json(&original, &path, false).unwrap();
        let mut library = Library::open(&path).unwrap();
        let job = Transfer::new("Importing");
        assert!(job.cancel());
        assert!(
            library
                .add_when("Import".into(), &incoming, || job.commit())
                .is_err()
        );
        assert!(Library::open(&path).unwrap().entries().is_empty());
        assert!(
            storage::save_if_unchanged_when(&original, &incoming, &path, Family::default, || job
                .commit())
            .is_err()
        );
        assert_eq!(Family::load(&path).unwrap(), original);
        assert!(crate::history::list(&path).unwrap().is_empty());
    }

    #[test]
    fn cancellation_cannot_interrupt_a_commit() {
        let job = Transfer::new("Exporting");
        job.commit().unwrap();
        assert!(!job.cancel());
        assert!(matches!(job.status(), Status::Committing));
    }
}
