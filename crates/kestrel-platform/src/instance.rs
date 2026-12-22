//! One launcher per account.
//!
//! Two copies running at once is not a cosmetic problem: they fight over the
//! global hotkey, and they open the same SQLite database from two processes.
//! A second launch therefore asks the first to show itself and exits.
//!
//! The lock is an advisory `flock` on a file, which the kernel releases when
//! the process dies however it dies — including a kill -9, where a lock file
//! holding a PID would be left behind to be puzzled over on the next launch.

use std::fs::{self, File, OpenOptions};
use std::os::unix::io::AsRawFd;
use std::path::PathBuf;

/// How the launcher learns it was asked to show itself.
///
/// A file rather than a distributed notification: the run loop here already
/// polls, and observing a notification would mean another Objective-C class
/// existing only to receive one message. Checked on the same throttle as the
/// other polled state, not on every frame.
const REQUEST: &str = "summon.request";
const LOCK: &str = "instance.lock";

/// Another launcher already holds the lock.
#[derive(Debug)]
pub struct AlreadyRunning;

pub struct Instance {
    /// Held for its side effect: dropping the file releases the lock.
    _lock: File,
    directory: PathBuf,
}

impl Instance {
    /// Claims the single-instance lock.
    ///
    /// # Errors
    /// Returns `AlreadyRunning` when another launcher holds it, having first
    /// asked that one to show itself. The caller should exit.
    pub fn acquire() -> Result<Self, AlreadyRunning> {
        let Some(directory) = support_directory() else {
            return Err(AlreadyRunning);
        };
        if fs::create_dir_all(&directory).is_err() {
            return Err(AlreadyRunning);
        }

        let Ok(lock) = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(directory.join(LOCK))
        else {
            return Err(AlreadyRunning);
        };

        // SAFETY: the descriptor is live for the call and LOCK_NB means this
        // returns rather than blocking when another process holds it.
        let held = unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0;
        if !held {
            let _ = fs::write(directory.join(REQUEST), []);
            return Err(AlreadyRunning);
        }

        // A request left by a launcher that exited before this one started is
        // stale; clearing it stops the panel appearing unbidden at startup.
        let _ = fs::remove_file(directory.join(REQUEST));

        Ok(Self {
            _lock: lock,
            directory,
        })
    }

    /// Whether another launch asked this one to show itself, clearing the
    /// request as it is taken.
    #[must_use]
    pub fn take_summon_request(&self) -> bool {
        fs::remove_file(self.directory.join(REQUEST)).is_ok()
    }
}

fn support_directory() -> Option<PathBuf> {
    std::env::home_dir().map(|home| home.join("Library/Application Support/Kestrel"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::io::AsRawFd;

    /// Exercises the locking itself rather than the real support directory,
    /// so the test cannot disturb a launcher the owner has running.
    fn lock_twice(path: &std::path::Path) -> (bool, bool) {
        let first = File::create(path).unwrap();
        let second = File::open(path).unwrap();
        // SAFETY: both descriptors are live for these calls.
        let a = unsafe { libc::flock(first.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0;
        let b = unsafe { libc::flock(second.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0;
        (a, b)
    }

    #[test]
    fn a_second_holder_of_the_same_lock_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(LOCK);
        let (first, second) = lock_twice(&path);
        assert!(first, "the first holder should get the lock");
        assert!(!second, "the second holder must be refused, not blocked");
    }

    #[test]
    fn the_lock_is_available_again_once_the_holder_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(LOCK);
        {
            let held = File::create(&path).unwrap();
            // SAFETY: the descriptor is live for the call.
            assert_eq!(
                unsafe { libc::flock(held.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) },
                0
            );
        }
        let (again, _) = lock_twice(&path);
        assert!(again, "dropping the holder should have released the lock");
    }

    #[test]
    fn taking_a_request_consumes_it() {
        let dir = tempfile::tempdir().unwrap();
        let instance = Instance {
            _lock: File::create(dir.path().join(LOCK)).unwrap(),
            directory: dir.path().to_path_buf(),
        };

        assert!(!instance.take_summon_request(), "nothing was asked for yet");
        fs::write(dir.path().join(REQUEST), []).unwrap();
        assert!(instance.take_summon_request(), "the request should be seen");
        assert!(
            !instance.take_summon_request(),
            "a taken request must not be seen twice"
        );
    }
}
