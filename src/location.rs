//! Truthful diagnostic locations for named and anonymous handles.
use std::path::{
    Path,
    PathBuf,
};

use crate::{
    FsError,
    Operation,
};

#[derive(Clone)]
pub(crate) enum FileLocation {
    Named(PathBuf),
    Anonymous(PathBuf),
}

impl FileLocation {
    pub(crate) fn path(&self) -> Option<&Path> {
        match self {
            Self::Named(path) => Some(path),
            Self::Anonymous(_) => None,
        }
    }

    pub(crate) fn error(&self, operation: Operation, source: std::io::Error) -> FsError {
        match self {
            Self::Named(path) => FsError::io(operation, path, source),
            Self::Anonymous(directory) => FsError::AnonymousIo {
                operation,
                directory: directory.clone(),
                source,
            },
        }
    }
}
