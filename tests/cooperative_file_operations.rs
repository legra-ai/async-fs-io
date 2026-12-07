//! Cooperative locking and bounded operations on an already open native handle.
use std::io::SeekFrom;
use std::time::Duration;

use async_fs_io::{
    AsyncFile,
    FsError,
    TempDir,
};

#[tokio::test]
async fn native_metadata_describes_the_open_handle_after_path_replacement() {
    let root = TempDir::create(std::env::temp_dir()).await.unwrap();
    let path = root.path().join("original");
    async_fs_io::write_bytes(&path, b"old").await.unwrap();
    let file = AsyncFile::open(&path).await.unwrap();
    async_fs_io::rename(&path, root.path().join("moved"))
        .await
        .unwrap();
    async_fs_io::write_bytes(&path, b"new replacement")
        .await
        .unwrap();
    let length = file
        .with_blocking_io(|file| Ok::<_, FsError>(file.metadata()?.len()))
        .await
        .unwrap();
    assert_eq!(length, 3);
    root.remove().await.unwrap();
}

#[tokio::test]
async fn native_bounded_text_reads_start_at_the_current_position() {
    let mut file = AsyncFile::anonymous(std::env::temp_dir()).await.unwrap();
    file.write_all(b"prefixdata").await.unwrap();
    file.seek(SeekFrom::Start(6)).await.unwrap();
    let text = file
        .with_blocking_io(|file| file.read_string_bounded(4))
        .await
        .unwrap();
    assert_eq!(text, "data");
}

#[tokio::test]
async fn native_bounded_text_reads_reject_oversize_and_invalid_utf8() {
    let mut file = AsyncFile::anonymous(std::env::temp_dir()).await.unwrap();
    file.write_all(b"too long").await.unwrap();
    file.seek(SeekFrom::Start(0)).await.unwrap();
    let error = file
        .with_blocking_io(|file| file.read_string_bounded(3))
        .await
        .unwrap_err();
    assert!(matches!(error, FsError::InvalidRequest(_)));
    let mut file = AsyncFile::anonymous(std::env::temp_dir()).await.unwrap();
    file.write_all(&[0xff]).await.unwrap();
    file.seek(SeekFrom::Start(0)).await.unwrap();
    let error = file
        .with_blocking_io(|file| file.read_string_bounded(1))
        .await
        .unwrap_err();
    assert_eq!(error.kind(), Some(std::io::ErrorKind::InvalidData));
}

#[test]
fn cooperative_lock_waiting_does_not_block_the_only_file_worker() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .unwrap()
        .block_on(async {
            let root = TempDir::create(std::env::temp_dir()).await.unwrap();
            let path = root.path().join("lease");
            let owner = async_fs_io::acquire_exclusive_lock(&path).await.unwrap();
            let mut waiter = tokio::spawn(async_fs_io::acquire_exclusive_lock_wait(path));
            assert!(
                tokio::time::timeout(Duration::from_millis(40), &mut waiter)
                    .await
                    .is_err()
            );
            tokio::time::timeout(Duration::from_secs(3), owner.release())
                .await
                .unwrap()
                .unwrap();
            let next = tokio::time::timeout(Duration::from_secs(3), waiter)
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            next.release().await.unwrap();
            root.remove().await.unwrap();
        });
}

#[tokio::test]
async fn cancelling_a_lock_waiter_does_not_keep_a_lease() {
    let root = TempDir::create(std::env::temp_dir()).await.unwrap();
    let path = root.path().join("lease");
    let owner = async_fs_io::acquire_exclusive_lock(&path).await.unwrap();
    let mut waiter = tokio::spawn(async_fs_io::acquire_exclusive_lock_wait(path.clone()));
    assert!(
        tokio::time::timeout(Duration::from_millis(40), &mut waiter)
            .await
            .is_err()
    );
    waiter.abort();
    assert!(waiter.await.unwrap_err().is_cancelled());
    owner.release().await.unwrap();
    let next = async_fs_io::acquire_exclusive_lock(&path).await.unwrap();
    next.release().await.unwrap();
    root.remove().await.unwrap();
}

#[tokio::test]
async fn lock_waiting_returns_non_contention_errors_immediately() {
    let root = TempDir::create(std::env::temp_dir()).await.unwrap();
    let error = tokio::time::timeout(
        Duration::from_secs(3),
        async_fs_io::acquire_exclusive_lock_wait(root.path().join("missing-parent/lease")),
    )
    .await
    .unwrap()
    .unwrap_err();
    root.remove().await.unwrap();
    assert_eq!(error.kind(), Some(std::io::ErrorKind::NotFound));
}
