//! Async advisory file locking.

use std::path::Path;

use crate::{
    FsError,
    Operation,
};

/// An acquired non-blocking exclusive advisory lock.
///
/// The operating-system lock is released when this value is dropped. The
/// descriptor is intentionally private so callers cannot reintroduce direct
/// synchronous filesystem access around the lock boundary.
#[derive(Debug)]
pub struct ExclusiveLock {
    _file: std::fs::File,
    path: std::path::PathBuf,
}

impl ExclusiveLock {
    /// Explicitly unlock and close the descriptor through the async boundary.
    pub async fn release(self) -> Result<(), FsError> {
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || self.release_blocking())
            .await
            .map_err(|error| FsError::io(Operation::Lock, &path, std::io::Error::other(error)))?
    }

    pub(crate) fn release_blocking(self) -> Result<(), FsError> {
        fs2::FileExt::unlock(&self._file)
            .map_err(|error| FsError::io(Operation::Lock, &self.path, error))
    }
}

/// Acquire a non-blocking exclusive advisory lock on `path`.
///
/// The open and lock syscalls run on Tokio's blocking pool because the
/// portable advisory-lock APIs are synchronous OS primitives. The returned
/// guard keeps the descriptor alive until it is dropped.
pub async fn acquire_exclusive_lock(path: impl AsRef<Path>) -> Result<ExclusiveLock, FsError> {
    let path = path.as_ref().to_owned();
    let task_path = path.clone();
    tokio::task::spawn_blocking(move || acquire_blocking(&task_path))
        .await
        .map_err(|error| FsError::io(Operation::Lock, &path, std::io::Error::other(error)))?
}

/// Wait cooperatively for an exclusive advisory lock.
///
/// Each acquisition attempt is non-blocking. Contention yields to Tokio's
/// timer rather than occupying a filesystem worker, so the current owner can
/// use that worker to finish or release its lease. Other I/O errors return
/// immediately. Cancelling the future abandons the wait without retaining a
/// lease; an application can apply its own timeout with `tokio::time::timeout`.
pub async fn acquire_exclusive_lock_wait(path: impl AsRef<Path>) -> Result<ExclusiveLock, FsError> {
    let path = path.as_ref().to_owned();
    loop {
        match acquire_exclusive_lock(&path).await {
            Ok(lock) => return Ok(lock),
            Err(error) if contended(&error) => {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await
            }
            Err(error) => return Err(error),
        }
    }
}

fn contended(error: &FsError) -> bool {
    error.kind() == Some(std::io::ErrorKind::WouldBlock)
        || error
            .raw_os_error()
            .is_some_and(|code| Some(code) == fs2::lock_contended_error().raw_os_error())
}

pub(crate) fn acquire_blocking(path: &Path) -> Result<ExclusiveLock, FsError> {
    let file = open_lock_file(path).map_err(|error| FsError::io(Operation::Lock, path, error))?;
    ensure_lock_file_permissions(path);
    fs2::FileExt::try_lock_exclusive(&file)
        .map_err(|error| FsError::io(Operation::Lock, path, error))?;
    Ok(ExclusiveLock {
        _file: file,
        path: path.to_owned(),
    })
}

fn open_lock_file(path: &Path) -> Result<std::fs::File, std::io::Error> {
    let mut write_options = std::fs::OpenOptions::new();
    write_options
        .create(true)
        .truncate(false)
        .read(true)
        .write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut write_options, 0o664);

    match write_options.open(path) {
        Ok(file) => Ok(file),
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            let mut read_options = std::fs::OpenOptions::new();
            read_options.read(true).open(path)
        }
        Err(error) => Err(error),
    }
}

#[cfg(unix)]
fn ensure_lock_file_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;

    let permissions = std::fs::Permissions::from_mode(0o664);
    let _ = std::fs::set_permissions(path, permissions);
}

#[cfg(not(unix))]
fn ensure_lock_file_permissions(_path: &Path) {}
