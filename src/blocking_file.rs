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

/// File view for use inside [`crate::AsyncFile::with_blocking_io`] or
/// [`crate::with_blocking_fs`].
///
/// Native libraries requiring synchronous I/O use this view on a blocking
/// worker. It never queues nested Tokio filesystem jobs or exposes a raw file.
pub struct BlockingFile {
    pub(crate) inner: std::fs::File,
    pub(crate) location: FileLocation,
}

impl BlockingFile {
    /// Return metadata from this open descriptor, even if its path was
    /// replaced.
    pub fn metadata(&self) -> Result<std::fs::Metadata, FsError> {
        self.inner
            .metadata()
            .map_err(|e| self.location.error(Operation::Read, e))
    }

    /// Duplicate the descriptor for a native library that owns its readers.
    ///
    /// Both handles share one file position: seek before each read when they
    /// are used in turns, and do not use them at the same time.
    pub fn try_clone(&self) -> Result<Self, FsError> {
        Ok(Self {
            inner: self
                .inner
                .try_clone()
                .map_err(|e| self.location.error(Operation::Open, e))?,
            location: self.location.clone(),
        })
    }

    /// Read remaining bytes from the current position within a byte budget.
    ///
    /// Read at most one overflow byte, so file growth cannot cause an unbounded
    /// allocation. The handle remains available to the native callback.
    pub fn read_bounded(&mut self, max_bytes: usize) -> Result<Vec<u8>, FsError> {
        let limit = max_bytes
            .checked_add(1)
            .ok_or_else(|| FsError::InvalidRequest("read bound overflow".to_owned()))?;
        // bounded: the caller's limit and one byte needed to detect overflow.
        let mut bytes = Vec::with_capacity(max_bytes.min(64 * 1024));
        Read::by_ref(&mut self.inner)
            .take(limit as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| self.location.error(Operation::Read, e))?;
        if bytes.len() > max_bytes {
            let location = match &self.location {
                FileLocation::Named(path) => format!("file {}", path.display()),
                FileLocation::Anonymous(directory) => {
                    format!("anonymous file in {}", directory.display())
                }
            };
            return Err(FsError::InvalidRequest(format!(
                "{location} exceeds the {max_bytes} byte read bound"
            )));
        }
        Ok(bytes)
    }

    /// Read bounded UTF-8 text from the current position, retaining I/O
    /// context.
    pub fn read_string_bounded(&mut self, max_bytes: usize) -> Result<String, FsError> {
        String::from_utf8(self.read_bounded(max_bytes)?).map_err(|error| {
            self.location.error(
                Operation::Read,
                io::Error::new(io::ErrorKind::InvalidData, error),
            )
        })
    }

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
