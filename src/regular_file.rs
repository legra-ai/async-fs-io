//! Opening a path only when its last component is a regular file.
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

use std::fs::File;
use std::path::{
    Path,
    PathBuf,
};

use crate::{
    AsyncFile,
    FsError,
    Operation,
};

/// One request to open a regular file for reading.
///
/// Each platform module supplies `open_handle`, which opens the last path
/// component itself without waiting, and `admit`, which reads the type from
/// the opened handle and returns the handle only for a regular file.
pub(crate) struct RegularFileOpen {
    path: PathBuf,
}

impl RegularFileOpen {
    pub(crate) fn new(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
        }
    }

    /// Open, check and hand over the file in one blocking job.
    pub(crate) async fn open(self) -> Result<AsyncFile, FsError> {
        let (request, opened) = tokio::task::spawn_blocking(move || {
            let opened = self.open_checked();
            (self, opened)
        })
        .await
        .map_err(|source| FsError::BlockingTask { source })?;
        Ok(AsyncFile::from_inner(
            tokio::fs::File::from_std(opened?),
            request.path,
        ))
    }

    fn open_checked(&self) -> Result<File, FsError> {
        let file = self
            .open_handle()
            .map_err(|error| self.open_failure(error))?;
        // A refused handle closes here, inside the blocking job.
        Self::admit(file)
            .map_err(|error| FsError::io(Operation::Open, &self.path, error))?
            .ok_or_else(|| self.refusal())
    }

    /// Name the failure of an open that returned no handle.
    ///
    /// The operating systems report a refused link, directory or socket with
    /// codes that other failures share (`ELOOP`, `ENXIO`, `EOPNOTSUPP`,
    /// `ERROR_ACCESS_DENIED`). The path's own type tells them apart. It only
    /// selects the error; it never admits a file.
    fn open_failure(&self, error: std::io::Error) -> FsError {
        match std::fs::symlink_metadata(&self.path) {
            Ok(metadata) if !metadata.file_type().is_file() => self.refusal(),
            _ => FsError::io(Operation::Open, &self.path, error),
        }
    }

    fn refusal(&self) -> FsError {
        FsError::NotRegularFile {
            path: self.path.clone(),
        }
    }
}
