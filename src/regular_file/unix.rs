//! Unix: `O_NOFOLLOW | O_NONBLOCK | O_NOCTTY`, then `fstat` on the descriptor.
use std::fs::{
    File,
    OpenOptions,
};
use std::io;
use std::os::unix::fs::OpenOptionsExt as _;

use rustix::fs::{
    OFlags,
    fcntl_getfl,
    fcntl_setfl,
};

use super::RegularFileOpen;

impl RegularFileOpen {
    /// Flags added to the read-only, close-on-exec open of the standard
    /// library: refuse a link in the last component, don't wait for a FIFO
    /// writer, and don't take a terminal as the controlling terminal.
    const OPEN_FLAGS: OFlags = OFlags::NOFOLLOW
        .union(OFlags::NONBLOCK)
        .union(OFlags::NOCTTY);

    pub(super) fn open_handle(&self) -> io::Result<File> {
        OpenOptions::new()
            .read(true)
            .custom_flags(Self::OPEN_FLAGS.bits() as i32)
            .open(&self.path)
    }

    /// Return the handle only when the descriptor is a regular file, with
    /// `O_NONBLOCK` cleared so later reads never depend on that flag.
    pub(super) fn admit(file: File) -> io::Result<Option<File>> {
        if !file.metadata()?.file_type().is_file() {
            return Ok(None);
        }
        let flags = fcntl_getfl(&file)?;
        fcntl_setfl(&file, flags.difference(OFlags::NONBLOCK))?;
        Ok(Some(file))
    }
}

#[cfg(test)]
mod tests {
    use rustix::fs::{
        OFlags,
        fcntl_getfl,
    };

    use super::RegularFileOpen;
    use crate::TempDir;

    #[tokio::test]
    async fn an_admitted_handle_is_in_blocking_mode() {
        let root = TempDir::create(std::env::temp_dir()).await.unwrap();
        let path = root.path().join("regular");
        crate::write_bytes(&path, b"content").await.unwrap();
        let request = RegularFileOpen::new(&path);
        let opened = request.open_handle().unwrap();
        assert!(fcntl_getfl(&opened).unwrap().contains(OFlags::NONBLOCK));
        let admitted = RegularFileOpen::admit(opened).unwrap().unwrap();
        assert!(!fcntl_getfl(&admitted).unwrap().contains(OFlags::NONBLOCK));
        drop(admitted);
        root.remove().await.unwrap();
    }
}
