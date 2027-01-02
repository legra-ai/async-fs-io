//! Fixture shared by the `open_regular` tests: entries of every refused kind,
//! made with the platform's own tools, and a runtime that cannot hang.
// Each test binary uses its own part of this fixture.
#![allow(dead_code)]
use std::future::Future;
use std::path::{
    Path,
    PathBuf,
};
use std::time::Duration;

use async_fs_io::{
    AsyncFile,
    FsError,
    TempDir,
};
use tokio::process::Command;

/// Longest time one `open_regular` call may take before the test fails.
pub const OPEN_LIMIT: Duration = Duration::from_secs(10);

/// Run a test on a runtime that is abandoned, not joined, when a blocking
/// open is stuck, so a regression fails the test and does not hang it.
///
/// The test runs as a task: its panic arrives here as a value, after which
/// the runtime is shut down with a deadline and the panic continues.
pub fn run_bounded(limit: Duration, test: impl Future<Output = ()> + Send + 'static) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("runtime");
    let outcome = runtime.block_on(async { tokio::time::timeout(limit, tokio::spawn(test)).await });
    runtime.shutdown_timeout(Duration::from_secs(1));
    match outcome.expect("the test must finish in time: open_regular never waits") {
        Ok(()) => {}
        Err(failure) => std::panic::resume_unwind(failure.into_panic()),
    }
}

/// Open with a deadline, so a waiting open is a failure.
pub async fn open_in_time(path: &Path) -> Result<AsyncFile, FsError> {
    tokio::time::timeout(OPEN_LIMIT, AsyncFile::open_regular(path))
        .await
        .expect("open_regular must not wait")
}

/// Assert that the path is refused as not a regular file.
pub async fn assert_refused(path: &Path) {
    match open_in_time(path).await {
        Err(FsError::NotRegularFile { path: refused }) => assert_eq!(refused, path),
        Err(other) => panic!("expected a refusal of {}: {other}", path.display()),
        Ok(_) => panic!("{} must not open", path.display()),
    }
}

/// A scratch directory with entries of the kinds under test.
pub struct Fixture {
    root: TempDir,
}

impl Fixture {
    pub async fn create() -> Self {
        Self {
            root: TempDir::create(std::env::temp_dir())
                .await
                .expect("fixture root"),
        }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    pub async fn regular(&self, name: &str, content: &[u8]) -> PathBuf {
        let path = self.path(name);
        async_fs_io::write_bytes(&path, content)
            .await
            .expect("regular file");
        path
    }

    pub async fn directory(&self, name: &str) -> PathBuf {
        let path = self.path(name);
        async_fs_io::create_dir(&path).await.expect("directory");
        path
    }

    /// A symbolic link to a file, which need not exist.
    pub async fn file_link(&self, name: &str, target: &Path) -> PathBuf {
        let link = self.path(name);
        #[cfg(unix)]
        Self::run(Command::new("ln").arg("-s").arg(target).arg(&link)).await;
        #[cfg(windows)]
        Self::run(
            Command::new("cmd")
                .args(["/C", "mklink"])
                .arg(&link)
                .arg(target),
        )
        .await;
        link
    }

    /// A symbolic link to a directory.
    pub async fn directory_link(&self, name: &str, target: &Path) -> PathBuf {
        let link = self.path(name);
        #[cfg(unix)]
        Self::run(Command::new("ln").arg("-s").arg(target).arg(&link)).await;
        #[cfg(windows)]
        Self::run(
            Command::new("cmd")
                .args(["/C", "mklink", "/D"])
                .arg(&link)
                .arg(target),
        )
        .await;
        link
    }

    #[cfg(windows)]
    pub async fn junction(&self, name: &str, target: &Path) -> PathBuf {
        let link = self.path(name);
        Self::run(
            Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&link)
                .arg(target),
        )
        .await;
        link
    }

    #[cfg(unix)]
    pub async fn fifo(&self, name: &str) -> PathBuf {
        let path = self.path(name);
        Self::run(Command::new("mkfifo").arg(&path)).await;
        path
    }

    pub async fn remove(self) {
        self.root.remove().await.expect("remove fixture root");
    }

    async fn run(command: &mut Command) {
        let result = command.output().await.expect("start the platform tool");
        assert!(
            result.status.success(),
            "{command:?}: {}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
    }
}
