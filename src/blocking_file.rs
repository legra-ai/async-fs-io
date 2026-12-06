//! Single-worker adapter for synchronous native parsers and serializers.
use std::io::{
    self,
    Read,
    Seek,
    SeekFrom,
    Write,
};

use crate::location::FileLocation;
use crate::{
    FsError,
    Operation,
};

/// File view borrowed only within [`crate::AsyncFile::with_blocking_io`].
///
/// Native libraries requiring synchronous I/O use this view on a blocking
/// worker. It never queues nested Tokio filesystem jobs or exposes a raw file.
pub struct BlockingFile {
    pub(crate) inner: std::fs::File,
    pub(crate) location: FileLocation,
}

impl BlockingFile {
    /// Persist file contents and metadata before the worker completes.
    pub fn sync_all(&self) -> Result<(), FsError> {
        self.inner
            .sync_all()
            .map_err(|e| self.location.error(Operation::Write, e))
    }

    fn contextual(&self, operation: Operation, error: io::Error) -> io::Error {
        io::Error::new(error.kind(), self.location.error(operation, error))
    }
}

impl Read for BlockingFile {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.inner
            .read(bytes)
            .map_err(|e| self.contextual(Operation::Read, e))
    }
}
impl Write for BlockingFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.inner
            .write(bytes)
            .map_err(|e| self.contextual(Operation::Write, e))
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner
            .flush()
            .map_err(|e| self.contextual(Operation::Write, e))
    }
}
impl Seek for BlockingFile {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.inner
            .seek(position)
            .map_err(|e| self.contextual(Operation::Read, e))
    }
}
