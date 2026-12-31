//! Room on the filesystem that holds a path.

use std::path::Path;

use crate::{
    FsError,
    Operation,
    with_blocking_fs,
};

/// Size and free room of one filesystem, from one reading.
///
/// Other processes write to the same filesystem, so the free room can be less
/// as soon as this value exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileSystemSpace {
    total_bytes: u64,
    available_bytes: u64,
}

impl FileSystemSpace {
    /// Read the size and free room of the filesystem that holds `path`, which
    /// must exist.
    ///
    /// # Errors
    ///
    /// Returns the operating-system error when `path` doesn't exist or its
    /// filesystem can't be asked.
    pub async fn of(path: impl AsRef<Path>) -> Result<Self, FsError> {
        let path = path.as_ref().to_owned();
        with_blocking_fs(move |_| {
            // Windows answers for the whole drive, also when the path is missing.
            let stats = std::fs::metadata(&path)
                .and_then(|_| fs2::statvfs(&path))
                .map_err(|error| FsError::io(Operation::Read, &path, error))?;
            Ok(Self {
                total_bytes: stats.total_space(),
                available_bytes: stats.available_space(),
            })
        })
        .await
    }

    /// Size of the filesystem.
    #[must_use]
    pub const fn total_bytes(&self) -> u64 {
        self.total_bytes
    }

    /// Free room that this process may use. Room that the system keeps for
    /// administrators doesn't count.
    #[must_use]
    pub const fn available_bytes(&self) -> u64 {
        self.available_bytes
    }
}
