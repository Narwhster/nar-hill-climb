use crate::diagnostics::Warning;
use nar_hill_climb_core::{ClimbId, ClimbSession, ClimbSummary};
use std::fs::{File, OpenOptions};
use std::path::PathBuf;

use crate::infra::fs::{AtomicWriteError, write_atomic};
use crate::infra::paths::AppPaths;

#[derive(Debug, thiserror::Error)]
pub enum ListClimbsError {
    #[error("Could not read the saved climb in `{path}`. {detail}")]
    DecodeState { path: PathBuf, detail: String },
    #[error("Could not read climb history. {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, thiserror::Error)]
pub enum ReadClimbError {
    #[error("No saved climb has ID `{climb_id}`")]
    ClimbNotFound { climb_id: ClimbId },
    #[error("Could not read the saved climb in `{path}`. {detail}")]
    DecodeState { path: PathBuf, detail: String },
    #[error("Could not read climb history. {0}")]
    Io(#[from] std::io::Error),
}

impl From<ListClimbsError> for ReadClimbError {
    fn from(err: ListClimbsError) -> Self {
        match err {
            ListClimbsError::DecodeState { path, detail } => Self::DecodeState { path, detail },
            ListClimbsError::Io(err) => Self::Io(err),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StoreWriteError {
    #[error("Cannot save `{climb}` while updating `{locked}`")]
    WrongLock { climb: ClimbId, locked: ClimbId },
    #[error("Could not save climb progress. {detail}")]
    EncodeState { detail: String },
    #[error("Could not lock `{path}` to update the climb. {detail}")]
    Lock { path: PathBuf, detail: String },
    #[error("{0}")]
    Write(#[from] AtomicWriteError),
    #[error("Could not save climb progress. {0}")]
    Io(#[from] std::io::Error),
}

pub struct LockedClimb<'store> {
    store: &'store ClimbStore,
    climb_id: ClimbId,
    lock_file: File,
}

impl LockedClimb<'_> {
    pub fn read(&self) -> Result<ClimbSession, ReadClimbError> {
        self.store.read(&self.climb_id)
    }

    pub fn write(&self, session: &ClimbSession) -> Result<(), StoreWriteError> {
        if session.climb_id != self.climb_id {
            return Err(StoreWriteError::WrongLock {
                climb: session.climb_id.clone(),
                locked: self.climb_id.clone(),
            });
        }
        self.store.paths.ensure_dirs()?;
        let dest = self.store.paths.climb_state_file(&self.climb_id);
        let bytes =
            serde_json::to_vec_pretty(session).map_err(|err| StoreWriteError::EncodeState {
                detail: err.to_string(),
            })?;
        write_atomic(&dest, &bytes)?;
        Ok(())
    }
}

impl Drop for LockedClimb<'_> {
    fn drop(&mut self) {
        if let Err(err) = self.lock_file.unlock() {
            Warning::unlock(err).emit();
        }
    }
}

#[derive(Debug, Clone)]
pub struct ClimbStore {
    paths: AppPaths,
}

impl ClimbStore {
    #[must_use]
    pub const fn new(paths: AppPaths) -> Self {
        Self { paths }
    }

    pub fn lock(&self, climb_id: &ClimbId) -> Result<LockedClimb<'_>, StoreWriteError> {
        self.paths.ensure_dirs()?;
        let lock_path = self.paths.climb_lock_file(climb_id);
        let lock_file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)?;
        lock_file.lock().map_err(|err| StoreWriteError::Lock {
            path: lock_path,
            detail: err.to_string(),
        })?;
        Ok(LockedClimb {
            store: self,
            climb_id: climb_id.clone(),
            lock_file,
        })
    }

    pub fn read(&self, climb_id: &ClimbId) -> Result<ClimbSession, ReadClimbError> {
        let path = self.paths.climb_state_file(climb_id);
        match read_session(path) {
            Err(ListClimbsError::Io(err)) if err.kind() == std::io::ErrorKind::NotFound => {
                Err(ReadClimbError::ClimbNotFound {
                    climb_id: climb_id.clone(),
                })
            }
            result => Ok(result?),
        }
    }

    pub fn list(&self) -> Result<Vec<ClimbSummary>, ListClimbsError> {
        if !self.paths.climbs_dir.exists() {
            return Ok(Vec::new());
        }
        let mut climbs = Vec::new();
        for entry in std::fs::read_dir(&self.paths.climbs_dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            climbs.push(read_session(path)?.summary());
        }
        climbs.sort_by(|a, b| {
            b.last_activity_at_unix_secs
                .cmp(&a.last_activity_at_unix_secs)
                .then_with(|| a.climb_id.cmp(&b.climb_id))
        });
        Ok(climbs)
    }
}

fn read_session(path: PathBuf) -> Result<ClimbSession, ListClimbsError> {
    let content = std::fs::read(&path)?;
    serde_json::from_slice(&content).map_err(|err| ListClimbsError::DecodeState {
        path,
        detail: err.to_string(),
    })
}
