//! `AsyncFile::open_regular` admits a regular file and refuses every other
//! kind of entry, without following the last component and without waiting.
mod regular_file;

use std::time::Duration;

use async_fs_io::{
    AsyncFile,
    FsError,
    Operation,
};
use regular_file::{
    Fixture,
    assert_refused,
    open_in_time,
    run_bounded,
};

const TEST_LIMIT: Duration = Duration::from_secs(60);

#[test]
fn a_regular_file_opens_and_reads() {
    run_bounded(TEST_LIMIT, async {
        let fixture = Fixture::create().await;
        let path = fixture.regular("regular", b"content").await;
        let mut file = open_in_time(&path).await.unwrap();
        assert_eq!(file.path(), Some(path.as_path()));
        assert!(file.metadata().await.unwrap().is_file());
        let mut bytes = [0_u8; 7];
        file.read_exact(&mut bytes).await.unwrap();
        assert_eq!(&bytes, b"content");
        drop(file);
        fixture.remove().await;
    });
}

#[test]
fn a_symbolic_link_to_a_regular_file_is_refused() {
    run_bounded(TEST_LIMIT, async {
        let fixture = Fixture::create().await;
        let target = fixture.regular("target", b"content").await;
        let link = fixture.file_link("link", &target).await;
        // The ordinary open follows the link, so the refusal is the new rule.
        assert!(AsyncFile::open(&link).await.is_ok());
        assert_refused(&link).await;
        fixture.remove().await;
    });
}

#[test]
fn a_dangling_symbolic_link_is_refused() {
    run_bounded(TEST_LIMIT, async {
        let fixture = Fixture::create().await;
        let link = fixture.file_link("dangling", &fixture.path("absent")).await;
        assert_refused(&link).await;
        fixture.remove().await;
    });
}

#[test]
fn a_directory_is_refused() {
    run_bounded(TEST_LIMIT, async {
        let fixture = Fixture::create().await;
        let directory = fixture.directory("directory").await;
        assert_refused(&directory).await;
        fixture.remove().await;
    });
}

#[test]
fn a_symbolic_link_to_a_directory_is_refused() {
    run_bounded(TEST_LIMIT, async {
        let fixture = Fixture::create().await;
        let directory = fixture.directory("directory").await;
        let link = fixture.directory_link("link", &directory).await;
        assert_refused(&link).await;
        fixture.remove().await;
    });
}

#[test]
fn a_missing_path_is_the_usual_not_found_error() {
    run_bounded(TEST_LIMIT, async {
        let fixture = Fixture::create().await;
        let missing = fixture.path("missing");
        let error = open_in_time(&missing).await.err().unwrap();
        assert_eq!(error.kind(), Some(std::io::ErrorKind::NotFound));
        assert!(error.raw_os_error().is_some());
        match error {
            FsError::Io {
                operation, path, ..
            } => {
                assert_eq!(operation, Operation::Open);
                assert_eq!(path, missing);
            }
            other => panic!("expected the operating-system error: {other}"),
        }
        fixture.remove().await;
    });
}

#[test]
fn links_in_earlier_components_are_followed() {
    run_bounded(TEST_LIMIT, async {
        let fixture = Fixture::create().await;
        let directory = fixture.directory("directory").await;
        async_fs_io::write_bytes(directory.join("regular"), b"content")
            .await
            .unwrap();
        let link = fixture.directory_link("link", &directory).await;
        let mut file = open_in_time(&link.join("regular")).await.unwrap();
        let mut bytes = [0_u8; 7];
        file.read_exact(&mut bytes).await.unwrap();
        assert_eq!(&bytes, b"content");
        drop(file);
        fixture.remove().await;
    });
}

#[cfg(unix)]
#[test]
fn a_fifo_is_refused_without_waiting_for_a_writer() {
    run_bounded(TEST_LIMIT, async {
        let fixture = Fixture::create().await;
        let fifo = fixture.fifo("fifo").await;
        assert_refused(&fifo).await;
        fixture.remove().await;
    });
}

#[cfg(unix)]
#[test]
fn a_socket_is_refused() {
    run_bounded(TEST_LIMIT, async {
        let fixture = Fixture::create().await;
        let socket = fixture.path("socket");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        assert_refused(&socket).await;
        drop(listener);
        fixture.remove().await;
    });
}

#[cfg(unix)]
#[test]
fn a_device_is_refused() {
    run_bounded(TEST_LIMIT, async {
        assert_refused(std::path::Path::new("/dev/null")).await;
    });
}

/// `link/` and `link/.` ask for a directory. A link to a regular file is not
/// followed that way: the operating system's own error comes back.
#[cfg(unix)]
#[test]
fn a_trailing_slash_does_not_follow_a_link_to_a_regular_file() {
    run_bounded(TEST_LIMIT, async {
        let fixture = Fixture::create().await;
        let target = fixture.regular("target", b"content").await;
        let link = fixture.file_link("link", &target).await;
        for entry in [&link, &target] {
            for suffix in ["/", "/."] {
                let mut path = entry.clone().into_os_string();
                path.push(suffix);
                let error = open_in_time(std::path::Path::new(&path))
                    .await
                    .err()
                    .unwrap();
                assert!(matches!(error, FsError::Io { .. }), "{path:?}: {error}");
                assert_eq!(error.kind(), Some(std::io::ErrorKind::NotADirectory));
            }
        }
        fixture.remove().await;
    });
}

/// With a slash at the end a link to a directory gives the directory, and
/// the check on the handle refuses it.
#[cfg(unix)]
#[test]
fn a_trailing_slash_on_a_link_to_a_directory_is_refused() {
    run_bounded(TEST_LIMIT, async {
        let fixture = Fixture::create().await;
        let directory = fixture.directory("directory").await;
        let link = fixture.directory_link("link", &directory).await;
        for suffix in ["/", "/."] {
            let mut path = link.clone().into_os_string();
            path.push(suffix);
            assert_refused(std::path::Path::new(&path)).await;
        }
        fixture.remove().await;
    });
}

/// A pipe whose server waits for a client is refused at once. `NUL` is a
/// device, so the pipe has its own test.
#[cfg(windows)]
#[test]
fn a_named_pipe_with_a_waiting_server_is_refused() {
    run_bounded(TEST_LIMIT, async {
        let name = format!(r"\\.\pipe\async-fs-io-open-regular-{}", std::process::id());
        let server = tokio::net::windows::named_pipe::ServerOptions::new()
            .first_pipe_instance(true)
            .create(&name)
            .unwrap();
        let waiting = tokio::spawn(async move { server.connect().await });
        assert_refused(std::path::Path::new(&name)).await;
        // The server saw the client come and go, or go before it looked.
        let _ = tokio::time::timeout(regular_file::OPEN_LIMIT, waiting)
            .await
            .expect("the server must see the client");
    });
}

#[cfg(windows)]
#[test]
fn a_junction_is_refused() {
    run_bounded(TEST_LIMIT, async {
        let fixture = Fixture::create().await;
        let directory = fixture.directory("directory").await;
        let junction = fixture.junction("junction", &directory).await;
        assert_refused(&junction).await;
        fixture.remove().await;
    });
}

#[cfg(windows)]
#[test]
fn a_device_is_refused() {
    run_bounded(TEST_LIMIT, async {
        assert_refused(std::path::Path::new(r"\\.\NUL")).await;
    });
}
