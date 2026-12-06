//! Public-API integration test: atomic writes land whole and temporary
//! directories clean up, from the shipped crate.

use async_fs_io::{
    TempDir,
    atomic_write_string,
    read_string_bounded,
};

#[tokio::test]
async fn atomic_string_write_round_trips() {
    let root = tempfile::tempdir().expect("scratch root");
    let dir = TempDir::create(root.path()).await.expect("temp dir");
    let target = dir.path().join("config.toml");
    atomic_write_string(&target, "answer = 42\n")
        .await
        .expect("write");
    assert_eq!(
        read_string_bounded(&target, 1024).await.expect("read"),
        "answer = 42\n"
    );
    let path = dir.path().to_path_buf();
    dir.remove().await.expect("remove");
    assert!(!path.exists(), "temporary directory is removed explicitly");
}

#[tokio::test]
async fn rename_failure_preserves_the_os_error_and_destination() {
    let root = TempDir::create(std::env::temp_dir()).await.unwrap();
    let destination = root.path().join("target");
    let error = async_fs_io::rename(root.path().join("missing"), &destination)
        .await
        .unwrap_err();
    assert_eq!(error.kind(), Some(std::io::ErrorKind::NotFound));
    assert!(error.raw_os_error().is_some());
    match error {
        async_fs_io::FsError::Io {
            path, operation, ..
        } => {
            assert_eq!(path, destination);
            assert_eq!(operation, async_fs_io::Operation::Write);
        }
        other => panic!("expected OS error: {other}"),
    }
    root.remove().await.unwrap();
}

#[tokio::test]
async fn lock_open_failure_retains_its_original_error_kind() {
    let root = TempDir::create(std::env::temp_dir()).await.unwrap();
    let error = async_fs_io::acquire_exclusive_lock(root.path().join("missing/lock"))
        .await
        .unwrap_err();
    assert_eq!(error.kind(), Some(std::io::ErrorKind::NotFound));
    assert!(error.raw_os_error().is_some());
    root.remove().await.unwrap();
}

#[tokio::test]
async fn atomic_rename_failure_retains_its_error_after_cleanup() {
    let root = TempDir::create(std::env::temp_dir()).await.unwrap();
    let error = atomic_write_string(root.path(), "cannot replace a directory")
        .await
        .unwrap_err();
    assert!(error.kind().is_some());
    assert!(error.raw_os_error().is_some());
    let mut entries = async_fs_io::DirectoryReader::open(root.path().parent().unwrap())
        .await
        .unwrap();
    let prefix = format!(
        "{}.tmp.",
        root.path().file_name().unwrap().to_string_lossy()
    );
    while let Some(entry) = entries.next().await.unwrap() {
        assert!(!entry.name().to_string_lossy().starts_with(&prefix));
    }
    root.remove().await.unwrap();
}
