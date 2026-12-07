//! Borrowed filesystem capability for synchronous native-library callbacks.
mod operations;

use std::io::Read;
use std::path::Path;

use crate::{
    FsError,
    Operation,
};

/// Filesystem operations available only inside [`with_blocking_fs`].
///
/// The capability cannot be constructed, cloned, or returned by the callback.
/// Native libraries and indivisible publication commits borrow this scope.
/// Scoped parallel work must join
/// before the callback returns. Ordinary application I/O uses the async APIs.
pub struct BlockingFs {
    _private: (),
}

impl BlockingFs {
    /// Read a complete file only if it fits within an explicit byte budget.
    pub fn read_bounded(
        &self,
        path: impl AsRef<Path>,
        max_bytes: usize,
    ) -> Result<Vec<u8>, FsError> {
        let path = path.as_ref();
        let limit = max_bytes
            .checked_add(1)
            .ok_or_else(|| FsError::InvalidRequest("read bound overflow".to_owned()))?;
        let file = std::fs::File::open(path).map_err(|e| FsError::io(Operation::Read, path, e))?;
        // bounded: at most the caller's byte limit plus one overflow byte.
        let mut bytes = Vec::with_capacity(max_bytes.min(64 * 1024));
        file.take(limit as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| FsError::io(Operation::Read, path, e))?;
        if bytes.len() > max_bytes {
            return Err(FsError::InvalidRequest(format!(
                "file {} exceeds the {} byte read bound",
                path.display(),
                max_bytes
            )));
        }
        Ok(bytes)
    }

    /// Read bounded UTF-8 text, retaining invalid-data and OS error context.
    pub fn read_string_bounded(
        &self,
        path: impl AsRef<Path>,
        max_bytes: usize,
    ) -> Result<String, FsError> {
        let path = path.as_ref();
        let bytes = self.read_bounded(path, max_bytes)?;
        String::from_utf8(bytes).map_err(|e| {
            FsError::io(
                Operation::Read,
                path,
                std::io::Error::new(std::io::ErrorKind::InvalidData, e),
            )
        })
    }
}

/// Run a native library or indivisible filesystem commit in one blocking job.
///
/// The job runs outside Tokio's async workers. Filesystem callbacks execute
/// directly in that job instead of waiting for nested blocking jobs. Cancelling
/// the awaiting future does not interrupt a callback already running.
///
/// The capability cannot escape into another async task or the returned value:
/// ```compile_fail
/// # async fn example() {
/// let escaped = async_fs_io::with_blocking_fs(|fs| {
///     Ok::<_, async_fs_io::FsError>(fs)
/// }).await;
/// # }
/// ```
pub async fn with_blocking_fs<T, E>(
    operation: impl FnOnce(&BlockingFs) -> Result<T, E> + Send + 'static,
) -> Result<T, E>
where
    T: Send + 'static,
    E: From<FsError> + Send + 'static,
{
    tokio::task::spawn_blocking(move || operation(&BlockingFs { _private: () }))
        .await
        .map_err(|source| E::from(FsError::BlockingTask { source }))?
}
