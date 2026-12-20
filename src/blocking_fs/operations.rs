//! Native primitives for serialized publication commits and platform
//! interfaces.
use std::io::Write;
use std::path::{
    Path,
    PathBuf,
};

use super::BlockingFs;
use crate::location::FileLocation;
use crate::{
    BlockingDirectory,
    BlockingFile,
    ExclusiveLock,
    FsError,
    Operation,
};

impl BlockingFs {
    /// Open an existing file for streaming reads inside this native job.
    ///
    /// Unlike [`crate::AsyncFile::with_blocking_io`], this opens any number of
    /// files in one job and returns an owned handle, for native libraries that
    /// take ownership of their input.
    pub fn open(&self, path: impl AsRef<Path>) -> Result<BlockingFile, FsError> {
        let path = path.as_ref();
        self.file(path, std::fs::File::open(path))
    }

    /// Exclusively create a file for streaming writes inside this native job.
    ///
    /// An existing path is an error, so extracting untrusted entries never
    /// overwrites a file or follows a planted symbolic link.
    pub fn create_new(&self, path: impl AsRef<Path>) -> Result<BlockingFile, FsError> {
        let path = path.as_ref();
        self.file(path, std::fs::File::create_new(path))
    }

    /// Resolve a filesystem path inside this native job.
    pub fn canonicalize(&self, path: impl AsRef<Path>) -> Result<PathBuf, FsError> {
        let path = path.as_ref();
        self.operation(Operation::PathResolution, path, std::fs::canonicalize(path))
    }

    /// Inspect metadata, following the final symbolic link.
    pub fn metadata(&self, path: impl AsRef<Path>) -> Result<std::fs::Metadata, FsError> {
        let path = path.as_ref();
        self.operation(Operation::Read, path, std::fs::metadata(path))
    }

    /// Inspect metadata without following the final symbolic link.
    pub fn symlink_metadata(&self, path: impl AsRef<Path>) -> Result<std::fs::Metadata, FsError> {
        let path = path.as_ref();
        self.operation(Operation::Read, path, std::fs::symlink_metadata(path))
    }

    /// Test existence while retaining errors other than an absent path.
    pub fn try_exists(&self, path: impl AsRef<Path>) -> Result<bool, FsError> {
        let path = path.as_ref();
        self.operation(Operation::Read, path, path.try_exists())
    }

    /// Create one directory, rejecting an existing path or missing parent.
    pub fn create_dir(&self, path: impl AsRef<Path>) -> Result<(), FsError> {
        let path = path.as_ref();
        self.operation(Operation::Directory, path, std::fs::create_dir(path))
    }

    /// Create a directory and every missing parent.
    pub fn ensure_dir(&self, path: impl AsRef<Path>) -> Result<(), FsError> {
        let path = path.as_ref();
        self.operation(Operation::Directory, path, std::fs::create_dir_all(path))
    }

    /// Stream directory entries without collecting them or escaping this job.
    pub fn read_dir(&self, path: impl AsRef<Path>) -> Result<BlockingDirectory<'_>, FsError> {
        BlockingDirectory::open(self, path)
    }

    /// Rename a filesystem entry, retaining destination and OS error context.
    pub fn rename(
        &self,
        source: impl AsRef<Path>,
        destination: impl AsRef<Path>,
    ) -> Result<(), FsError> {
        let destination = destination.as_ref();
        self.operation(
            Operation::Write,
            destination,
            std::fs::rename(source, destination),
        )
    }

    /// Remove a file, reporting an absent path or any other failure.
    pub fn remove_file(&self, path: impl AsRef<Path>) -> Result<(), FsError> {
        let path = path.as_ref();
        self.operation(Operation::Write, path, std::fs::remove_file(path))
    }

    /// Remove a directory tree, reporting an absent path or any other failure.
    pub fn remove_dir_all(&self, path: impl AsRef<Path>) -> Result<(), FsError> {
        let path = path.as_ref();
        self.operation(Operation::Directory, path, std::fs::remove_dir_all(path))
    }

    /// Create or replace a file with bytes supplied by the bounded caller.
    pub fn write_bytes(&self, path: impl AsRef<Path>, bytes: &[u8]) -> Result<(), FsError> {
        let path = path.as_ref();
        self.operation(Operation::Write, path, std::fs::write(path, bytes))
    }

    /// Exclusively create a file and persist its complete contents and
    /// metadata.
    pub fn write_new_synced(&self, path: impl AsRef<Path>, bytes: &[u8]) -> Result<(), FsError> {
        let path = path.as_ref();
        let mut file = self.operation(
            Operation::Open,
            path,
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path),
        )?;
        self.operation(Operation::Write, path, file.write_all(bytes))?;
        self.operation(Operation::Write, path, file.sync_all())
    }

    /// Acquire a non-blocking exclusive lease directly inside this native job.
    pub fn acquire_exclusive_lock(&self, path: impl AsRef<Path>) -> Result<ExclusiveLock, FsError> {
        crate::lock::acquire_blocking(path.as_ref())
    }

    /// Explicitly unlock and close a lease inside this job, reporting errors.
    pub fn release_exclusive_lock(&self, lock: ExclusiveLock) -> Result<(), FsError> {
        lock.release_blocking()
    }

    fn file(
        &self,
        path: &Path,
        opened: std::io::Result<std::fs::File>,
    ) -> Result<BlockingFile, FsError> {
        Ok(BlockingFile {
            inner: self.operation(Operation::Open, path, opened)?,
            location: FileLocation::Named(path.to_owned()),
        })
    }

    fn operation<T>(
        &self,
        operation: Operation,
        path: &Path,
        result: std::io::Result<T>,
    ) -> Result<T, FsError> {
        result.map_err(|error| FsError::io(operation, path, error))
    }
}
