use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum AtomicWriteError {
    #[error("The path `{path}` has no parent directory.")]
    NoParent { path: PathBuf },
    #[error("Could not move the temporary file into place. {detail}")]
    Rename { detail: String },
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub fn write_atomic(dest: &Path, bytes: &[u8]) -> Result<(), AtomicWriteError> {
    let parent = dest.parent().ok_or_else(|| AtomicWriteError::NoParent {
        path: dest.to_path_buf(),
    })?;
    std::fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(dest).map_err(|err| AtomicWriteError::Rename {
        detail: err.error.to_string(),
    })?;
    Ok(())
}
