//! Native-library file boundary regressions.
use std::io::{
    Read,
    Seek,
    SeekFrom,
    Write,
};

use async_fs_io::{
    AsyncFile,
    FsError,
};

#[test]
fn native_file_io_uses_one_blocking_worker() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    runtime.block_on(async {
        let file = AsyncFile::anonymous(std::env::temp_dir()).await.unwrap();
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(3),
            file.with_blocking_io(|file| {
                file.write_all(b"native parser input").unwrap();
                file.sync_all()?;
                file.seek(SeekFrom::Start(0)).unwrap();
                let mut bytes = [0_u8; 19];
                file.read_exact(&mut bytes).unwrap();
                Ok::<_, FsError>(bytes)
            }),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(&result, b"native parser input");
    });
}

#[tokio::test]
async fn callback_panics_are_typed_errors() {
    let file = AsyncFile::anonymous(std::env::temp_dir()).await.unwrap();
    let error = file
        .with_blocking_io::<(), FsError>(|_| panic!("native failure"))
        .await
        .unwrap_err();
    assert!(matches!(error, FsError::BlockingTask { source } if source.is_panic()));
}

#[tokio::test]
async fn pending_async_writes_finish_before_native_reads() {
    let mut file = AsyncFile::anonymous(std::env::temp_dir()).await.unwrap();
    tokio::io::AsyncWriteExt::write_all(&mut file, b"pending")
        .await
        .unwrap();
    let bytes = file
        .with_blocking_io(|file| {
            file.seek(SeekFrom::Start(0)).unwrap();
            let mut bytes = [0_u8; 7];
            file.read_exact(&mut bytes).unwrap();
            Ok::<_, FsError>(bytes)
        })
        .await
        .unwrap();
    assert_eq!(&bytes, b"pending");
}

#[tokio::test]
async fn native_io_errors_retain_location_and_kind() {
    let directory = async_fs_io::TempDir::create(std::env::temp_dir())
        .await
        .unwrap();
    let path = directory.path().join("readonly");
    async_fs_io::write_bytes(&path, b"data").await.unwrap();
    let file = AsyncFile::open(&path).await.unwrap();
    let error = file
        .with_blocking_io(|file| Ok::<_, FsError>(file.write(b"x").unwrap_err()))
        .await
        .unwrap();
    let context = error.get_ref().unwrap().downcast_ref::<FsError>().unwrap();
    assert_eq!(context.kind(), Some(error.kind()));
    assert!(matches!(context, FsError::Io { path: actual, .. } if actual == &path));
    assert!(context.raw_os_error().is_some());
    directory.remove().await.unwrap();
}
