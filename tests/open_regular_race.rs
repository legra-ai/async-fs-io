//! `AsyncFile::open_regular` checks the opened handle, so replacing the file
//! between a look at the path and the open never yields another kind of
//! handle and never makes the open wait.
mod regular_file;

use std::path::{
    Path,
    PathBuf,
};
use std::sync::Arc;
use std::sync::atomic::{
    AtomicBool,
    Ordering,
};
use std::time::{
    Duration,
    Instant,
};

use async_fs_io::FsError;
use regular_file::{
    Fixture,
    open_in_time,
    run_bounded,
};

/// How long the opens race the replacements.
const RACE: Duration = Duration::from_secs(3);
const TEST_LIMIT: Duration = Duration::from_secs(90);

/// Moves a regular file and an intruder in turns onto one contested path,
/// each with an atomic rename, until told to stop.
struct Swapper {
    contested: PathBuf,
    sides: [PathBuf; 2],
    stop: Arc<AtomicBool>,
}

impl Swapper {
    /// Return how often an entry was placed on the contested path.
    async fn run(self) -> u64 {
        let mut placed = 0_u64;
        while !self.stop.load(Ordering::Relaxed) {
            for side in &self.sides {
                if async_fs_io::rename(side, &self.contested).await.is_err() {
                    continue;
                }
                placed += 1;
                tokio::task::yield_now().await;
                self.put_back(side).await;
            }
        }
        placed
    }

    /// An open handle can delay a rename on Windows, so repeat it.
    async fn put_back(&self, side: &Path) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while async_fs_io::rename(&self.contested, side).await.is_err() {
            assert!(Instant::now() < deadline, "the entry must move back");
            tokio::task::yield_now().await;
        }
    }
}

/// What the racing opens saw.
#[derive(Default)]
struct Outcomes {
    admitted: u64,
    refused: u64,
    other_errors: u64,
}

impl Outcomes {
    /// Open the contested path until the race ends. Every returned handle
    /// must be the regular file: by its own type and by its content.
    async fn collect(contested: &Path) -> Self {
        let mut outcomes = Self::default();
        let deadline = Instant::now() + RACE;
        while Instant::now() < deadline {
            match open_in_time(contested).await {
                Ok(mut file) => {
                    assert!(file.metadata().await.unwrap().is_file());
                    let mut bytes = [0_u8; 7];
                    file.read_exact(&mut bytes).await.unwrap();
                    assert_eq!(&bytes, b"regular", "the handle is not the regular file");
                    outcomes.admitted += 1;
                }
                Err(FsError::NotRegularFile { .. }) => outcomes.refused += 1,
                // The path is empty between two renames, and a failed open of
                // an entry that is replaced at once keeps its system error.
                Err(_) => outcomes.other_errors += 1,
            }
        }
        outcomes
    }
}

async fn race(fixture: &Fixture, intruder: PathBuf) {
    let contested = fixture.path("contested");
    let regular = fixture.regular("regular-side", b"regular").await;
    let stop = Arc::new(AtomicBool::new(false));
    let swapper = tokio::spawn(
        Swapper {
            contested: contested.clone(),
            sides: [regular, intruder],
            stop: Arc::clone(&stop),
        }
        .run(),
    );
    let outcomes = Outcomes::collect(&contested).await;
    stop.store(true, Ordering::Relaxed);
    let placed = swapper.await.unwrap();
    println!(
        "placed {placed}, admitted {}, refused {}, other errors {}",
        outcomes.admitted, outcomes.refused, outcomes.other_errors
    );
    assert!(placed > 1, "both entries must have been on the path");
    assert!(outcomes.admitted > 0, "the regular file must have opened");
    assert!(outcomes.refused > 0, "the intruder must have been refused");
}

#[test]
fn a_file_replaced_by_a_symbolic_link_never_opens_the_link() {
    run_bounded(TEST_LIMIT, async {
        let fixture = Fixture::create().await;
        let outside = fixture.regular("outside", b"outside").await;
        let link = fixture.file_link("link-side", &outside).await;
        race(&fixture, link).await;
        fixture.remove().await;
    });
}

#[cfg(unix)]
#[test]
fn a_file_replaced_by_a_fifo_never_opens_the_fifo_and_never_waits() {
    run_bounded(TEST_LIMIT, async {
        let fixture = Fixture::create().await;
        let fifo = fixture.fifo("fifo-side").await;
        race(&fixture, fifo).await;
        fixture.remove().await;
    });
}
