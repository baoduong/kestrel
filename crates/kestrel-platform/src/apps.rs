//! Discovering and launching installed applications.
//!
//! Scans the standard bundle directories rather than querying the system
//! index. Research decision D-09 chose this deliberately: the index can be
//! disabled per volume, and application launching is the one feature that must
//! never fail. A directory scan has no such failure mode.
//!
//! Needs no permission, which keeps the core loop working on a machine where
//! the owner has granted nothing (constitution Principle V).

use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSBundle, NSFileManager, NSNumber, NSString, NSURL};
use std::path::{Path, PathBuf};

/// Where macOS keeps application bundles. Cryptexes hold system applications
/// that ship outside `/System/Applications` on current releases; omitting it
/// loses several of Apple's own apps.
const SEARCH_ROOTS: &[&str] = &[
    "/Applications",
    "/Applications/Utilities",
    "/System/Applications",
    "/System/Applications/Utilities",
    "/System/Library/CoreServices",
    "/System/Cryptexes/App/System/Applications",
];

/// How deep to descend. Nested bundles appear inside `.app` packages (helpers,
/// XPC services); those are not launchable applications and must not pollute
/// results, so the walk never enters an `.app`.
const MAX_DEPTH: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub bundle_id: String,
    pub name: String,
    pub path: PathBuf,
}

/// Enumerates installed applications.
///
/// A bundle that cannot be read is skipped rather than failing the scan: one
/// malformed third-party application must not cost the owner their launcher.
#[must_use]
pub fn discover() -> Vec<App> {
    let mut found = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for root in SEARCH_ROOTS {
        let home_expanded;
        let root_path = if let Some(rest) = root.strip_prefix("~/") {
            let Some(home) = std::env::var_os("HOME") else {
                continue;
            };
            home_expanded = Path::new(&home).join(rest);
            home_expanded.as_path()
        } else {
            Path::new(root)
        };
        scan(root_path, 0, &mut found, &mut seen);
    }

    if let Some(home) = std::env::var_os("HOME") {
        scan(
            &Path::new(&home).join("Applications"),
            0,
            &mut found,
            &mut seen,
        );
    }

    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

fn scan(
    dir: &Path,
    depth: usize,
    found: &mut Vec<App>,
    seen: &mut std::collections::HashSet<String>,
) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        // Hidden bundles are installed by drivers and helpers, never chosen by
        // a person. `.Karabiner-VirtualHIDDevice-Manager` is a real example.
        if path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with('.'))
        {
            continue;
        }
        if path.extension().is_some_and(|e| e == "app") {
            if let Some(app) = read_bundle(&path)
                && seen.insert(app.bundle_id.clone())
            {
                found.push(app);
            }
        } else if path.is_dir() {
            scan(&path, depth + 1, found, seen);
        }
    }
}

/// Reads a bundle's identity.
///
/// The display name is taken from the file manager rather than the plist, so
/// a localised name shows as the owner sees it in Finder. Plist keys are the
/// fallback, and the file stem is the last resort.
fn read_bundle(path: &Path) -> Option<App> {
    let path_str = path.to_str()?;
    let ns_path = NSString::from_str(path_str);
    let url = NSURL::fileURLWithPath(&ns_path);
    let bundle = NSBundle::bundleWithURL(&url)?;

    // An application that is itself a background agent has no window to bring
    // forward, so offering to launch it is offering nothing. These are the
    // same two keys Kestrel sets on itself to stay out of the Dock.
    if plist_bool(&bundle, "LSUIElement") || plist_bool(&bundle, "LSBackgroundOnly") {
        return None;
    }

    let bundle_id = bundle.bundleIdentifier().map(|s| s.to_string())?;

    let name = localised_name(&ns_path)
        .or_else(|| plist_string(&bundle, "CFBundleDisplayName"))
        .or_else(|| plist_string(&bundle, "CFBundleName"))
        .or_else(|| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .map(ToOwned::to_owned)
        })?;

    Some(App {
        bundle_id,
        name,
        path: path.to_path_buf(),
    })
}

fn localised_name(ns_path: &NSString) -> Option<String> {
    let manager = NSFileManager::defaultManager();
    let name = manager.displayNameAtPath(ns_path).to_string();
    let trimmed = name.strip_suffix(".app").unwrap_or(&name).to_owned();
    (!trimmed.is_empty()).then_some(trimmed)
}

fn plist_bool(bundle: &NSBundle, key: &str) -> bool {
    let key = NSString::from_str(key);
    let Some(value) = bundle.objectForInfoDictionaryKey(&key) else {
        return false;
    };
    // The key is written as both a boolean and the string "1" in the wild, so
    // accept either rather than letting a stringly-typed plist slip through.
    value.downcast_ref::<NSNumber>().map_or_else(
        || {
            value
                .downcast_ref::<NSString>()
                .is_some_and(|s| s.to_string() == "1")
        },
        NSNumber::as_bool,
    )
}

fn plist_string(bundle: &NSBundle, key: &str) -> Option<String> {
    let key = NSString::from_str(key);
    let value = bundle.objectForInfoDictionaryKey(&key)?;
    value.downcast_ref::<NSString>().map(ToString::to_string)
}

/// Brings an application to the foreground, launching it if needed.
///
/// # Errors
/// Returns the path as an error when the workspace refuses to open it, which
/// happens for a bundle that was deleted between discovery and launch.
pub fn launch(app: &App) -> Result<(), String> {
    let path_str = app
        .path
        .to_str()
        .ok_or_else(|| "path is not valid UTF-8".to_owned())?;
    let ns_path = NSString::from_str(path_str);
    let url = NSURL::fileURLWithPath(&ns_path);

    let workspace = NSWorkspace::sharedWorkspace();
    if workspace.openURL(&url) {
        Ok(())
    } else {
        Err(format!("could not open {}", app.path.display()))
    }
}

/// Opens a Quicklink destination, which is a URL or an absolute file path.
///
/// Delegates to `open`, so whatever the owner has set as the handler for that
/// scheme or file type is what runs. `opens_with` overrides that with a
/// specific application when the Quicklink names one.
///
/// # Errors
/// Returns what the system reported. A destination with no handler fails
/// here rather than silently doing nothing.
pub fn open_destination(destination: &str, opens_with: Option<&str>) -> Result<(), String> {
    let mut process = std::process::Command::new("/usr/bin/open");
    if let Some(bundle_id) = opens_with {
        process.args(["-b", bundle_id]);
    }

    let output = process
        .arg(destination)
        .output()
        .map_err(|error| error.to_string())?;

    if output.status.success() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    Err(if stderr.is_empty() {
        format!("could not open {destination}")
    } else {
        stderr
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_system_applications() {
        let apps = discover();
        assert!(
            apps.len() > 20,
            "expected a populated machine, found {}",
            apps.len()
        );
    }

    #[test]
    fn every_app_has_identity() {
        for app in discover() {
            assert!(!app.bundle_id.is_empty(), "{:?} has no bundle id", app.path);
            assert!(!app.name.is_empty(), "{:?} has no name", app.path);
            assert!(app.path.extension().is_some_and(|e| e == "app"));
        }
    }

    #[test]
    fn bundle_ids_are_unique() {
        let apps = discover();
        let mut ids: Vec<_> = apps.iter().map(|a| &a.bundle_id).collect();
        ids.sort();
        let before = ids.len();
        ids.dedup();
        assert_eq!(before, ids.len(), "duplicate bundle ids in results");
    }

    #[test]
    fn does_not_descend_into_app_bundles() {
        // A helper inside Safari.app must not appear as a launchable result.
        let apps = discover();
        assert!(
            !apps
                .iter()
                .any(|a| a.path.to_string_lossy().matches(".app/").count() > 0),
            "a nested bundle leaked into results"
        );
    }
}
