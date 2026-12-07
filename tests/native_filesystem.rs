//! Scoped native filesystem callbacks for synchronous library interfaces.
use async_fs_io::{
    FsError,
    TempDir,
    with_blocking_fs,
};

#[test]
fn native_callbacks_read_multiple_files_with_one_blocking_worker() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    runtime.block_on(async {
        let directory = TempDir::create(std::env::temp_dir()).await.unwrap();
        let path = directory.path().join("source");
        async_fs_io::write_bytes(&path, b"native input")
            .await
            .unwrap();
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(3),
            with_blocking_fs(move |fs| {
                assert_eq!(fs.read_bounded(&path, 12)?, b"native input");
                fs.read_string_bounded(&path, 12)
            }),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(result, "native input");
        directory.remove().await.unwrap();
    });
}

#[tokio::test]
async fn native_reads_enforce_bounds_and_preserve_io_failures() {
    let directory = TempDir::create(std::env::temp_dir()).await.unwrap();
    let path = directory.path().join("input");
    async_fs_io::write_bytes(&path, &[0xff, 0xfe])
        .await
        .unwrap();
    with_blocking_fs(move |fs| {
        assert!(matches!(
            fs.read_bounded(&path, 1),
            Err(FsError::InvalidRequest(_))
        ));
        assert!(matches!(
            fs.read_bounded(&path, usize::MAX),
            Err(FsError::InvalidRequest(_))
        ));
        let error = fs.read_string_bounded(&path, 2).unwrap_err();
        assert_eq!(error.kind(), Some(std::io::ErrorKind::InvalidData));
        let missing = path.with_extension("missing");
        let error = fs.read_bounded(&missing, 2).unwrap_err();
        assert_eq!(error.kind(), Some(std::io::ErrorKind::NotFound));
        assert!(error.raw_os_error().is_some());
        let error: std::io::Error = error.into();
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
        assert!(error.to_string().contains("input.missing"));
        Ok::<_, FsError>(())
    })
    .await
    .unwrap();
    directory.remove().await.unwrap();
}
