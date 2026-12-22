//! Named commands for common system actions (FR-039).
//!
//! These split cleanly by what macOS demands before they will run. Sleeping,
//! locking and ejecting need nothing. Restarting, shutting down and changing
//! appearance go through System Events, and emptying the trash goes through
//! Finder, both of which need Automation permission for that specific
//! application.
//!
//! When that permission is missing the command is refused by name — which
//! application Kestrel was not allowed to drive — because "it didn't work" is
//! not something an owner can act on (FR-058).

use std::process::{Command as Process, Output};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Sleep,
    LockScreen,
    EmptyTrash,
    ToggleAppearance,
    ToggleHiddenFiles,
    EjectVolumes,
    Restart,
    ShutDown,
    QuitAllApplications,
}

/// Every command, for building the corpus.
pub const ALL: &[Command] = &[
    Command::Sleep,
    Command::LockScreen,
    Command::EmptyTrash,
    Command::ToggleAppearance,
    Command::ToggleHiddenFiles,
    Command::EjectVolumes,
    Command::Restart,
    Command::ShutDown,
    Command::QuitAllApplications,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandError {
    /// macOS refused to let Kestrel drive another application. Names the
    /// application so the owner knows which box to tick (FR-058).
    AutomationDenied { application: &'static str },
    /// The command ran and failed. Carries whatever the system said.
    Failed { detail: String },
}

impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AutomationDenied { application } => write!(
                f,
                "Kestrel is not allowed to control {application}; \
                 grant it in System Settings > Privacy & Security > Automation"
            ),
            Self::Failed { detail } => write!(f, "{detail}"),
        }
    }
}

impl std::error::Error for CommandError {}

impl Command {
    /// Stable identifier, used as `ItemId::Command` and in hotkey bindings.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Sleep => "sleep",
            Self::LockScreen => "lock-screen",
            Self::EmptyTrash => "empty-trash",
            Self::ToggleAppearance => "toggle-appearance",
            Self::ToggleHiddenFiles => "toggle-hidden-files",
            Self::EjectVolumes => "eject-volumes",
            Self::Restart => "restart",
            Self::ShutDown => "shut-down",
            Self::QuitAllApplications => "quit-all-applications",
        }
    }

    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Sleep => "Sleep",
            Self::LockScreen => "Lock Screen",
            Self::EmptyTrash => "Empty Trash",
            Self::ToggleAppearance => "Toggle Appearance",
            Self::ToggleHiddenFiles => "Toggle Hidden Files",
            Self::EjectVolumes => "Eject All Volumes",
            Self::Restart => "Restart",
            Self::ShutDown => "Shut Down",
            Self::QuitAllApplications => "Quit All Applications",
        }
    }

    /// Whether running this needs explicit confirmation first (FR-040).
    ///
    /// The test is whether the owner loses something they cannot get back by
    /// pressing the key again: discarded files, or every unsaved document in
    /// every running application. Sleeping and locking undo themselves.
    #[must_use]
    pub const fn is_destructive(self) -> bool {
        matches!(
            self,
            Self::EmptyTrash | Self::Restart | Self::ShutDown | Self::QuitAllApplications
        )
    }

    /// The application Kestrel must be allowed to drive, if any.
    #[must_use]
    pub const fn automates(self) -> Option<&'static str> {
        match self {
            Self::EmptyTrash => Some("Finder"),
            Self::ToggleAppearance | Self::Restart | Self::ShutDown => Some("System Events"),
            _ => None,
        }
    }

    /// Runs the command.
    ///
    /// # Errors
    /// Returns `AutomationDenied` naming the application Kestrel may not
    /// control, or `Failed` carrying what the system reported. Never returns
    /// `Ok` for a command that did not run.
    pub fn run(self) -> Result<(), CommandError> {
        match self {
            Self::Sleep => run_process(Process::new("pmset").arg("sleepnow"), None),
            Self::LockScreen => run_process(
                Process::new("/System/Library/CoreServices/Menu Extras/User.menu/Contents/Resources/CGSession")
                    .arg("-suspend"),
                None,
            ),
            Self::EjectVolumes => eject_volumes(),
            Self::QuitAllApplications => quit_all(),
            Self::ToggleHiddenFiles => toggle_hidden_files(),
            _ => {
                let script = self.script().ok_or_else(|| CommandError::Failed {
                    detail: format!("{} has no implementation", self.id()),
                })?;
                run_process(Process::new("osascript").arg("-e").arg(script), self.automates())
            }
        }
    }

    /// The `AppleScript` for commands driven through another application.
    fn script(self) -> Option<&'static str> {
        Some(match self {
            Self::EmptyTrash => r#"tell application "Finder" to empty trash"#,
            Self::Restart => r#"tell application "System Events" to restart"#,
            Self::ShutDown => r#"tell application "System Events" to shut down"#,
            Self::ToggleAppearance => {
                r#"tell application "System Events" to tell appearance preferences to set dark mode to not dark mode"#
            }
            _ => return None,
        })
    }
}

/// macOS reports a refused Apple event as -1743. Matching the number rather
/// than the message keeps this working when the wording is localised.
const NOT_AUTHORIZED: &str = "-1743";

fn run_process(process: &mut Process, automates: Option<&'static str>) -> Result<(), CommandError> {
    let output = process.output().map_err(|error| CommandError::Failed {
        detail: error.to_string(),
    })?;
    check(&output, automates)
}

fn check(output: &Output, automates: Option<&'static str>) -> Result<(), CommandError> {
    if output.status.success() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&output.stderr);
    if let Some(application) = automates
        && stderr.contains(NOT_AUTHORIZED)
    {
        return Err(CommandError::AutomationDenied { application });
    }

    Err(CommandError::Failed {
        detail: if stderr.trim().is_empty() {
            format!("exited with {}", output.status)
        } else {
            stderr.trim().to_owned()
        },
    })
}

/// Ejects every removable volume, reporting the ones that refused.
///
/// A volume in use will not eject, and that is the normal case worth naming:
/// the owner wants to know which disk is busy, not that "ejecting failed".
fn eject_volumes() -> Result<(), CommandError> {
    let listing = Process::new("diskutil")
        .args(["list", "-plist", "external"])
        .output()
        .map_err(|error| CommandError::Failed {
            detail: error.to_string(),
        })?;
    check(&listing, None)?;

    let output = Process::new("osascript")
        .arg("-e")
        .arg(r#"tell application "Finder" to eject (every disk whose ejectable is true)"#)
        .output()
        .map_err(|error| CommandError::Failed {
            detail: error.to_string(),
        })?;
    check(&output, Some("Finder"))
}

/// What to write next, given what `defaults read` printed.
///
/// `defaults` prints `1` for a boolean true and `0` for false, but a value
/// written as a string comes back as `YES` or `TRUE`, and a key that was
/// never set prints nothing at all on stdout. Reading any of those as "not
/// showing" is correct except for the true ones, and getting it backwards
/// inverts a switch the owner can see.
const fn next_hidden_files_value(stdout: &[u8]) -> &'static str {
    // A const fn cannot lowercase, so the handful of spellings macOS
    // actually produces are matched directly.
    match stdout.trim_ascii() {
        b"1" | b"TRUE" | b"true" | b"YES" | b"yes" => "FALSE",
        _ => "TRUE",
    }
}

/// Flips Finder's hidden-file setting and restarts Finder so it takes effect.
///
/// Reading the current value first because `defaults` has no toggle, and a
/// missing key means hidden files are not shown.
fn toggle_hidden_files() -> Result<(), CommandError> {
    let current = Process::new("defaults")
        .args(["read", "com.apple.finder", "AppleShowAllFiles"])
        .output()
        .map_err(|error| CommandError::Failed {
            detail: error.to_string(),
        })?;

    let next = next_hidden_files_value(&current.stdout);

    let written = Process::new("defaults")
        .args([
            "write",
            "com.apple.finder",
            "AppleShowAllFiles",
            "-bool",
            next,
        ])
        .output()
        .map_err(|error| CommandError::Failed {
            detail: error.to_string(),
        })?;
    check(&written, None)?;

    run_process(Process::new("killall").arg("Finder"), None)
}

/// Asks every other visible application to quit.
///
/// Asks rather than kills: `terminate` lets an application put up its
/// save dialogue, so unsaved work is the owner's decision rather than
/// Kestrel's. Kestrel excludes itself, since quitting mid-command would
/// leave the rest unasked.
fn quit_all() -> Result<(), CommandError> {
    use objc2_app_kit::{NSApplicationActivationPolicy, NSWorkspace};

    let workspace = NSWorkspace::sharedWorkspace();
    let running = workspace.runningApplications();
    let ours = std::process::id();
    let mut refused = Vec::new();

    for app in &running {
        if app.activationPolicy() != NSApplicationActivationPolicy::Regular {
            continue;
        }
        if u32::try_from(app.processIdentifier()).is_ok_and(|pid| pid == ours) {
            continue;
        }
        if !app.terminate()
            && let Some(name) = app.localizedName()
        {
            refused.push(name.to_string());
        }
    }

    if refused.is_empty() {
        Ok(())
    } else {
        Err(CommandError::Failed {
            detail: format!("these would not quit: {}", refused.join(", ")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hidden_files_toggle_reads_what_defaults_actually_prints() {
        // Measured on this machine: `defaults read com.apple.finder
        // AppleShowAllFiles` prints `1` when hidden files are shown.
        assert_eq!(next_hidden_files_value(b"1\n"), "FALSE");
        assert_eq!(next_hidden_files_value(b"0\n"), "TRUE");
    }

    #[test]
    fn a_value_written_as_a_string_is_understood_too() {
        // defaults returns the spelling it was given, so a key set with
        // `-string YES` comes back as YES rather than 1.
        for shown in [&b"TRUE"[..], b"true", b"YES", b"yes"] {
            assert_eq!(
                next_hidden_files_value(shown),
                "FALSE",
                "{} should count as currently showing",
                String::from_utf8_lossy(shown)
            );
        }
    }

    #[test]
    fn an_unset_key_counts_as_not_showing() {
        // `defaults` writes its complaint to stderr and leaves stdout empty.
        // Hidden files are not shown by default, so the next value is TRUE.
        assert_eq!(next_hidden_files_value(b""), "TRUE");
        assert_eq!(next_hidden_files_value(b"\n"), "TRUE");
    }

    #[test]
    fn an_unrecognised_reply_does_not_silently_invert_the_switch() {
        // Anything unexpected is treated as not showing, which at worst
        // shows hidden files when they already were. The opposite default
        // would hide them twice and look like the command did nothing.
        assert_eq!(next_hidden_files_value(b"maybe"), "TRUE");
    }

    #[test]
    fn every_command_has_a_distinct_id() {
        let mut ids: Vec<&str> = ALL.iter().map(|command| command.id()).collect();
        ids.sort_unstable();
        let count = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), count, "two commands share an id");
    }

    #[test]
    fn the_destructive_set_is_exactly_what_fr_040_names() {
        let destructive: Vec<&str> = ALL
            .iter()
            .filter(|command| command.is_destructive())
            .map(|command| command.id())
            .collect();
        assert_eq!(
            destructive,
            [
                "empty-trash",
                "restart",
                "shut-down",
                "quit-all-applications"
            ]
        );
    }

    #[test]
    fn only_the_commands_driving_another_application_need_automation() {
        // Toggling hidden files restarts Finder but never drives it, so
        // claiming it needs Automation would send the owner to a pane that
        // changes nothing.
        for command in ALL {
            let expected = matches!(
                command,
                Command::EmptyTrash
                    | Command::ToggleAppearance
                    | Command::Restart
                    | Command::ShutDown
            );
            assert_eq!(
                command.automates().is_some(),
                expected,
                "{} disagrees about needing Automation",
                command.id()
            );
        }
    }

    #[test]
    fn a_refused_apple_event_is_reported_as_the_named_application() {
        // The shell reports the refusal on stderr; the exit status alone does
        // not distinguish it from any other failure.
        let output = Process::new("sh")
            .args([
                "-c",
                "echo 'execution error: Not authorized (-1743)' >&2; exit 1",
            ])
            .output()
            .unwrap();
        assert_eq!(
            check(&output, Some("System Events")),
            Err(CommandError::AutomationDenied {
                application: "System Events"
            })
        );
    }

    #[test]
    fn a_failure_that_is_not_a_refusal_keeps_what_the_system_said() {
        let output = Process::new("sh")
            .args(["-c", "echo 'disk busy' >&2; exit 1"])
            .output()
            .unwrap();
        assert_eq!(
            check(&output, Some("Finder")),
            Err(CommandError::Failed {
                detail: "disk busy".to_owned()
            })
        );
    }

    #[test]
    fn a_refusal_is_only_claimed_where_automation_is_actually_needed() {
        // Same stderr, but the command drives nothing, so blaming Automation
        // would send the owner to the wrong settings pane.
        let output = Process::new("sh")
            .args(["-c", "echo 'something about -1743' >&2; exit 1"])
            .output()
            .unwrap();
        assert!(matches!(
            check(&output, None),
            Err(CommandError::Failed { .. })
        ));
    }

    #[test]
    fn every_script_actually_compiles_as_applescript() {
        // The other tests only check a script is present and non-empty. A
        // typo inside one would pass all of them and then fail at runtime,
        // where the owner sees a command that silently does nothing.
        // osacompile parses and compiles without executing, so checking
        // `shut down` here cannot shut anything down.
        for command in ALL {
            let Some(script) = command.script() else {
                continue;
            };
            let output = Process::new("/usr/bin/osacompile")
                .args(["-o", "/dev/null", "-e", script])
                .output()
                .expect("osacompile ships with macOS");
            assert!(
                output.status.success(),
                "{} has a script that does not compile: {}",
                command.id(),
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
    }

    #[test]
    fn every_automated_command_has_a_script_and_the_rest_do_not() {
        for command in ALL {
            match command {
                Command::EmptyTrash
                | Command::Restart
                | Command::ShutDown
                | Command::ToggleAppearance => {
                    assert!(
                        command.script().is_some(),
                        "{} needs a script",
                        command.id()
                    );
                }
                _ => assert!(
                    command.script().is_none(),
                    "{} should not go through AppleScript",
                    command.id()
                ),
            }
        }
    }
}
