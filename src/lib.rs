#![doc = include_str!("../README.md")]

//! Async-first filesystem primitives with explicit memory bounds.

mod async_file;
mod atomic;
mod blocking_directory;
mod blocking_file;
mod blocking_fs;
mod directory;
mod error;
mod file;
mod location;
mod lock;
mod open_options;
mod regular_file;
mod space;
mod temp;

pub use async_file::AsyncFile;
pub use atomic::{
    atomic_copy,
    atomic_write,
    atomic_write_string,
};
pub use blocking_directory::BlockingDirectory;
pub use blocking_file::BlockingFile;
pub use blocking_fs::{
    BlockingFs,
    with_blocking_fs,
};
pub use directory::{
    DirectoryEntry,
    DirectoryEntryKind,
    DirectoryReader,
    create_dir,
    ensure_dir,
    remove_dir,
    remove_dir_all,
    remove_dir_all_if_exists,
};
pub use error::{
    FsError,
    Operation,
};
pub use file::{
    canonicalize,
    copy,
    metadata,
    read_bounded,
    read_string_bounded,
    read_string_bounded_if_exists,
    remove_file,
    remove_if_exists,
    rename,
    set_permissions,
    symlink_metadata,
    try_exists,
    write_bytes,
};
pub use lock::{
    ExclusiveLock,
    acquire_exclusive_lock,
    acquire_exclusive_lock_wait,
};
pub use open_options::OpenOptions;
pub use space::FileSystemSpace;
pub use temp::{
    TempDir,
    TempFile,
};

#[cfg(test)]
mod tests;
