//! Native publication transactions keep filesystem work and leases in one job.
use async_fs_io::{
    DirectoryEntryKind,
    FsError,
    TempDir,
    with_blocking_fs,
};

#[test]
fn transaction_primitives_work_with_one_blocking_worker() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    runtime.block_on(async {
        let directory = TempDir::create(std::env::temp_dir()).await.unwrap();
        let root = directory.path().to_owned();
        with_blocking_fs(move |fs| {
            let root = fs.canonicalize(root)?;
            fs.ensure_dir(root.join("parent"))?;
            fs.create_dir(root.join("parent/child"))?;
            let path = root.join("parent/child/input");
            fs.write_bytes(&path, b"payload")?;
            assert!(fs.metadata(&path)?.is_file());
            assert!(!fs.symlink_metadata(&path)?.file_type().is_symlink());
            let request = root.join("request.tmp");
            fs.write_new_synced(&request, b"ticket")?;
            assert!(fs.write_new_synced(&request, b"overwrite").is_err());
            fs.rename(&request, root.join("request"))?;
            let lock = fs.acquire_exclusive_lock(root.join("publication.lock"))?;
            assert!(
                fs.acquire_exclusive_lock(root.join("publication.lock"))
                    .is_err()
            );
            fs.release_exclusive_lock(lock)?;
            let mut entries = fs.read_dir(root.join("parent/child"))?;
            let entry = entries.next().unwrap()?;
            assert_eq!(entry.kind(), DirectoryEntryKind::File);
            assert_eq!(entry.name().to_str(), Some("input"));
            assert!(entries.next().is_none());
            drop(entries);
            fs.remove_file(&path)?;
            fs.remove_dir_all(root.join("parent"))?;
            assert!(!fs.try_exists(&path)?);
            assert!(fs.remove_file(&path).is_err());
            Ok::<_, FsError>(())
        })
        .await
        .unwrap();
        directory.remove().await.unwrap();
    });
}

#[tokio::test]
async fn explicit_async_release_allows_another_owner() {
    let directory = TempDir::create(std::env::temp_dir()).await.unwrap();
    let path = directory.path().join("publication.lock");
    let first = async_fs_io::acquire_exclusive_lock(&path).await.unwrap();
    assert!(async_fs_io::acquire_exclusive_lock(&path).await.is_err());
    first.release().await.unwrap();
    let second = async_fs_io::acquire_exclusive_lock(&path).await.unwrap();
    second.release().await.unwrap();
    directory.remove().await.unwrap();
}

#[test]
fn native_commit_finishes_after_its_awaiter_is_aborted() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    runtime.block_on(async {
        let directory = TempDir::create(std::env::temp_dir()).await.unwrap();
        let root = directory.path().to_owned();
        async_fs_io::write_bytes(root.join("stage"), b"new")
            .await
            .unwrap();
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (finished_tx, finished_rx) = tokio::sync::oneshot::channel();
        let (continue_tx, continue_rx) = std::sync::mpsc::channel();
        let task = tokio::spawn(async move {
            with_blocking_fs(move |fs| {
                let lease = fs.acquire_exclusive_lock(root.join("publication.lock"))?;
                fs.write_new_synced(root.join("request"), b"ticket")?;
                started_tx.send(()).unwrap();
                continue_rx.recv().unwrap();
                fs.rename(root.join("stage"), root.join("published"))?;
                fs.release_exclusive_lock(lease)?;
                let _ = finished_tx.send(());
                Ok::<_, FsError>(())
            })
            .await
        });
        tokio::time::timeout(std::time::Duration::from_secs(3), started_rx)
            .await
            .unwrap()
            .unwrap();
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        continue_tx.send(()).unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(3), finished_rx)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            async_fs_io::read_bounded(directory.path().join("published"), 3)
                .await
                .unwrap(),
            b"new"
        );
        let next = async_fs_io::acquire_exclusive_lock(directory.path().join("publication.lock"))
            .await
            .unwrap();
        next.release().await.unwrap();
        directory.remove().await.unwrap();
    });
}
