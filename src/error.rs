//! Typed errors returned by the asynchronous filesystem boundary.

use std::path::Path;

/// The filesystem operation that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    /// Opening a file with explicit read/write and creation flags.
    Open,
    /// Reading file contents or metadata.
    Read,
    /// Writing, renaming, or removing file contents.
    Write,
    /// Creating, traversing, or removing directories.
    Directory,
    /// Acquiring or releasing a filesystem lock.
    Lock,
    /// Resolving a path before I/O begins.
    PathResolution,
}

impl Operation {
    /// Return the stable lower-case operation name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Read => "read",
            Self::Write => "write",
            Self::Directory => "directory",
            Self::Lock => "lock",
            Self::PathResolution => "path resolution",
        }
    }
}

/// Error from an asynchronous filesystem operation.
#[derive(Debug, thiserror::Error)]
pub enum FsError {
    /// A native file callback panicked or its blocking task was cancelled.
    #[error("native filesystem task failed: {source}")]
    BlockingTask {
        /// Original task failure.
        #[source]
        source: tokio::task::JoinError,
    },
    /// An operating-system error, retaining its kind, code and original source.
    #[error("{operation:?} error: {path}: {source}")]
    Io {
        /// The failed operation.
        operation: Operation,
        /// The path involved in the failed operation.
        path: std::path::PathBuf,
        /// Original operating-system error.
        #[source]
        source: std::io::Error,
    },
    /// An anonymous file operation failed; the handle has no published
    /// pathname.
    #[error("anonymous file {operation:?} error in {directory}: {source}")]
    AnonymousIo {
        /// The failed operation.
        operation: Operation,
        /// Directory in which the anonymous file was created or requested.
        directory: std::path::PathBuf,
        /// Original I/O error and any context supplied by the platform backend.
        #[source]
        source: std::io::Error,
    },
    /// Both an operation and its cleanup failed.
    #[error("{primary}; cleanup failed: {cleanup}")]
    Cleanup {
        /// Original operation failure.
        #[source]
        primary: Box<FsError>,
        /// Cleanup failure, retained separately from the primary error.
        cleanup: Box<FsError>,
    },
    /// The last component of the path names something other than a regular
    /// file: a symbolic link, a directory, a FIFO, a socket, a device, or a
    /// Windows reparse point. See [`crate::AsyncFile::open_regular`].
    #[error("not a regular file: {path}")]
    NotRegularFile {
        /// The refused path.
        path: std::path::PathBuf,
    },
    /// A path could not be resolved before filesystem I/O began.
    #[error("path resolution error: {0}")]
    PathResolution(String),
    /// A caller supplied an invalid bound or path relationship.
    #[error("invalid filesystem request: {0}")]
    InvalidRequest(String),
}

impl FsError {
    /// Construct an error without discarding the original OS error.
    #[must_use]
    pub fn io(operation: Operation, path: &Path, source: std::io::Error) -> Self {
        Self::Io {
            operation,
            path: path.to_owned(),
            source,
        }
    }

    /// Return the primary operating-system error kind, if present.
    #[must_use]
    pub fn kind(&self) -> Option<std::io::ErrorKind> {
        match self {
            Self::Io { source, .. } | Self::AnonymousIo { source, .. } => Some(source.kind()),
            Self::Cleanup { primary, .. } => primary.kind(),
            _ => None,
        }
    }

    /// Return the primary platform error code, if present.
    #[must_use]
    pub fn raw_os_error(&self) -> Option<i32> {
        match self {
            Self::Io { source, .. } | Self::AnonymousIo { source, .. } => Self::io_os_code(source),
            Self::Cleanup { primary, .. } => primary.raw_os_error(),
            _ => None,
        }
    }
    fn io_os_code(source: &std::io::Error) -> Option<i32> {
        let mut current: &(dyn std::error::Error + 'static) = source;
        loop {
            if let Some(io) = current.downcast_ref::<std::io::Error>() {
                if let Some(code) = io.raw_os_error() {
                    return Some(code);
                }
                if let Some(inner) = io.get_ref() {
                    current = inner;
                    continue;
                }
            }
            current = current.source()?;
        }
    }
}

impl From<FsError> for std::io::Error {
    fn from(error: FsError) -> Self {
        Self::new(error.kind().unwrap_or(std::io::ErrorKind::Other), error)
    }
}
