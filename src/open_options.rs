//! Explicit asynchronous file-open configuration.
use std::path::Path;

use crate::{
    AsyncFile,
    FsError,
    Operation,
};

/// File-open options whose I/O stays inside the asynchronous boundary.
#[derive(Debug, Clone, Default)]
pub struct OpenOptions {
    inner: tokio::fs::OpenOptions,
}

impl OpenOptions {
    /// Start with every permission and creation flag disabled.
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: tokio::fs::OpenOptions::new(),
        }
    }

    /// Allow reading.
    pub fn read(&mut self, enabled: bool) -> &mut Self {
        self.inner.read(enabled);
        self
    }

    /// Allow writing.
    pub fn write(&mut self, enabled: bool) -> &mut Self {
        self.inner.write(enabled);
        self
    }

    /// Append writes to the end.
    pub fn append(&mut self, enabled: bool) -> &mut Self {
        self.inner.append(enabled);
        self
    }

    /// Truncate an existing file when opened for writing.
    pub fn truncate(&mut self, enabled: bool) -> &mut Self {
        self.inner.truncate(enabled);
        self
    }

    /// Create a file when it does not exist.
    pub fn create(&mut self, enabled: bool) -> &mut Self {
        self.inner.create(enabled);
        self
    }

    /// Require atomic creation of a new file; reject an existing path.
    pub fn create_new(&mut self, enabled: bool) -> &mut Self {
        self.inner.create_new(enabled);
        self
    }

    /// Set the Unix creation permissions before the atomic open operation.
    #[cfg(unix)]
    pub fn mode(&mut self, mode: u32) -> &mut Self {
        self.inner.mode(mode);
        self
    }

    /// Open the file asynchronously with these options.
    pub async fn open(&self, path: impl AsRef<Path>) -> Result<AsyncFile, FsError> {
        let path = path.as_ref().to_owned();
        let inner = self
            .inner
            .open(&path)
            .await
            .map_err(|error| FsError::io(Operation::Open, &path, error))?;
        Ok(AsyncFile::from_inner(inner, path))
    }
}
