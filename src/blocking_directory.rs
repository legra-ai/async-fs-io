//! Directory streams borrowed from one native filesystem job.
use std::path::{
    Path,
    PathBuf,
};

use crate::{
    BlockingFs,
    DirectoryEntry,
    FsError,
    Operation,
};

/// A directory iterator that cannot outlive its native filesystem callback.
///
/// It retains one OS directory stream, never a collected directory tree.
/// ```compile_fail
/// # async fn example() {
/// let escaped = async_fs_io::with_blocking_fs(|fs| fs.read_dir(".")).await;
/// # }
/// ```
pub struct BlockingDirectory<'fs> {
    inner: std::fs::ReadDir,
    root: PathBuf,
    _filesystem: &'fs BlockingFs,
}

impl<'fs> BlockingDirectory<'fs> {
    pub(crate) fn open(
        filesystem: &'fs BlockingFs,
        path: impl AsRef<Path>,
    ) -> Result<Self, FsError> {
        let root = path.as_ref().to_owned();
        let inner =
            std::fs::read_dir(&root).map_err(|e| FsError::io(Operation::Directory, &root, e))?;
        Ok(Self {
            inner,
            root,
            _filesystem: filesystem,
        })
    }
}

impl Iterator for BlockingDirectory<'_> {
    type Item = Result<DirectoryEntry, FsError>;

    fn next(&mut self) -> Option<Self::Item> {
        self.inner.next().map(|entry| {
            let entry = entry.map_err(|e| FsError::io(Operation::Directory, &self.root, e))?;
            let path = entry.path();
            let kind = entry
                .file_type()
                .map_err(|e| FsError::io(Operation::Directory, &path, e))?;
            Ok(DirectoryEntry::from_file_type(
                entry.file_name(),
                path,
                kind,
            ))
        })
    }
}
