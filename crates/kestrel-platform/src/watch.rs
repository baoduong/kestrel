//! Noticing that the set of installed applications changed.
//!
//! Backed by `FSEvents` through `notify`. Events are coalesced rather than acted
//! on individually: an installer writes a bundle file by file, so a single
//! drag into Applications produces a burst. Rebuilding the corpus on each one
//! would put a directory scan on the interaction path during exactly the
//! seconds the owner is most likely to reach for the launcher.

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, atomic::AtomicBool, atomic::Ordering};
use std::time::{Duration, Instant};

/// How long the directories must be quiet before a rescan is worth doing.
const SETTLE: Duration = Duration::from_millis(1500);

/// Directories worth watching. Deliberately not every root the scanner reads:
/// the system ones only change during an OS update, which restarts the agent
/// anyway, and watching them costs wakeups for nothing.
const WATCHED: &[&str] = &["/Applications", "/Applications/Utilities"];

pub struct AppWatcher {
    stale: Arc<AtomicBool>,
    #[expect(
        dead_code,
        reason = "dropping the watcher unregisters the FSEvents stream"
    )]
    watcher: RecommendedWatcher,
    #[expect(
        dead_code,
        reason = "dropping the thread handle would detach the coalescer"
    )]
    worker: std::thread::JoinHandle<()>,
}

impl AppWatcher {
    /// Starts watching. Returns `None` when no directory could be watched, so
    /// the caller can carry on with a static corpus rather than fail: a
    /// launcher that will not start because a watch failed is worse than one
    /// that needs a restart to see a new application.
    #[must_use]
    pub fn start() -> Option<Self> {
        let (tx, rx) = channel();
        let mut watcher = notify::recommended_watcher(move |event| {
            let _ = tx.send(event);
        })
        .ok()?;

        let registered = WATCHED
            .iter()
            .filter(|root| {
                watcher
                    .watch(Path::new(*root), RecursiveMode::NonRecursive)
                    .is_ok()
            })
            .count();
        if registered == 0 {
            return None;
        }

        let stale = Arc::new(AtomicBool::new(false));
        let worker = spawn_coalescer(rx, Arc::clone(&stale));

        Some(Self {
            stale,
            watcher,
            worker,
        })
    }

    /// Whether the application set changed since the last call, clearing the
    /// flag. Cheap enough to call every tick.
    #[must_use]
    pub fn take_stale(&self) -> bool {
        self.stale.swap(false, Ordering::Relaxed)
    }
}

fn spawn_coalescer(
    rx: Receiver<notify::Result<notify::Event>>,
    stale: Arc<AtomicBool>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut pending: Option<Instant> = None;

        loop {
            // Waking on the settle interval rather than blocking forever is
            // what lets a burst be recognised as finished.
            match rx.recv_timeout(SETTLE) {
                Ok(Ok(_)) => pending = Some(Instant::now()),
                // A watch error or a quiet interval both just mean "nothing
                // new to start the clock"; the settle check below decides.
                Ok(Err(_)) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            }

            if pending.is_some_and(|at| at.elapsed() >= SETTLE) {
                pending = None;
                stale.store(true, Ordering::Relaxed);
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_and_reports_quiet() {
        let Some(watcher) = AppWatcher::start() else {
            return;
        };
        assert!(
            !watcher.take_stale(),
            "nothing changed, so nothing should be stale"
        );
    }
}
