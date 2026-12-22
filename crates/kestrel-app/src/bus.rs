//! Work that must not happen on the interaction path.
//!
//! Scanning the application directories takes 140-660 ms on this machine,
//! measured. SC-002 gives the whole interaction path 50 ms, so a rescan on
//! the main thread delays the next hotkey check by up to half a second — the
//! owner presses the key and nothing happens. Principle II says no subsystem
//! blocks that path, so the scan runs on a worker and the main thread picks
//! up the result when it is ready.
//!
//! Only the filesystem walk moves. Reading snippets and building the corpus
//! are microseconds (spike S-03), and keeping them on the main thread avoids
//! sending the SQLite connection anywhere.

use kestrel_platform::apps::{self, App};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

/// A worker that rescans applications off the interaction path.
pub struct Scanner {
    requests: Sender<()>,
    results: Receiver<Vec<App>>,
    /// A scan is already running, so asking again would queue a second walk
    /// whose answer the first one has already superseded.
    in_flight: bool,
}

impl Scanner {
    /// Starts the worker.
    ///
    /// Returns nothing if the thread will not start, which costs live updates
    /// and nothing else: the owner restarts to see a newly installed
    /// application, exactly as when the watcher fails.
    #[must_use]
    pub fn start() -> Option<Self> {
        let (requests, incoming) = channel::<()>();
        let (outgoing, results) = channel::<Vec<App>>();

        std::thread::Builder::new()
            .name("kestrel-scan".to_owned())
            .spawn(move || {
                // Ends when the launcher drops its sender, which is how this
                // thread learns to stop without a shutdown flag.
                while incoming.recv().is_ok() && outgoing.send(apps::discover()).is_ok() {}
            })
            .ok()?;

        Some(Self {
            requests,
            results,
            in_flight: false,
        })
    }

    /// Asks for a rescan, unless one is already running.
    pub fn request(&mut self) {
        if self.in_flight {
            return;
        }
        self.in_flight = self.requests.send(()).is_ok();
    }

    /// Takes a finished scan, if one is ready. Never blocks.
    #[must_use]
    pub fn take(&mut self) -> Option<Vec<App>> {
        match self.results.try_recv() {
            Ok(apps) => {
                self.in_flight = false;
                Some(apps)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                // The worker is gone; stop pretending a scan is coming, or
                // request() would refuse forever.
                self.in_flight = false;
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scan_arrives_and_is_taken_once() {
        let mut scanner = Scanner::start().expect("the worker should start");
        scanner.request();

        // Waits for the worker's answer rather than for a fixed time: a
        // sleep here would pass or fail on timing luck.
        let apps = scanner
            .results
            .recv_timeout(std::time::Duration::from_secs(30))
            .expect("the scan should finish");
        scanner.in_flight = false;

        assert!(!apps.is_empty(), "this machine has applications installed");
        assert_eq!(scanner.take(), None, "the result was already delivered");
    }

    #[test]
    fn asking_twice_while_one_is_running_does_not_queue_a_second_walk() {
        let mut scanner = Scanner::start().expect("the worker should start");
        scanner.request();
        scanner.request();
        scanner.request();

        let first = scanner
            .results
            .recv_timeout(std::time::Duration::from_secs(30));
        assert!(first.is_ok(), "the first scan should finish");

        // A second answer would mean the extra requests were queued; the
        // superseded work would be pure waste on the owner's machine.
        assert!(
            scanner
                .results
                .recv_timeout(std::time::Duration::from_millis(250))
                .is_err(),
            "only one walk should have been queued"
        );
    }

    #[test]
    fn a_scanner_whose_worker_is_gone_stops_claiming_a_scan_is_coming() {
        let (requests, incoming) = channel::<()>();
        let (outgoing, results) = channel::<Vec<App>>();
        drop(incoming);

        let mut scanner = Scanner {
            requests,
            results,
            in_flight: true,
        };
        drop(outgoing);

        assert_eq!(scanner.take(), None);
        assert!(
            !scanner.in_flight,
            "a dead worker must not block future requests"
        );
    }
}
