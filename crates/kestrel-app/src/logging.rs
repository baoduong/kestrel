//! Local diagnostics for the owner to inspect with grep or Console.
//! Only identity metadata and closed diagnostic codes cross the formatting
//! boundary. In particular, an extension's stderr is not trusted prose.

use kestrel_platform::{apps::App, insertion::InsertError};
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// A MiB holds thousands of ordinary failures. One previous generation keeps
// context across rollover while capping even a noisy extension at two MiB.
const FILE_CAP: u64 = 1024 * 1024;
const CURRENT: &str = "kestrel.log";
const PREVIOUS: &str = "kestrel.1.log";

#[derive(Clone, Copy, Debug)]
pub enum Feature {
    Launcher,
    Search,
    Snippets,
    Quicklinks,
    Clipboard,
    Windows,
    Extensions,
    Store,
    System,
}

#[derive(Clone, Copy, Debug)]
pub enum Permission {
    Accessibility,
    InputMonitoring,
    Automation,
}

#[derive(Clone, Copy, Debug)]
pub enum GrantFailure {
    Denied,
}

#[derive(Clone, Copy, Debug)]
pub enum Event<'a> {
    FeatureFailure(Feature, io::ErrorKind),
    PermissionDenied(Permission, GrantFailure),
    InsertionFailure(&'a App, &'a InsertError),
}

impl Event<'_> {
    fn fields(&self) -> String {
        match self {
            Self::FeatureFailure(feature, cause) => {
                format!("feature_failure feature={feature:?} cause={cause:?}")
            }
            Self::PermissionDenied(permission, state) => {
                format!("permission_failure permission={permission:?} state={state:?}")
            }
            Self::InsertionFailure(app, error) => {
                let cause = match error {
                    InsertError::SecureInputActive => "SecureInputActive",
                    InsertError::EventSourceUnavailable => "EventSourceUnavailable",
                };
                // Debug quoting a string escapes embedded control characters;
                // never format the App itself (its path is private metadata).
                let name: String = app.name.chars().take(255).collect();
                format!("insertion_failure target={name:?} cause={cause}")
            }
        }
    }
}

pub struct DiagnosticLog(Option<PathBuf>);

impl DiagnosticLog {
    #[must_use]
    pub fn open() -> Self {
        Self::at(std::env::home_dir().map(|p| p.join("Library/Logs/Kestrel")))
    }

    fn at(dir: Option<PathBuf>) -> Self {
        let dir = dir.filter(|dir| {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)
                .and_then(|()| open_current(dir))
                .is_ok()
        });
        if dir.is_none() {
            warn_once();
        }
        Self(dir)
    }

    pub fn record(&mut self, event: &Event<'_>) {
        if let Some(dir) = &self.0 {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default();
            let line = format!("{} {}\n", timestamp(now), event.fields());
            if append(dir, line.as_bytes(), FILE_CAP).is_err() {
                self.0 = None;
                warn_once();
            }
        }
    }
}

fn warn_once() {
    static WARNING: Once = Once::new();
    WARNING.call_once(|| {
        // stderr may itself be closed; diagnostic failure must never panic.
        let _ = writeln!(
            io::stderr().lock(),
            "kestrel: diagnostic file logging is unavailable"
        );
    });
}

fn open_current(dir: &Path) -> io::Result<File> {
    File::options()
        .create(true)
        .read(true)
        .append(true)
        .mode(0o600)
        .open(dir.join(CURRENT))
}

fn append(dir: &Path, line: &[u8], cap: u64) -> io::Result<()> {
    // The directory inode stays put across renames. Its lock covers CLI and
    // launcher writers alike and the kernel releases it on process death.
    let lock = File::open(dir)?;
    lock.lock()?;
    let mut file = open_current(dir)?;
    let size = file.metadata()?.len();
    let mut last = *b"\n";
    if size > 0 {
        file.read_exact_at(&mut last, size - 1)?;
    }
    let torn = last != *b"\n";
    if size.saturating_add(line.len() as u64 + u64::from(torn)) > cap {
        // Atomic replacement retires only the oldest generation. After a
        // kill between rename and open, the complete former current survives.
        fs::rename(dir.join(CURRENT), dir.join(PREVIOUS))?;
        file = open_current(dir)?;
    } else if torn {
        file.write_all(b"\n")?;
    }
    file.write_all(line)
}

// Fixed-width RFC 3339 UTC sorts chronologically as text and can be matched
// against macOS diagnostic times without guessing the locale or DST offset.
fn timestamp(elapsed: Duration) -> String {
    let secs = elapsed.as_secs();
    let days = secs / 86400;
    // Gregorian leap years repeat exactly every 400 years (146097 days).
    let mut year = 1970 + 400 * (days / 146_097);
    let mut day = days % 146_097;
    loop {
        let leap =
            year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
        let months = [
            31,
            28 + u64::from(leap),
            31,
            30,
            31,
            30,
            31,
            31,
            30,
            31,
            30,
            31,
        ];
        let length = 365 + u64::from(leap);
        if day < length {
            for (index, length) in months.iter().enumerate() {
                if day < *length {
                    return format!(
                        "{year:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
                        index + 1,
                        day + 1,
                        secs / 3600 % 24,
                        secs / 60 % 60,
                        secs % 60,
                        elapsed.subsec_millis()
                    );
                }
                day -= length;
            }
        } else {
            day -= length;
        }
        year += 1;
    }
}

/// The process-wide log.
///
/// A singleton rather than a value threaded through every signature: a
/// failure can happen anywhere, and passing a logger into each of them would
/// put a parameter on functions that have nothing else to do with logging.
static LOG: std::sync::OnceLock<std::sync::Mutex<DiagnosticLog>> = std::sync::OnceLock::new();

/// Opens the log. Calling twice is harmless; the second call does nothing.
pub fn init() {
    let _ = LOG.set(std::sync::Mutex::new(DiagnosticLog::open()));
}

/// Records an event, doing nothing if the log never opened.
///
/// A poisoned lock is ignored for the same reason an unopenable file is: a
/// diagnostic that cannot be written must not take down what it was
/// diagnosing.
pub fn record(event: &Event<'_>) {
    if let Some(log) = LOG.get()
        && let Ok(mut log) = log.lock()
    {
        log.record(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn an_insertion_failure_names_the_vietnamese_app_on_a_single_line() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("Logs/Kestrel");
        let app = App {
            name: "Ghi chú\nViệt".into(),
            bundle_id: "dev.example.notes".into(),
            path: "/private/location".into(),
        };
        DiagnosticLog::at(Some(root.clone())).record(&Event::InsertionFailure(
            &app,
            &InsertError::SecureInputActive,
        ));
        let text = fs::read_to_string(root.join(CURRENT)).unwrap();
        assert_eq!(
            text.split_once(' ').unwrap().1,
            "insertion_failure target=\"Ghi chú\\nViệt\" cause=SecureInputActive\n"
        );
    }

    #[test]
    fn rotation_keeps_only_the_two_most_recent_generations_within_the_budget() {
        let dir = tempdir().unwrap();
        for i in 0..12 {
            append(dir.path(), format!("{i:02}\n").as_bytes(), 6).unwrap();
            let total: u64 = fs::read_dir(dir.path())
                .unwrap()
                .map(|e| e.unwrap().metadata().unwrap().len())
                .sum();
            assert!(total <= 12);
        }
        assert_eq!(fs::read(dir.path().join(PREVIOUS)).unwrap(), b"08\n09\n");
        assert_eq!(fs::read(dir.path().join(CURRENT)).unwrap(), b"10\n11\n");
    }

    #[test]
    fn reopening_after_a_torn_write_preserves_prior_lines_and_starts_a_fresh_record() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join(CURRENT), b"complete\npartial").unwrap();
        DiagnosticLog::at(Some(dir.path().into())).record(&Event::PermissionDenied(
            Permission::Accessibility,
            GrantFailure::Denied,
        ));
        let text = fs::read_to_string(dir.path().join(CURRENT)).unwrap();
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(&lines[..2], ["complete", "partial"]);
        assert!(lines[2].ends_with(" permission_failure permission=Accessibility state=Denied"));
    }

    #[test]
    fn an_unavailable_directory_disables_logging_without_interrupting_the_caller() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("occupied");
        fs::write(&root, b"keep").unwrap();
        DiagnosticLog::at(Some(root.clone())).record(&Event::FeatureFailure(
            Feature::Store,
            io::ErrorKind::ReadOnlyFilesystem,
        ));
        assert_eq!(fs::read(root).unwrap(), b"keep");
    }

    #[test]
    fn timestamps_distinguish_leap_days_from_century_boundaries_in_utc() {
        assert_eq!(
            timestamp(Duration::from_millis(951_782_400_123)),
            "2000-02-29T00:00:00.123Z"
        );
        assert_eq!(
            timestamp(Duration::from_secs(4_107_542_401)),
            "2100-03-01T00:00:01.000Z"
        );
    }
}
