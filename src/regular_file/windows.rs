//! Windows: `FILE_FLAG_OPEN_REPARSE_POINT`, then the handle's type and
//! attributes.
use std::fs::{
    File,
    OpenOptions,
};
use std::io;
use std::os::windows::fs::{
    MetadataExt as _,
    OpenOptionsExt as _,
};
use std::os::windows::io::AsRawHandle as _;

use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_TYPE_DISK,
    GetFileType,
    SECURITY_IDENTIFICATION,
};

use super::RegularFileOpen;

impl RegularFileOpen {
    /// Attributes that no admitted handle carries. Every reparse tag is
    /// refused, not only symbolic links and junctions: the handle is to the
    /// reparse point itself, whose data is not the file's content.
    const REFUSED_ATTRIBUTES: u32 = FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY;

    /// Open the last component itself. Without `FILE_FLAG_BACKUP_SEMANTICS`
    /// a directory, and a link or junction to one, fail to open, and no
    /// backup privilege overrides the file's security checks.
    ///
    /// The path can name a pipe, which is refused only after this open. The
    /// identification level lets the server of a pipe on the same computer
    /// see who opened it but not act with the rights of this process; for a
    /// pipe on another computer Windows ignores the level. The standard
    /// library adds
    /// `SECURITY_SQOS_PRESENT`, which has the value of
    /// `FILE_FLAG_OPEN_NO_RECALL`: a file in remote storage is read from
    /// there and is not moved back to local storage.
    pub(super) fn open_handle(&self) -> io::Result<File> {
        OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(&self.path)
    }

    /// Return the handle only when it is a disk file that is neither a
    /// reparse point nor a directory.
    pub(super) fn admit(file: File) -> io::Result<Option<File>> {
        // SAFETY: the handle is open and owned by `file` for the whole call,
        // and `GetFileType` only reads it.
        let kind = unsafe { GetFileType(file.as_raw_handle() as _) };
        if kind != FILE_TYPE_DISK {
            // Consoles and `NUL` are character files, pipes are pipes.
            return Ok(None);
        }
        let attributes = file.metadata()?.file_attributes();
        Ok((attributes & Self::REFUSED_ATTRIBUTES == 0).then_some(file))
    }
}

#[cfg(test)]
mod tests;
