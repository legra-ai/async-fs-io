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

#[test]
fn native_files_stream_with_one_blocking_worker() {
    use std::io::{
        Read,
        Seek,
        SeekFrom,
        Write,
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    runtime.block_on(async {
        let directory = TempDir::create(std::env::temp_dir()).await.unwrap();
        let source = directory.path().join("source");
        let target = directory.path().join("target");
        let content = vec![7_u8; 300_000];
        async_fs_io::write_bytes(&source, &content).await.unwrap();
        let copied = target.clone();
        tokio::time::timeout(
            std::time::Duration::from_secs(3),
            with_blocking_fs(move |fs| {
                let mut input = fs.open(&source)?;
                let mut output = fs.create_new(&target)?;
                std::io::copy(&mut input, &mut output).unwrap();
                output.flush().unwrap();
                let mut again = input.try_clone()?;
                again.seek(SeekFrom::Start(299_999)).unwrap();
                let mut last = Vec::new();
                input.read_to_end(&mut last).unwrap();
                assert_eq!(last, [7], "duplicates share one position");
                Ok::<_, FsError>(())
            }),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            async_fs_io::read_bounded(&copied, 400_000).await.unwrap(),
            content
        );
        directory.remove().await.unwrap();
    });
}

#[tokio::test]
async fn native_file_errors_name_the_path_and_never_overwrite() {
    let directory = TempDir::create(std::env::temp_dir()).await.unwrap();
    let path = directory.path().join("existing");
    async_fs_io::write_bytes(&path, b"kept").await.unwrap();
    let existing = path.clone();
    with_blocking_fs(move |fs| {
        let error = fs.create_new(&existing).err().unwrap();
        assert_eq!(error.kind(), Some(std::io::ErrorKind::AlreadyExists));
        let missing = existing.with_extension("missing");
        let error = fs.open(&missing).err().unwrap();
        assert_eq!(error.kind(), Some(std::io::ErrorKind::NotFound));
        assert!(error.to_string().contains("existing.missing"));
        Ok::<_, FsError>(())
    })
    .await
    .unwrap();
    assert_eq!(async_fs_io::read_bounded(&path, 4).await.unwrap(), b"kept");
    directory.remove().await.unwrap();
}
