//! Directory ownership ends without filesystem work in the caller's Drop.
use std::path::Path;
use std::time::Duration;

use async_fs_io::{
    FsError,
    Operation,
    TempDir,
};

// Windows can deny a metadata request on a delete-pending directory.
// Observe its name in the parent without opening or following the entry.
async fn entry_present(path: &Path) -> bool {
    let mut parent = tokio::fs::read_dir(path.parent().unwrap()).await.unwrap();
    while let Some(entry) = parent.next_entry().await.unwrap() {
        if entry.file_name() == path.file_name().unwrap() {
            return true;
        }
    }
    false
}

async fn removed(path: &Path) -> bool {
    let result = tokio::time::timeout(Duration::from_secs(3), async {
        while entry_present(path).await {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    if result.is_err() {
        async_fs_io::remove_dir_all(path).await.unwrap();
    }
    result.is_ok()
}

#[tokio::test]
async fn dropping_a_directory_requests_asynchronous_cleanup() {
    let directory = TempDir::create(std::env::temp_dir()).await.unwrap();
    let path = directory.path().to_owned();
    drop(directory);
    assert!(
        removed(&path).await,
        "dropping the directory leaked its tree"
    );
}

#[tokio::test]
async fn cancelling_an_unpolled_removal_still_cleans_the_directory() {
    let directory = TempDir::create(std::env::temp_dir()).await.unwrap();
    let path = directory.path().to_owned();
    let task = tokio::spawn(async move { directory.remove().await });
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert!(
        removed(&path).await,
        "cancelled removal leaked its directory"
    );
}

#[test]
fn a_directory_can_be_dropped_outside_its_creating_runtime() {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<TempDir>();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    let directory = runtime
        .block_on(TempDir::create(std::env::temp_dir()))
        .unwrap();
    let path = directory.path().to_owned();
    std::thread::spawn(move || drop(directory)).join().unwrap();
    assert!(
        runtime.block_on(removed(&path)),
        "directory dropped outside runtime was not cleaned"
    );
}

#[tokio::test]
async fn awaited_cleanup_preserves_the_removal_error() {
    let directory = TempDir::create(std::env::temp_dir()).await.unwrap();
    let path = directory.path().to_owned();
    async_fs_io::remove_dir_all(&path).await.unwrap();
    async_fs_io::write_bytes(&path, b"not a directory")
        .await
        .unwrap();
    let error = directory.remove().await.unwrap_err();
    async_fs_io::remove_file(&path).await.unwrap();
    assert!(
        matches!(error, FsError::Io { operation: Operation::Directory, path: actual, .. } if actual == path)
    );
}

#[tokio::test]
async fn a_private_directory_carries_its_prefix_and_rejects_paths() {
    let directory = TempDir::create_private(std::env::temp_dir(), "example-")
        .await
        .unwrap();
    let name = directory.path().file_name().unwrap().to_str().unwrap();
    assert!(name.starts_with("example-"), "{name}");
    let path = directory.path().to_owned();
    directory.remove().await.unwrap();
    assert!(!async_fs_io::try_exists(&path).await.unwrap());
    for prefix in ["../escape-", "nested/"] {
        let error = TempDir::create_private(std::env::temp_dir(), prefix)
            .await
            .err()
            .unwrap();
        assert!(matches!(error, FsError::InvalidRequest(_)), "{error}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_dangling_entry_is_not_a_removed_directory() {
    let parent = TempDir::create(std::env::temp_dir()).await.unwrap();
    let path = parent.path().join("dangling");
    tokio::fs::symlink(parent.path().join("missing"), &path)
        .await
        .unwrap();
    let observed = entry_present(&path).await;
    parent.remove().await.unwrap();
    assert!(observed, "the directory entry was still present");
}
