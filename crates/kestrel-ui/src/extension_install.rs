//! Install confirmation (T123) and required-preference prompting (T126).
//!
//! This file is pure decision logic, like `confirm.rs`: no AppKit view is
//! built here. The actual dialog and text field live wherever this crate's
//! window-building code ends up wiring them, using the same `widgets` and
//! `chain_key_views` machinery every other preferences section already
//! uses — a text field and a button are keyboard-reachable by construction
//! in this codebase, and nothing below depends on a pointer.
//!
//! ## Install (T123)
//!
//! [`install_summary`] renders an extension's identity, its commands, its
//! declared preferences, and research.md D-17's standing disclosure — an
//! extension runs with the owner's full privileges, and this confirmation
//! is the only check before it does, unconditionally, not just when a
//! declaration looks risky. [`install_confirmation`] hands that text to
//! [`crate::confirm::Confirmation`] rather than a second gate: Cancel is
//! already selected when a destructive command's gate opens so that the
//! Return which reached it cannot also confirm it on repeat, and installing
//! a third-party executable is exactly that kind of action.
//!
//! ## Prompting (T126, FR-048)
//!
//! A required preference with no stored value blocks the run it is needed
//! for — the command must not start and fail confusingly inside the
//! extension. [`missing_required_preferences`] decides *which* preferences
//! block a run from a plain `has_value` check per preference, so the
//! decision is tested without a database. [`has_stored_value`] is the real
//! check: the Keychain for a `secret` preference, `kestrel-store`'s
//! `extension_preferences` table for everything else — the one place that
//! has to get the secret rule (FR-049) right, so it is the only place that
//! makes the choice.
//!
//! [`FirstRunPrompt`] then walks the missing preferences one at a time.
//! Its secret path never calls the Keychain itself; it takes the write as
//! an injected closure (`kestrel_platform::keychain::store` in real use),
//! exactly as `kestrel-store`'s own `install_or_update_extension` takes
//! Keychain deletion as a closure rather than hard-wiring it. A submitted
//! secret value is moved straight into that closure and is never stored on
//! `FirstRunPrompt`, never passed to `kestrel-store`, and never logged —
//! this file contains no logging call at all, which is the simplest way to
//! guarantee FR-049's "never in a log line" holds for code that only ever
//! sees a secret for the instant it takes to forward it.

use kestrel_ext::manifest::{Kind, Manifest, Preference};
use kestrel_platform::keychain;
use kestrel_store::Store;
use kestrel_store::extensions::{PreferenceKind, PublicKind};

use crate::confirm::Confirmation;

const PRIVILEGE_NOTICE: &str = "This extension will run with your full user privileges. Kestrel \
    does not sandbox extensions: this confirmation is the only check before it runs.";

/// Renders the text an owner reads before an install can be confirmed:
/// identity, every declared command, every declared preference (marked
/// `required` and/or `secret` where it applies), and the unconditional
/// privilege disclosure.
#[must_use]
pub fn install_summary(manifest: &Manifest) -> String {
    let mut lines = vec![
        format!("Install \"{}\" ({})?", manifest.name, manifest.id),
        format!("Version {}", manifest.version),
    ];
    if let Some(author) = &manifest.author {
        lines.push(format!("By {author}"));
    }
    if let Some(description) = &manifest.description {
        lines.push(description.clone());
    }

    lines.push(String::new());
    lines.push("Commands:".to_string());
    lines.extend(
        manifest
            .commands
            .iter()
            .map(|command| format!("  • {}", command.title)),
    );

    lines.push(String::new());
    if manifest.preferences.is_empty() {
        lines.push("No preferences.".to_string());
    } else {
        lines.push("Preferences:".to_string());
        lines.extend(manifest.preferences.iter().map(preference_line));
    }

    lines.push(String::new());
    lines.push(PRIVILEGE_NOTICE.to_string());
    lines.join("\n")
}

/// One line of the preferences list: the title, plus `(required)`,
/// `(secret)`, or `(secret, required)` when either applies, and nothing in
/// parentheses when neither does.
fn preference_line(preference: &Preference) -> String {
    let mut tags = Vec::new();
    if preference.kind == Kind::Secret {
        tags.push("secret");
    }
    if preference.required {
        tags.push("required");
    }
    if tags.is_empty() {
        format!("  • {}", preference.title)
    } else {
        format!("  • {} ({})", preference.title, tags.join(", "))
    }
}

/// Opens the install confirmation gate for `manifest`, Cancel selected.
///
/// Reuses [`Confirmation`] rather than a second gate: the owner reaches
/// "Install…" the same way they reach a destructive system command — by
/// pressing Return on a result — and Return repeats when held. A gate that
/// confirmed on Return would make it possible to install a third-party
/// executable without the disclosure above ever being read, which is
/// exactly the failure `confirm.rs` already exists to close for Empty
/// Trash and Restart. Nothing about an install needs a different state
/// machine from theirs.
#[must_use]
pub fn install_confirmation(manifest: &Manifest) -> Confirmation {
    Confirmation::new(install_summary(manifest))
}

/// One required preference with no stored value yet, ready to prompt for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingPreference {
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub secret: bool,
}

/// Which of `manifest`'s required preferences have no stored value yet, in
/// manifest declaration order — the order prompting walks them in.
///
/// `has_value` isolates the presence check from its storage so this
/// decision is tested without a database or the Keychain; [`has_stored_value`]
/// is the real check a caller wires in.
#[must_use]
pub fn missing_required_preferences(
    manifest: &Manifest,
    mut has_value: impl FnMut(&Preference) -> bool,
) -> Vec<MissingPreference> {
    manifest
        .preferences
        .iter()
        .filter(|preference| preference.required && !has_value(preference))
        .map(|preference| MissingPreference {
            id: preference.id.clone(),
            title: preference.title.clone(),
            description: preference.description.clone(),
            secret: preference.kind == Kind::Secret,
        })
        .collect()
}

/// Whether a command needing `manifest`'s preferences may run right now.
///
/// FR-048/T126: a required preference with no stored value blocks the run
/// rather than letting the command start and fail inside the extension.
#[must_use]
pub fn blocks_run(manifest: &Manifest, has_value: impl FnMut(&Preference) -> bool) -> bool {
    !missing_required_preferences(manifest, has_value).is_empty()
}

/// Whether `extension_id` already has a value for `preference`: a Keychain
/// entry for a `secret` preference, a non-NULL row in `kestrel-store`'s
/// `extension_preferences` table for everything else.
///
/// This is the one place that decides which backing store a preference's
/// presence is checked against. Getting it backwards would mean checking
/// the database for a value the secret rule (FR-049) guarantees is never
/// there, or checking the Keychain for an ordinary preference that was
/// never written there.
///
/// A lookup failure reads as "not stored" rather than propagating: FR-048's
/// guarantee is that a command never runs with a missing credential, and
/// failing closed here is what keeps that true even when the lookup itself
/// is what went wrong.
#[must_use]
pub fn has_stored_value(store: &Store, extension_id: &str, preference: &Preference) -> bool {
    if preference.kind == Kind::Secret {
        keychain::read(extension_id, &preference.id).is_ok()
    } else {
        store
            .extension_preference_value(extension_id, &preference.id)
            .ok()
            .flatten()
            .is_some()
    }
}

/// Maps a manifest's declared [`Kind`] to the store's own kind split —
/// [`PreferenceKind::Secret`] or a [`PublicKind`] — so a value is written
/// through exactly the API `kestrel-store` already exposes for it, rather
/// than this file inventing a second representation of the same five
/// public kinds that could drift from the database's own `CHECK` constraint.
#[must_use]
pub fn preference_kind(kind: &Kind) -> PreferenceKind {
    match kind {
        Kind::String => PreferenceKind::Public(PublicKind::String),
        Kind::Integer => PreferenceKind::Public(PublicKind::Integer),
        Kind::Boolean => PreferenceKind::Public(PublicKind::Boolean),
        Kind::Enum => PreferenceKind::Public(PublicKind::Enum),
        Kind::Path => PreferenceKind::Public(PublicKind::Path),
        Kind::Secret => PreferenceKind::Secret,
    }
}

/// Whether the prompting flow should continue or the blocked run may now
/// proceed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptOutcome {
    /// At least one required preference still has no value.
    Pending,
    /// Every required preference now has a value; the run may proceed.
    Ready,
}

#[derive(Debug)]
pub enum SubmitError {
    /// No pending required preference has this ID: already submitted, or
    /// never required in the first place.
    NotPending,
    /// `submit_public` was called for a preference declared `secret`, or
    /// `submit_secret` for one that is not.
    WrongKind,
    Store(kestrel_store::StoreError),
    Keychain(keychain::KeychainError),
}

impl std::fmt::Display for SubmitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotPending => write!(f, "that preference is not waiting for a value"),
            Self::WrongKind => write!(
                f,
                "that preference's kind does not match what was submitted"
            ),
            Self::Store(error) => write!(f, "{error}"),
            Self::Keychain(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for SubmitError {}

impl From<kestrel_store::StoreError> for SubmitError {
    fn from(error: kestrel_store::StoreError) -> Self {
        Self::Store(error)
    }
}

impl From<keychain::KeychainError> for SubmitError {
    fn from(error: keychain::KeychainError) -> Self {
        Self::Keychain(error)
    }
}

/// Walks a fixed set of missing required preferences one at a time.
///
/// Built from [`missing_required_preferences`]; empty means nothing blocks
/// the run and no prompt is needed. A caller shows [`Self::current`],
/// collects one value, and calls [`Self::submit_public`] or
/// [`Self::submit_secret`] depending on [`MissingPreference::secret`] —
/// never the owner's choice, since the manifest already declared it.
pub struct FirstRunPrompt {
    extension_id: String,
    pending: Vec<MissingPreference>,
}

impl FirstRunPrompt {
    #[must_use]
    pub fn new(extension_id: impl Into<String>, missing: Vec<MissingPreference>) -> Self {
        Self {
            extension_id: extension_id.into(),
            pending: missing,
        }
    }

    /// The preference currently being prompted for, or `None` once every
    /// required preference has a value and the run may proceed.
    #[must_use]
    pub fn current(&self) -> Option<&MissingPreference> {
        self.pending.first()
    }

    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.pending.is_empty()
    }

    /// Submits a value for the public preference `preference` names,
    /// writing it through `kestrel-store` exactly as every other public
    /// extension preference is written.
    ///
    /// # Errors
    /// `NotPending` if `preference.id` is not currently waiting for a
    /// value, `WrongKind` if `preference` is declared `secret` (use
    /// [`Self::submit_secret`] for those), or whatever `kestrel-store`
    /// reports. Either way `preference.id` is left pending so the same
    /// prompt can be shown again rather than silently dropping the input.
    pub fn submit_public(
        &mut self,
        store: &Store,
        preference: &Preference,
        value: &str,
    ) -> Result<PromptOutcome, SubmitError> {
        let position = self.position_of(&preference.id)?;
        let PreferenceKind::Public(kind) = preference_kind(&preference.kind) else {
            return Err(SubmitError::WrongKind);
        };
        store.set_public_extension_preference(&self.extension_id, &preference.id, kind, value)?;
        self.pending.remove(position);
        Ok(self.outcome())
    }

    /// Submits a value for the secret preference named `preference_id`,
    /// through `store_secret` — `kestrel_platform::keychain::store` in
    /// real use, substitutable in tests so this logic never touches the
    /// real Keychain. `value` is moved into `store_secret` and then
    /// dropped; nothing on `self` ever holds it, before or after.
    ///
    /// # Errors
    /// `NotPending` if `preference_id` is not currently waiting for a
    /// value, `WrongKind` if it is not declared `secret`, or whatever
    /// `store_secret` returns.
    pub fn submit_secret(
        &mut self,
        preference_id: &str,
        value: &str,
        store_secret: impl FnOnce(&str, &str, &str) -> Result<(), keychain::KeychainError>,
    ) -> Result<PromptOutcome, SubmitError> {
        let position = self.position_of(preference_id)?;
        if !self.pending[position].secret {
            return Err(SubmitError::WrongKind);
        }
        store_secret(&self.extension_id, preference_id, value)?;
        self.pending.remove(position);
        Ok(self.outcome())
    }

    fn position_of(&self, id: &str) -> Result<usize, SubmitError> {
        self.pending
            .iter()
            .position(|preference| preference.id == id)
            .ok_or(SubmitError::NotPending)
    }

    fn outcome(&self) -> PromptOutcome {
        if self.pending.is_empty() {
            PromptOutcome::Ready
        } else {
            PromptOutcome::Pending
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kestrel_ext::manifest::{Command, DefaultValue, Mode};
    use kestrel_store::extensions::ExtensionDraft;
    use std::cell::RefCell;
    use std::path::PathBuf;
    use tempfile::TempDir;

    fn command(id: &str, title: &str) -> Command {
        Command {
            id: id.to_string(),
            title: title.to_string(),
            subtitle: None,
            mode: Mode::Action,
            timeout_ms: 2000,
            keywords: Vec::new(),
        }
    }

    fn preference(id: &str, title: &str, kind: Kind, required: bool) -> Preference {
        Preference {
            id: id.to_string(),
            title: title.to_string(),
            description: None,
            kind,
            required,
            default: None,
            values: None,
            min: None,
            max: None,
        }
    }

    fn manifest(name: &str, id: &str, preferences: Vec<Preference>) -> Manifest {
        Manifest {
            schema_version: 1,
            id: id.to_string(),
            name: name.to_string(),
            version: "1.2.3".to_string(),
            description: None,
            author: None,
            homepage: None,
            icon: None,
            executable: PathBuf::from("bin/run"),
            args: Vec::new(),
            commands: vec![command("run", "Run Thing")],
            preferences,
        }
    }

    // ---- T123: install_summary / install_confirmation ----

    #[test]
    fn the_summary_shows_the_extensions_name_id_and_version() {
        let m = manifest("Invoice Helper", "dev.example.invoices", vec![]);
        let summary = install_summary(&m);
        assert!(summary.contains("Invoice Helper"));
        assert!(summary.contains("dev.example.invoices"));
        assert!(summary.contains("1.2.3"));
    }

    #[test]
    fn the_summary_lists_every_declared_command() {
        let mut m = manifest("Toolbox", "dev.example.toolbox", vec![]);
        m.commands = vec![
            command("a", "First Command"),
            command("b", "Second Command"),
        ];
        let summary = install_summary(&m);
        assert!(summary.contains("First Command"));
        assert!(summary.contains("Second Command"));
    }

    #[test]
    fn the_summary_marks_a_required_secret_preference_as_secret_and_required() {
        let m = manifest(
            "Toolbox",
            "dev.example.toolbox",
            vec![preference("token", "API Token", Kind::Secret, true)],
        );
        let summary = install_summary(&m);
        assert!(summary.contains("API Token (secret, required)"));
    }

    #[test]
    fn the_summary_marks_an_optional_public_preference_with_no_tags() {
        let m = manifest(
            "Toolbox",
            "dev.example.toolbox",
            vec![preference("label", "Display Label", Kind::String, false)],
        );
        let summary = install_summary(&m);
        assert!(summary.contains("  • Display Label\n"));
        assert!(!summary.contains("Display Label ("));
    }

    #[test]
    fn the_summary_always_states_the_extension_runs_with_full_user_privileges() {
        // Checked with no commands and no preferences too: the disclosure
        // is unconditional, not shown only when something looks risky.
        let mut m = manifest("Bare", "dev.example.bare", vec![]);
        m.commands = vec![];
        assert!(install_summary(&m).contains(PRIVILEGE_NOTICE));
    }

    #[test]
    fn a_vietnamese_name_and_preference_title_appear_intact_in_the_summary() {
        let m = manifest(
            "Nhắc Việc",
            "com.example.nhacviec",
            vec![preference(
                "mat_khau",
                "Mật khẩu ứng dụng",
                Kind::Secret,
                true,
            )],
        );
        let summary = install_summary(&m);
        assert!(summary.contains("Nhắc Việc"));
        assert!(summary.contains("Mật khẩu ứng dụng"));
    }

    #[test]
    fn install_confirmation_opens_with_cancel_selected() {
        let m = manifest("Toolbox", "dev.example.toolbox", vec![]);
        assert_eq!(
            install_confirmation(&m).choice(),
            crate::confirm::Choice::Cancel
        );
    }

    #[test]
    fn a_repeated_return_cannot_confirm_an_install() {
        use crate::confirm::Outcome;
        use crate::search::Command as Key;
        let m = manifest("Toolbox", "dev.example.toolbox", vec![]);
        let mut gate = install_confirmation(&m);
        for _ in 0..5 {
            assert_eq!(gate.handle(Key::Activate), Outcome::Cancelled);
        }
    }

    // ---- T126: missing_required_preferences / blocks_run ----

    #[test]
    fn a_required_preference_with_no_stored_value_blocks_the_run() {
        let m = manifest(
            "Toolbox",
            "dev.example.toolbox",
            vec![preference("token", "Token", Kind::Secret, true)],
        );
        assert!(blocks_run(&m, |_| false));
    }

    #[test]
    fn a_required_preference_with_a_stored_value_does_not_block_the_run() {
        let m = manifest(
            "Toolbox",
            "dev.example.toolbox",
            vec![preference("token", "Token", Kind::Secret, true)],
        );
        assert!(!blocks_run(&m, |_| true));
    }

    #[test]
    fn an_optional_preference_never_blocks_the_run_even_with_no_stored_value() {
        let m = manifest(
            "Toolbox",
            "dev.example.toolbox",
            vec![preference("label", "Label", Kind::String, false)],
        );
        assert!(!blocks_run(&m, |_| false));
    }

    #[test]
    fn missing_preferences_are_returned_in_manifest_declaration_order() {
        let m = manifest(
            "Toolbox",
            "dev.example.toolbox",
            vec![
                preference("c_pref", "C", Kind::String, true),
                preference("a_pref", "A", Kind::String, true),
                preference("b_pref", "B", Kind::String, true),
            ],
        );
        let missing = missing_required_preferences(&m, |_| false);
        let ids: Vec<&str> = missing.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["c_pref", "a_pref", "b_pref"]);
    }

    #[test]
    fn a_missing_secret_preference_is_marked_secret_so_the_prompt_can_mask_it() {
        let m = manifest(
            "Toolbox",
            "dev.example.toolbox",
            vec![
                preference("token", "Token", Kind::Secret, true),
                preference("timeout", "Timeout", Kind::Integer, true),
            ],
        );
        let missing = missing_required_preferences(&m, |_| false);
        assert!(missing.iter().find(|p| p.id == "token").unwrap().secret);
        assert!(!missing.iter().find(|p| p.id == "timeout").unwrap().secret);
    }

    #[test]
    fn mixed_required_and_optional_preferences_only_block_on_the_required_ones() {
        let m = manifest(
            "Toolbox",
            "dev.example.toolbox",
            vec![
                preference("token", "Token", Kind::Secret, true),
                preference("timeout", "Timeout", Kind::Integer, true),
                preference("label", "Label", Kind::String, false),
            ],
        );
        let stored: std::collections::HashSet<&str> = ["timeout"].into_iter().collect();
        let missing = missing_required_preferences(&m, |p| stored.contains(p.id.as_str()));
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].id, "token");
    }

    #[test]
    fn preference_kind_maps_every_manifest_kind_except_secret_to_a_public_kind() {
        for kind in [
            Kind::String,
            Kind::Integer,
            Kind::Boolean,
            Kind::Enum,
            Kind::Path,
        ] {
            assert!(matches!(preference_kind(&kind), PreferenceKind::Public(_)));
        }
        assert!(matches!(
            preference_kind(&Kind::Secret),
            PreferenceKind::Secret
        ));
    }

    // ---- T126: has_stored_value against a real store (public path only;
    // the secret branch calls the real Keychain and is exercised at
    // runtime, not here, for the same reason keychain.rs's own tests never
    // call `store`/`read`/`remove` against the real Keychain) ----

    #[test]
    fn has_stored_value_is_false_for_an_unset_public_preference() {
        let dir = TempDir::new().unwrap();
        let store = Store::open_at(dir.path().join("kestrel.db")).unwrap();
        let pref = preference("label", "Label", Kind::String, false);
        assert!(!has_stored_value(&store, "dev.example.toolbox", &pref));
    }

    #[test]
    fn has_stored_value_is_true_once_a_public_preference_is_written() {
        let dir = TempDir::new().unwrap();
        let mut store = Store::open_at(dir.path().join("kestrel.db")).unwrap();
        let ext_id = "dev.example.toolbox";
        let mut no_cleanup = |_: &str, _: Option<&str>| Ok(());
        store
            .install_or_update_extension(
                ExtensionDraft {
                    id: ext_id,
                    name: "Toolbox",
                    version: "1.0.0",
                    install_path: "/tmp/toolbox",
                    schema_version: 1,
                },
                &[("label", PreferenceKind::Public(PublicKind::String))],
                &mut no_cleanup,
            )
            .unwrap();
        let pref = preference("label", "Label", Kind::String, false);
        assert!(!has_stored_value(&store, ext_id, &pref));
        store
            .set_public_extension_preference(ext_id, "label", PublicKind::String, "hello")
            .unwrap();
        assert!(has_stored_value(&store, ext_id, &pref));
    }

    // ---- T126: the FirstRunPrompt state machine ----

    fn missing(id: &str, title: &str, secret: bool) -> MissingPreference {
        MissingPreference {
            id: id.to_string(),
            title: title.to_string(),
            description: None,
            secret,
        }
    }

    #[test]
    fn an_empty_missing_list_is_ready_immediately() {
        let prompt = FirstRunPrompt::new("dev.example.toolbox", vec![]);
        assert!(prompt.is_ready());
        assert!(prompt.current().is_none());
    }

    #[test]
    fn the_prompt_walks_missing_preferences_one_at_a_time() {
        let prompt = FirstRunPrompt::new(
            "dev.example.toolbox",
            vec![missing("a", "A", false), missing("b", "B", true)],
        );
        assert_eq!(prompt.current().unwrap().id, "a");
    }

    #[test]
    fn the_prompt_is_ready_once_every_required_preference_is_submitted() {
        let dir = TempDir::new().unwrap();
        let mut store = Store::open_at(dir.path().join("kestrel.db")).unwrap();
        let ext_id = "dev.example.toolbox";
        let mut no_cleanup = |_: &str, _: Option<&str>| Ok(());
        store
            .install_or_update_extension(
                ExtensionDraft {
                    id: ext_id,
                    name: "Toolbox",
                    version: "1.0.0",
                    install_path: "/tmp/toolbox",
                    schema_version: 1,
                },
                &[("label", PreferenceKind::Public(PublicKind::String))],
                &mut no_cleanup,
            )
            .unwrap();

        let mut prompt = FirstRunPrompt::new(ext_id, vec![missing("label", "Label", false)]);
        let label_pref = preference("label", "Label", Kind::String, true);
        let outcome = prompt.submit_public(&store, &label_pref, "hello").unwrap();
        assert_eq!(outcome, PromptOutcome::Ready);
        assert!(prompt.is_ready());
    }

    #[test]
    fn submitting_a_public_preference_writes_it_through_the_store() {
        let dir = TempDir::new().unwrap();
        let mut store = Store::open_at(dir.path().join("kestrel.db")).unwrap();
        let ext_id = "dev.example.toolbox";
        let mut no_cleanup = |_: &str, _: Option<&str>| Ok(());
        store
            .install_or_update_extension(
                ExtensionDraft {
                    id: ext_id,
                    name: "Toolbox",
                    version: "1.0.0",
                    install_path: "/tmp/toolbox",
                    schema_version: 1,
                },
                &[("label", PreferenceKind::Public(PublicKind::String))],
                &mut no_cleanup,
            )
            .unwrap();

        let mut prompt = FirstRunPrompt::new(ext_id, vec![missing("label", "Label", false)]);
        let label_pref = preference("label", "Label", Kind::String, true);
        prompt
            .submit_public(&store, &label_pref, "chosen value")
            .unwrap();

        assert_eq!(
            store.extension_preference_value(ext_id, "label").unwrap(),
            Some("chosen value".to_string())
        );
    }

    #[test]
    fn submitting_a_secret_preference_never_reaches_the_database() {
        let dir = TempDir::new().unwrap();
        let mut store = Store::open_at(dir.path().join("kestrel.db")).unwrap();
        let ext_id = "dev.example.toolbox";
        let mut no_cleanup = |_: &str, _: Option<&str>| Ok(());
        store
            .install_or_update_extension(
                ExtensionDraft {
                    id: ext_id,
                    name: "Toolbox",
                    version: "1.0.0",
                    install_path: "/tmp/toolbox",
                    schema_version: 1,
                },
                &[("token", PreferenceKind::Secret)],
                &mut no_cleanup,
            )
            .unwrap();

        let mut prompt = FirstRunPrompt::new(ext_id, vec![missing("token", "Token", true)]);
        let outcome = prompt
            .submit_secret("token", "s3cr3t-value", |_, _, _| Ok(()))
            .unwrap();
        assert_eq!(outcome, PromptOutcome::Ready);

        // The column stays NULL for a secret preference by schema (the
        // CHECK constraint `kind <> 'secret' OR value IS NULL`), and this
        // asserts the code path above never even attempted a write: no
        // store call appears anywhere in `submit_secret`'s secret branch.
        assert_eq!(
            store.extension_preference_value(ext_id, "token").unwrap(),
            None
        );
    }

    #[test]
    fn submitting_a_secret_preference_sends_the_value_only_to_the_injected_keychain_call() {
        let calls: RefCell<Vec<(String, String, String)>> = RefCell::new(Vec::new());
        let mut prompt =
            FirstRunPrompt::new("dev.example.toolbox", vec![missing("token", "Token", true)]);
        let outcome = prompt
            .submit_secret("token", "s3cr3t-value", |ext, key, value| {
                calls
                    .borrow_mut()
                    .push((ext.to_string(), key.to_string(), value.to_string()));
                Ok(())
            })
            .unwrap();
        assert_eq!(outcome, PromptOutcome::Ready);
        assert_eq!(
            calls.into_inner(),
            vec![(
                "dev.example.toolbox".to_string(),
                "token".to_string(),
                "s3cr3t-value".to_string()
            )]
        );
    }

    #[test]
    fn submitting_an_unknown_preference_id_is_rejected_without_changing_the_queue() {
        let dir = TempDir::new().unwrap();
        let store = Store::open_at(dir.path().join("kestrel.db")).unwrap();
        let mut prompt = FirstRunPrompt::new(
            "dev.example.toolbox",
            vec![missing("label", "Label", false)],
        );
        let other_pref = preference("other", "Other", Kind::String, true);
        let result = prompt.submit_public(&store, &other_pref, "value");
        assert!(matches!(result, Err(SubmitError::NotPending)));
        assert_eq!(prompt.current().unwrap().id, "label");
    }

    #[test]
    fn submitting_a_secret_preference_as_public_is_rejected() {
        let dir = TempDir::new().unwrap();
        let store = Store::open_at(dir.path().join("kestrel.db")).unwrap();
        let mut prompt =
            FirstRunPrompt::new("dev.example.toolbox", vec![missing("token", "Token", true)]);
        let token_pref = preference("token", "Token", Kind::Secret, true);
        let result = prompt.submit_public(&store, &token_pref, "value");
        assert!(matches!(result, Err(SubmitError::WrongKind)));
        assert!(!prompt.is_ready());
    }

    #[test]
    fn submitting_a_public_preference_as_secret_is_rejected() {
        let mut prompt = FirstRunPrompt::new(
            "dev.example.toolbox",
            vec![missing("label", "Label", false)],
        );
        let result = prompt.submit_secret("label", "value", |_, _, _| Ok(()));
        assert!(matches!(result, Err(SubmitError::WrongKind)));
        assert!(!prompt.is_ready());
    }

    #[test]
    fn a_vietnamese_preference_value_persists_through_the_store_intact() {
        let dir = TempDir::new().unwrap();
        let mut store = Store::open_at(dir.path().join("kestrel.db")).unwrap();
        let ext_id = "com.example.nhacviec";
        let mut no_cleanup = |_: &str, _: Option<&str>| Ok(());
        store
            .install_or_update_extension(
                ExtensionDraft {
                    id: ext_id,
                    name: "Nhắc Việc",
                    version: "1.0.0",
                    install_path: "/tmp/nhacviec",
                    schema_version: 1,
                },
                &[("ten_hien_thi", PreferenceKind::Public(PublicKind::String))],
                &mut no_cleanup,
            )
            .unwrap();

        let pref = preference("ten_hien_thi", "Tên hiển thị", Kind::String, true);
        let mut prompt =
            FirstRunPrompt::new(ext_id, vec![missing("ten_hien_thi", "Tên hiển thị", false)]);
        prompt.submit_public(&store, &pref, "Nguyễn Văn Á").unwrap();

        assert_eq!(
            store
                .extension_preference_value(ext_id, "ten_hien_thi")
                .unwrap(),
            Some("Nguyễn Văn Á".to_string())
        );
    }

    // Unused in non-test code; exercised to document that a manifest
    // preference's own default is not something this file reads (defaults
    // are the extension's concern when it first declares the preference,
    // not this prompting flow's).
    #[test]
    fn a_default_value_on_a_required_preference_does_not_exempt_it_from_prompting() {
        let mut pref = preference("timeout", "Timeout", Kind::Integer, true);
        pref.default = Some(DefaultValue::Integer(30));
        let m = manifest("Toolbox", "dev.example.toolbox", vec![pref]);
        assert!(blocks_run(&m, |_| false));
    }
}
