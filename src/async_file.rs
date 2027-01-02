//! Async low-level file handle.

use std::io::SeekFrom;
use std::path::{
    Path,
    PathBuf,
};
use std::pin::Pin;
use std::task::{
    Context,
    Poll,
};

use tokio::io::{
    AsyncRead,
    AsyncReadExt,
    AsyncSeek,
    AsyncSeekExt,
    AsyncWrite,
    AsyncWriteExt,
    ReadBuf,
};

use crate::location::FileLocation;
use crate::{
    FsError,
    Operation,
};

/// A file handle whose open, read, write, seek, flush, and metadata operations
/// are all asynchronous.
pub struct AsyncFile {
    inner: tokio::fs::File,
    location: FileLocation,
}

impl AsyncFile {
    /// Consume this handle in one blocking job for a synchronous native
    /// library.
    ///
    /// Pending async operations finish before the job starts. The callback
    /// borrows a native file view; neither it nor the raw OS handle can escape.
    /// All callback I/O executes directly in this job, so a runtime with one
    /// blocking worker cannot deadlock waiting for nested filesystem jobs.
    /// Cancellation does not interrupt an already running native callback.
    ///
    /// ```compile_fail
    /// # async fn example(file: async_fs_io::AsyncFile) {
    /// let escaped = file.with_blocking_io(|file| {
    ///     Ok::<_, async_fs_io::FsError>(file)
    /// }).await;
    /// # }
    /// ```
    pub async fn with_blocking_io<T, E>(
        self,
        operation: impl FnOnce(&mut crate::BlockingFile) -> Result<T, E> + Send + 'static,
    ) -> Result<T, E>
    where
        T: Send + 'static,
        E: From<FsError> + Send + 'static,
    {
        let inner = self.inner.into_std().await;
        let location = self.location;
        tokio::task::spawn_blocking(move || {
            let mut file = crate::BlockingFile { inner, location };
            operation(&mut file)
        })
        .await
        .map_err(|source| E::from(FsError::BlockingTask { source }))?
    }

    pub(crate) fn from_inner(inner: tokio::fs::File, path: PathBuf) -> Self {
        Self {
            inner,
            location: FileLocation::Named(path),
        }
    }

    /// Create a readable, writable anonymous spool in an existing directory.
    ///
    /// Creation runs on a blocking worker using the platform's anonymous
    /// temporary-file primitive. The OS removes the file when its last handle
    /// closes, including when an awaiting task is cancelled. No async cleanup
    /// future or named-file destructor is required. See
    /// [`tempfile::tempfile_in`].
    pub async fn anonymous(directory: impl AsRef<Path>) -> Result<Self, FsError> {
        let directory = directory.as_ref().to_owned();
        let location = FileLocation::Anonymous(directory.clone());
        let file = tokio::task::spawn_blocking(move || tempfile::tempfile_in(directory))
            .await
            .map_err(|error| location.error(Operation::Open, std::io::Error::other(error)))?
            .map_err(|error| location.error(Operation::Open, error))?;
        Ok(Self {
            inner: tokio::fs::File::from_std(file),
            location,
        })
    }

    /// Open an existing file for reading.
    pub async fn open(path: impl AsRef<Path>) -> Result<Self, FsError> {
        let path = path.as_ref().to_owned();
        let inner = tokio::fs::File::open(&path)
            .await
            .map_err(|error| FsError::io(Operation::Read, &path, error))?;
        Ok(Self::from_inner(inner, path))
    }

    /// Open an existing file for reading, only if it is a regular file.
    ///
    /// The last component of `path` is never followed when it is a symbolic
    /// link, and the call never waits for the other end of a FIFO. The file
    /// type is read from the opened handle, never from the path, so replacing
    /// the file between a look and the open cannot yield a handle to anything
    /// but a regular file.
    ///
    /// A symbolic link (also a dangling one or one to a regular file), a
    /// directory, a FIFO, a socket, a device, and on Windows every reparse
    /// point (file or directory symbolic link, junction, any other tag) are
    /// refused with [`FsError::NotRegularFile`]. A path that does not exist is
    /// the usual [`FsError::Io`] with [`std::io::ErrorKind::NotFound`].
    ///
    /// Only the last component is protected. Symbolic links in earlier
    /// components are followed as in [`AsyncFile::open`]; an open that allows
    /// no link anywhere in the path (`openat2` with `RESOLVE_NO_SYMLINKS`) is
    /// not what this function does. A refused device or Windows named pipe is
    /// opened and closed again, which the other side can see.
    ///
    /// # Platform behavior
    ///
    /// Unix opens with `O_RDONLY | O_NOFOLLOW | O_NONBLOCK | O_NOCTTY |
    /// O_CLOEXEC` and then reads the type with `fstat`.
    /// [open(2)](https://man7.org/linux/man-pages/man2/open.2.html) fails with
    /// `ELOOP` when "the trailing component (i.e., basename) of path is a
    /// symbolic link" and adds that "symbolic links in earlier components of
    /// the pathname will still be followed".
    /// [POSIX `open`](https://pubs.opengroup.org/onlinepubs/9799919799/functions/open.html)
    /// rules that for a FIFO with `O_NONBLOCK` set "an open() for reading-only
    /// shall return without delay". `O_NONBLOCK` is cleared again on the
    /// admitted handle: open(2) says the flag "has no effect for regular
    /// files", and also that "applications should not depend upon blocking
    /// behavior when specifying this flag for regular files".
    ///
    /// Windows opens with `FILE_FLAG_OPEN_REPARSE_POINT` and without
    /// `FILE_FLAG_BACKUP_SEMANTICS`, then requires `GetFileType` to report
    /// `FILE_TYPE_DISK` and the handle's attributes to carry neither
    /// `FILE_ATTRIBUTE_REPARSE_POINT` nor `FILE_ATTRIBUTE_DIRECTORY`.
    /// [CreateFileW](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew)
    /// states that with the first flag "normal reparse point processing will
    /// not occur" and "the handle returned is a handle to the symbolic link",
    /// and of the second that "you must set this flag to obtain a handle to a
    /// directory", so a directory and a link or junction to one fail to open.
    /// The open also asks for the `SECURITY_IDENTIFICATION` level, because the
    /// path can name a pipe, which is refused only after the open: the
    /// [standard library](https://doc.rust-lang.org/std/os/windows/fs/trait.OpenOptionsExt.html#tymethod.security_qos_flags)
    /// warns that otherwise "a malicious program can gain the elevated
    /// privileges of a privileged Rust process", and at this
    /// [impersonation level](https://learn.microsoft.com/en-us/windows/win32/secauthz/impersonation-levels)
    /// the server "can get the identity and privileges of the client, but
    /// cannot impersonate the client". That holds for the server of a pipe on
    /// the same computer. For a pipe on another computer Windows ignores this
    /// level. Refuse network paths (`\\server\...`) yourself if the path comes
    /// from outside. The flag that carries the level has the value of
    /// `FILE_FLAG_OPEN_NO_RECALL`, so a file in remote storage is read there
    /// and is not moved back to local storage.
    ///
    /// Every reparse point includes files that look ordinary: a file on a
    /// volume with data deduplication, and a file of a cloud folder that shows
    /// as a reparse point, are refused too. On Unix a path that ends in a
    /// slash, such as `file/` or `link/`, is an [`FsError::Io`] from the
    /// operating system and not [`FsError::NotRegularFile`]; a link is not
    /// followed that way either.
    ///
    /// # Errors
    ///
    /// [`FsError::NotRegularFile`] as described above; [`FsError::Io`] with
    /// [`Operation::Open`] for every other operating-system failure. When the
    /// open itself fails, the choice between these two errors looks at the
    /// path, so a file replaced at that moment can be reported either way. No
    /// handle is returned in either case.
    pub async fn open_regular(path: impl AsRef<Path>) -> Result<Self, FsError> {
        crate::regular_file::RegularFileOpen::new(path.as_ref())
            .open()
            .await
    }

    /// Open an existing file, returning `None` when it does not exist.
    pub async fn open_if_exists(path: impl AsRef<Path>) -> Result<Option<Self>, FsError> {
        let path = path.as_ref().to_owned();
        match tokio::fs::File::open(&path).await {
            Ok(inner) => Ok(Some(Self::from_inner(inner, path))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(FsError::io(Operation::Read, &path, error)),
        }
    }

    /// Create or truncate a file for writing.
    pub async fn create(path: impl AsRef<Path>) -> Result<Self, FsError> {
        let path = path.as_ref().to_owned();
        let inner = tokio::fs::File::create(&path)
            .await
            .map_err(|error| FsError::io(Operation::Write, &path, error))?;
        Ok(Self::from_inner(inner, path))
    }

    /// Create a new file, failing if it already exists.
    pub async fn create_new(path: impl AsRef<Path>) -> Result<Self, FsError> {
        let path = path.as_ref().to_owned();
        let inner = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .await
            .map_err(|error| FsError::io(Operation::Write, &path, error))?;
        Ok(Self::from_inner(inner, path))
    }

    /// Open a file for appending, creating it when needed.
    pub async fn open_append(path: impl AsRef<Path>) -> Result<Self, FsError> {
        let path = path.as_ref().to_owned();
        let inner = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .read(true)
            .open(&path)
            .await
            .map_err(|error| FsError::io(Operation::Write, &path, error))?;
        Ok(Self::from_inner(inner, path))
    }

    /// Open a file for writing and position it at its current end.
    pub async fn open_write_at_end(path: impl AsRef<Path>) -> Result<Self, FsError> {
        let path = path.as_ref().to_owned();
        let mut inner = tokio::fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&path)
            .await
            .map_err(|error| FsError::io(Operation::Write, &path, error))?;
        inner
            .seek(SeekFrom::End(0))
            .await
            .map_err(|error| FsError::io(Operation::Write, &path, error))?;
        Ok(Self::from_inner(inner, path))
    }

    /// Read exactly the requested number of bytes.
    pub async fn read_exact(&mut self, buffer: &mut [u8]) -> Result<(), FsError> {
        self.inner
            .read_exact(buffer)
            .await
            .map(|_| ())
            .map_err(|error| self.location.error(Operation::Read, error))
    }

    /// Write all bytes in `buffer`.
    pub async fn write_all(&mut self, buffer: &[u8]) -> Result<(), FsError> {
        self.inner
            .write_all(buffer)
            .await
            .map_err(|error| self.location.error(Operation::Write, error))
    }

    /// Flush buffered bytes to the operating system.
    pub async fn flush(&mut self) -> Result<(), FsError> {
        self.inner
            .flush()
            .await
            .map_err(|error| self.location.error(Operation::Write, error))
    }

    /// Flush file contents and metadata to stable storage.
    pub async fn sync_all(&self) -> Result<(), FsError> {
        self.inner
            .sync_all()
            .await
            .map_err(|error| self.location.error(Operation::Write, error))
    }

    /// Flush file contents to stable storage using the platform's data-sync
    /// operation.
    pub async fn sync_data(&self) -> Result<(), FsError> {
        self.inner
            .sync_data()
            .await
            .map_err(|error| self.location.error(Operation::Write, error))
    }

    /// Seek to a position and return the new offset.
    pub async fn seek(&mut self, position: SeekFrom) -> Result<u64, FsError> {
        self.inner
            .seek(position)
            .await
            .map_err(|error| self.location.error(Operation::Read, error))
    }

    /// Return the current stream position.
    pub async fn stream_position(&mut self) -> Result<u64, FsError> {
        self.seek(SeekFrom::Current(0)).await
    }

    /// Return metadata for the open file.
    pub async fn metadata(&self) -> Result<std::fs::Metadata, FsError> {
        self.inner
            .metadata()
            .await
            .map_err(|error| self.location.error(Operation::Read, error))
    }

    /// Change the file length.
    pub async fn set_len(&self, length: u64) -> Result<(), FsError> {
        self.inner
            .set_len(length)
            .await
            .map_err(|error| self.location.error(Operation::Write, error))
    }

    /// Return the pathname for a named handle, or `None` for an anonymous file.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.location.path()
    }
}

impl AsyncRead for AsyncFile {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_read(context, buffer)
    }
}

impl AsyncWrite for AsyncFile {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(context, buffer)
    }

    fn poll_flush(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(context)
    }

    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(context)
    }
}

impl AsyncSeek for AsyncFile {
    fn start_seek(mut self: Pin<&mut Self>, position: SeekFrom) -> std::io::Result<()> {
        Pin::new(&mut self.inner).start_seek(position)
    }

    fn poll_complete(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<u64>> {
        Pin::new(&mut self.inner).poll_complete(context)
    }
}
