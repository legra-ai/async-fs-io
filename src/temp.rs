//! Explicitly asynchronous temporary files and directories.

use std::path::{
    Path,
    PathBuf,
};

use crate::{
    AsyncFile,
    FsError,
    Operation,
};

type DirectoryCleanup = (
    tokio::sync::oneshot::Sender<()>,
    tokio::sync::oneshot::Receiver<Result<(), FsError>>,
);

/// Temporary directory with asynchronous cleanup.
///
/// `remove().await` waits for removal and reports its error. Dropping the guard
/// requests cleanup on the runtime that created it. Keep that runtime alive
/// while cleanup finishes; await `remove` before shutting it down for a
/// completion guarantee.
pub struct TempDir {
    path: PathBuf,
    cleanup: Option<DirectoryCleanup>,
}

impl TempDir {
    /// Create a uniquely named directory below `root`.
    pub async fn create(root: impl AsRef<Path>) -> Result<Self, FsError> {
        Self::create_in(root.as_ref(), "tmp-", tokio::fs::DirBuilder::new()).await
    }

    /// Create a uniquely named directory below `root` that only the current
    /// user can list or enter, named `prefix` and a unique suffix.
    ///
    /// Use this for sensitive content below a shared directory such as the
    /// system's temporary directory. The directory has mode `0700` on Unix and
    /// inherits the access rules of `root` elsewhere.
    pub async fn create_private(root: impl AsRef<Path>, prefix: &str) -> Result<Self, FsError> {
        #[cfg_attr(not(unix), expect(unused_mut, reason = "modes exist on Unix only"))]
        let mut builder = tokio::fs::DirBuilder::new();
        #[cfg(unix)]
        builder.mode(0o700);
        Self::create_in(root.as_ref(), prefix, builder).await
    }

    async fn create_in(
        root: &Path,
        prefix: &str,
        builder: tokio::fs::DirBuilder,
    ) -> Result<Self, FsError> {
        let name = format!("{prefix}{}", uuid::Uuid::new_v4());
        if Path::new(&name).file_name() != Some(name.as_ref()) {
            return Err(FsError::InvalidRequest(format!(
                "temporary directory prefix {prefix:?} is not a file name"
            )));
        }
        tokio::fs::create_dir_all(root)
            .await
            .map_err(|error| FsError::io(Operation::Directory, root, error))?;
        let path = root.join(name);
        builder
            .create(&path)
            .await
            .map_err(|error| FsError::io(Operation::Directory, &path, error))?;
        let cleanup = Self::cleanup_worker(path.clone());
        Ok(Self {
            path,
            cleanup: Some(cleanup),
        })
    }

    /// Return the directory path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Remove the directory and all its contents asynchronously.
    pub async fn remove(mut self) -> Result<(), FsError> {
        let (request, completion) = self.cleanup.take().expect("temporary directory cleanup");
        request.send(()).map_err(|()| {
            FsError::io(
                Operation::Directory,
                &self.path,
                std::io::Error::other("temporary cleanup worker stopped"),
            )
        })?;
        completion.await.map_err(|error| {
            FsError::io(
                Operation::Directory,
                &self.path,
                std::io::Error::other(error),
            )
        })?
    }

    fn cleanup_worker(path: PathBuf) -> DirectoryCleanup {
        let (request, requested) = tokio::sync::oneshot::channel();
        let (completed, completion) = tokio::sync::oneshot::channel();
        // Detached cleanup remains on the creating runtime, even when the
        // guard is later dropped from a native worker or ordinary thread.
        let _worker = tokio::spawn(async move {
            // A request or a closed owner channel both end ownership.
            let _ = requested.await;
            let result = crate::directory::remove_dir_all(&path).await;
            if let Err(Err(error)) = completed.send(result) {
                if error.kind() != Some(std::io::ErrorKind::NotFound) {
                    eprintln!(
                        "cannot remove abandoned temporary directory {}: {error}",
                        path.display()
                    );
                }
            }
        });
        (request, completion)
    }
}

impl std::fmt::Debug for TempDir {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TempDir")
            .field("path", &self.path)
            .finish()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if let Some((request, completion)) = self.cleanup.take() {
            // Close the receiver first so an unobserved error is reported.
            drop(completion);
            if request.send(()).is_err() {
                eprintln!(
                    "temporary directory cleanup worker stopped: {}",
                    self.path.display()
                );
            }
        }
    }
}

/// An asynchronously created temporary file with explicit cleanup.
pub struct TempFile {
    path: PathBuf,
    file: Option<AsyncFile>,
}

impl TempFile {
    /// Create a uniquely named temporary file below `root`.
    pub async fn create(root: impl AsRef<Path>) -> Result<Self, FsError> {
        let root = root.as_ref().to_owned();
        tokio::fs::create_dir_all(&root)
            .await
            .map_err(|error| FsError::io(Operation::Directory, &root, error))?;
        let path = root.join(format!("tmp-file-{}", uuid::Uuid::new_v4()));
        let file = AsyncFile::create_new(&path).await?;
        Ok(Self {
            path,
            file: Some(file),
        })
    }

    /// Return the temporary file path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Borrow the open async file.
    pub fn file_mut(&mut self) -> Result<&mut AsyncFile, FsError> {
        self.file.as_mut().ok_or_else(|| {
            FsError::InvalidRequest("temporary file handle was already closed".to_owned())
        })
    }

    /// Close the handle and remove the file asynchronously.
    pub async fn remove(mut self) -> Result<(), FsError> {
        self.file.take();
        tokio::fs::remove_file(&self.path)
            .await
            .map_err(|error| FsError::io(Operation::Write, &self.path, error))
    }

    /// Close the handle while retaining the file on disk.
    pub fn persist(mut self) -> PathBuf {
        self.file.take();
        self.path
    }
}
