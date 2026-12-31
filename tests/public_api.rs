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

#[tokio::test]
async fn exclusive_directory_creation_reports_collisions() {
    let root = TempDir::create(std::env::temp_dir()).await.unwrap();
    let child = root.path().join("child");
    async_fs_io::create_dir(&child).await.unwrap();
    let error = async_fs_io::create_dir(&child).await.unwrap_err();
    assert_eq!(error.kind(), Some(std::io::ErrorKind::AlreadyExists));
    async_fs_io::remove_dir(&child).await.unwrap();
    let error = async_fs_io::remove_dir(&child).await.unwrap_err();
    assert_eq!(error.kind(), Some(std::io::ErrorKind::NotFound));
    root.remove().await.unwrap();
}

#[tokio::test]
async fn async_file_supports_explicit_options_and_async_seek() {
    use tokio::io::{
        AsyncReadExt,
        AsyncSeekExt,
    };
    let root = TempDir::create(std::env::temp_dir()).await.unwrap();
    let path = root.path().join("data");
    let mut file = async_fs_io::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .await
        .unwrap();
    assert_eq!(file.path(), Some(path.as_path()));
    file.write_all(b"abc").await.unwrap();
    AsyncSeekExt::rewind(&mut file).await.unwrap();
    let mut bytes = [0; 3];
    AsyncReadExt::read_exact(&mut file, &mut bytes)
        .await
        .unwrap();
    assert_eq!(&bytes, b"abc");
    let error = async_fs_io::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .await
        .err()
        .expect("exclusive creation must fail");
    assert_eq!(error.kind(), Some(std::io::ErrorKind::AlreadyExists));
    drop(file);
    root.remove().await.unwrap();
}

#[tokio::test]
async fn filesystem_primitives_preserve_metadata_and_strict_removal() {
    let root = TempDir::create(std::env::temp_dir()).await.unwrap();
    let source = root.path().join("source");
    async_fs_io::write_bytes(&source, b"abc").await.unwrap();
    let target = root.path().join("target");
    assert_eq!(async_fs_io::copy(&source, &target).await.unwrap(), 3);
    let metadata = async_fs_io::metadata(&target).await.unwrap();
    assert!(metadata.is_file());
    assert_eq!(metadata.len(), 3);
    let missing = root.path().join("missing");
    let error = async_fs_io::remove_dir_all(&missing).await.unwrap_err();
    assert_eq!(error.kind(), Some(std::io::ErrorKind::NotFound));
    async_fs_io::remove_dir_all_if_exists(&missing)
        .await
        .unwrap();
    root.remove().await.unwrap();
}

#[tokio::test]
async fn anonymous_spools_round_trip_without_leaving_a_named_file() {
    let root = TempDir::create(std::env::temp_dir()).await.unwrap();
    let mut file = async_fs_io::AsyncFile::anonymous(root.path())
        .await
        .unwrap();
    assert!(file.path().is_none());
    file.write_all(b"spooled RDF").await.unwrap();
    file.flush().await.unwrap();
    file.seek(std::io::SeekFrom::Start(0)).await.unwrap();
    let mut bytes = [0; 11];
    file.read_exact(&mut bytes).await.unwrap();
    assert_eq!(&bytes, b"spooled RDF");
    drop(file);
    let mut entries = async_fs_io::DirectoryReader::open(root.path())
        .await
        .unwrap();
    assert!(entries.next().await.unwrap().is_none());
    root.remove().await.unwrap();
}

#[tokio::test]
async fn anonymous_spool_errors_identify_the_directory_without_inventing_a_path() {
    let root = TempDir::create(std::env::temp_dir()).await.unwrap();
    let missing = root.path().join("missing");
    let error = async_fs_io::AsyncFile::anonymous(&missing)
        .await
        .err()
        .unwrap();
    assert_eq!(error.kind(), Some(std::io::ErrorKind::NotFound));
    assert!(error.raw_os_error().is_some());
    match error {
        async_fs_io::FsError::AnonymousIo { directory, .. } => assert_eq!(directory, missing),
        other => panic!("expected anonymous file error: {other}"),
    }
    root.remove().await.unwrap();
}

#[tokio::test]
async fn cancelling_a_spool_consumer_does_not_leave_a_temporary_file() {
    let root = TempDir::create(std::env::temp_dir()).await.unwrap();
    let directory = root.path().to_owned();
    let (ready, created) = tokio::sync::oneshot::channel();
    let consumer = tokio::spawn(async move {
        let mut file = async_fs_io::AsyncFile::anonymous(directory).await.unwrap();
        file.write_all(b"partial download").await.unwrap();
        file.flush().await.unwrap();
        ready.send(()).unwrap();
        std::future::pending::<()>().await;
        drop(file);
    });
    created.await.unwrap();
    consumer.abort();
    assert!(consumer.await.unwrap_err().is_cancelled());
    let mut entries = async_fs_io::DirectoryReader::open(root.path())
        .await
        .unwrap();
    assert!(entries.next().await.unwrap().is_none());
    root.remove().await.unwrap();
}

#[tokio::test]
async fn the_space_of_a_filesystem_is_read_through_any_existing_path_on_it() {
    let root = TempDir::create(std::env::temp_dir()).await.unwrap();
    let file = root.path().join("file");
    async_fs_io::write_bytes(&file, b"content").await.unwrap();
    let space = async_fs_io::FileSystemSpace::of(root.path()).await.unwrap();
    assert!(space.total_bytes() > 0);
    assert!(space.available_bytes() <= space.total_bytes());
    let of_file = async_fs_io::FileSystemSpace::of(&file).await.unwrap();
    assert_eq!(of_file.total_bytes(), space.total_bytes());

    let missing = root.path().join("missing");
    let error = async_fs_io::FileSystemSpace::of(&missing)
        .await
        .unwrap_err();
    assert_eq!(error.kind(), Some(std::io::ErrorKind::NotFound));
    root.remove().await.unwrap();
}
