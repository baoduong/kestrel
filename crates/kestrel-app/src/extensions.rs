//! Installed extensions, and running their commands (T148, FR-045..FR-047).
//!
//! US6 built everything an extension needs — manifest, protocol, supervisor,
//! limits, storage, installation — and nothing in the launcher called any of
//! it. An installed extension's commands never reached search, so the whole
//! story was unreachable from the one place it exists for.
//!
//! Running a command is asynchronous and the launcher's loop is not, so the
//! supervisor lives on a worker owning its own runtime and talks over
//! channels. That is the shape `bus.rs` already uses for application
//! scanning, for the same reason: nothing that takes an unknown amount of
//! time may sit on the interaction path (Principle II).

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use kestrel_ext::manifest::Manifest;
use kestrel_ext::protocol::{Effect, Extension, Host, Message, Response, Session, initialize};
use kestrel_ext::supervisor::Supervisor;
use kestrel_store::Store;

/// The manifest file every extension declares itself in, per the contract.
const MANIFEST: &str = "kestrel-extension.toml";

/// How long a command may take before the supervisor is asked to stop it.
///
/// The manifest carries a per-command budget; this is the ceiling applied
/// when reading it fails, and it is deliberately short: a launcher that
/// appears to hang is worse than one that gives up.
const FALLBACK_TIMEOUT: Duration = Duration::from_secs(10);

/// An extension whose manifest loaded and validated.
#[derive(Debug, Clone)]
pub struct Installed {
    pub manifest: Manifest,
    pub root: PathBuf,
}

impl Installed {
    /// The timeout the manifest declares for one of its commands.
    #[must_use]
    pub fn timeout(&self, command_id: &str) -> Duration {
        self.manifest
            .commands
            .iter()
            .find(|command| command.id == command_id)
            .and_then(|command| u64::try_from(command.timeout_ms).ok())
            .map_or(FALLBACK_TIMEOUT, Duration::from_millis)
    }
}

/// Reads every enabled extension's manifest.
///
/// A manifest that will not parse or validate costs that extension and
/// nothing else: the launcher keeps the others and says which one was
/// dropped, because a silent disappearance looks like the install failed.
#[must_use]
pub fn load(store: Option<&Store>) -> Vec<Installed> {
    let Some(store) = store else {
        return Vec::new();
    };
    let rows = match store.list_extensions() {
        Ok(rows) => rows,
        Err(error) => {
            // Silence here looks exactly like having installed nothing, and
            // the owner would never think to check (FR-065).
            eprintln!("kestrel: extensions are unavailable this session: {error}");
            crate::logging::record(&crate::logging::Event::FeatureFailure(
                crate::logging::Feature::Extensions,
                std::io::ErrorKind::Other,
            ));
            return Vec::new();
        }
    };

    rows.into_iter()
        .filter(|row| row.enabled)
        .filter_map(|row| {
            let root = PathBuf::from(&row.install_path);
            match read_manifest(&root) {
                Ok(manifest) => Some(Installed { manifest, root }),
                Err(reason) => {
                    eprintln!("kestrel: ignoring extension {}: {reason}", row.id);
                    None
                }
            }
        })
        .collect()
}

/// Reads and validates one manifest.
///
/// # Errors
/// Returns a sentence naming what was wrong, for the owner rather than a
/// stack trace.
pub fn read_manifest(root: &Path) -> Result<Manifest, String> {
    let text = std::fs::read_to_string(root.join(MANIFEST))
        .map_err(|error| format!("cannot read {MANIFEST}: {error}"))?;
    let manifest = Manifest::parse(&text).map_err(|error| error.message().to_owned())?;
    manifest
        .validate(root)
        .map_err(|invalid| invalid.to_string())?;
    Ok(manifest)
}

/// What a finished command produced.
#[derive(Debug)]
pub enum Finished {
    /// Titles the extension returned, in its order.
    Items(Vec<String>),
    /// Something for the launcher to do — copy, paste, open, or say.
    ///
    /// The protocol has carried this since US6 and the launcher answered
    /// every one of them with "the extension returned nothing usable",
    /// which was false: the extension returned exactly what the contract
    /// defines. An extension that translates or rewrites text has no other
    /// way to hand its answer back.
    Effect(Effect),
    /// It ran and said something went wrong, or the host could not drive it.
    Failed(String),
}

/// Resolves the values an extension's declared preferences currently have.
///
/// Runs on the main thread because the store does: `Store` holds a rusqlite
/// connection and the launcher shares one behind an `Rc`. The worker gets
/// the finished map, which is also why a secret is read once here rather
/// than travelling as a key the worker would have to look up.
///
/// Until this existed the launcher sent `BTreeMap::new()` — an empty map —
/// to every extension, so a declared preference reached nobody. An
/// extension needing an API key could be installed, prompted for, and
/// stored in the Keychain, and still start with nothing.
#[must_use]
pub fn resolve_preferences(
    installed: &Installed,
    store: Option<&Store>,
) -> BTreeMap<String, serde_json::Value> {
    use kestrel_ext::manifest::{DefaultValue, Kind};

    let id = &installed.manifest.id;
    let mut resolved = BTreeMap::new();

    for preference in &installed.manifest.preferences {
        let value = if matches!(preference.kind, Kind::Secret) {
            // A missing secret is ordinary: the owner may not have supplied
            // it yet. The extension is the one that decides whether it can
            // work without it, and says so in its own words.
            kestrel_platform::keychain::read(id, &preference.id)
                .ok()
                .map(serde_json::Value::String)
        } else {
            store
                .and_then(|store| store.extension_preference_value(id, &preference.id).ok())
                .flatten()
                .map(|stored| {
                    serde_json::from_str(&stored).unwrap_or(serde_json::Value::String(stored))
                })
                .or_else(|| {
                    preference.default.as_ref().map(|default| match default {
                        DefaultValue::Text(text) => serde_json::Value::String(text.clone()),
                        DefaultValue::Integer(number) => serde_json::Value::from(*number),
                        DefaultValue::Boolean(flag) => serde_json::Value::Bool(*flag),
                    })
                })
        };
        if let Some(value) = value {
            resolved.insert(preference.id.clone(), value);
        }
    }
    resolved
}

struct Job {
    extension: Installed,
    command: String,
    /// What the owner typed for this command to work on.
    ///
    /// The protocol has carried `params.query` from the start and the
    /// launcher sent `""` every time, so an extension could be given a
    /// command and never the text it was meant to act on.
    query: String,
    preferences: BTreeMap<String, serde_json::Value>,
    timeout: Duration,
}

/// Runs extension commands away from the interaction path.
pub struct Runner {
    jobs: Sender<Job>,
    done: Receiver<(String, Finished)>,
}

impl Runner {
    /// Starts the worker and its runtime.
    ///
    /// Returns nothing if either will not start, which costs extensions and
    /// leaves the rest of the launcher alone (Principle V).
    #[must_use]
    pub fn start() -> Option<Self> {
        let (jobs, incoming) = channel::<Job>();
        let (outgoing, done) = channel::<(String, Finished)>();

        std::thread::Builder::new()
            .name("kestrel-extensions".to_owned())
            .spawn(move || {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                // One at a time: a launcher showing one result set has no use
                // for a second extension racing it.
                let supervisor = Supervisor::new(NonZeroUsize::MIN);

                while let Ok(job) = incoming.recv() {
                    let title = job.command.clone();
                    let outcome = runtime.block_on(run(&supervisor, job));
                    if outgoing.send((title, outcome)).is_err() {
                        return;
                    }
                }
            })
            .ok()?;

        Some(Self { jobs, done })
    }

    /// Asks for a command to run. Dropped silently if the worker is gone,
    /// which `take` then reports as nothing arriving.
    pub fn run(
        &self,
        extension: &Installed,
        command: &str,
        query: &str,
        preferences: BTreeMap<String, serde_json::Value>,
    ) {
        let _ = self.jobs.send(Job {
            extension: extension.clone(),
            command: command.to_owned(),
            query: query.to_owned(),
            preferences,
            timeout: extension.timeout(command),
        });
    }

    /// Takes a finished command, if one is ready. Never blocks.
    #[must_use]
    pub fn take(&self) -> Option<(String, Finished)> {
        self.done.try_recv().ok()
    }
}

/// Drives one command through the protocol: initialize, run, shut down.
async fn run(supervisor: &Supervisor, job: Job) -> Finished {
    let manifest = &job.extension.manifest;
    let mut command = tokio::process::Command::new(job.extension.root.join(&manifest.executable));
    command.args(&manifest.args);

    let process = supervisor.launch(manifest.id.clone(), command);

    let host = Host {
        name: "Kestrel".to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
    };
    let extension = Extension {
        id: manifest.id.clone(),
        data_dir: job.extension.root.clone(),
    };

    let hello = match process
        .request(initialize(&host, &extension, &job.preferences), job.timeout)
        .await
    {
        Ok(mut replies) => replies.recv().await,
        Err(error) => return Finished::Failed(error.to_string()),
    };
    let Some(hello) = hello else {
        return Finished::Failed("the extension said nothing on start".to_owned());
    };
    let mut session = match Session::negotiate(hello) {
        Ok(session) => session,
        Err(error) => return Finished::Failed(error.to_string()),
    };

    let no_arguments = BTreeMap::new();
    let Ok(request) = session.command(&job.command, &job.query, &no_arguments) else {
        return Finished::Failed(format!("{} does not offer {}", manifest.name, job.command));
    };

    let reply = match process.request(request, job.timeout).await {
        Ok(mut replies) => replies.recv().await,
        Err(error) => return Finished::Failed(error.to_string()),
    };

    // Shutdown is requested whatever the command did, so a crash is the only
    // way a child outlives its answer.
    if let Ok(goodbye) = session.shutdown() {
        let _ = process.request(goodbye, job.timeout).await;
    }

    match reply {
        Some(Message::Response {
            response: Response::Items(items),
            ..
        }) => Finished::Items(
            items
                .as_slice()
                .iter()
                .map(|item| item.title.clone())
                .collect(),
        ),
        Some(Message::Response {
            response: Response::Effect(effect),
            ..
        }) => Finished::Effect(effect),
        Some(Message::Response {
            response: Response::Error(error),
            ..
        }) => Finished::Failed(error.message),
        _ => Finished::Failed("the extension returned nothing usable".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../examples/extensions/{name}"))
    }

    #[test]
    fn the_reference_extensions_manifests_load_and_validate() {
        // These are what a third-party author copies. If the launcher cannot
        // read them, nothing else it reads is likely to be right either.
        for name in ["hello-bash", "hello-python", "hello-rust"] {
            let manifest =
                read_manifest(&example(name)).unwrap_or_else(|reason| panic!("{name}: {reason}"));
            assert!(!manifest.commands.is_empty(), "{name} declares no command");
        }
    }

    #[test]
    fn a_reference_extension_actually_runs_and_returns_its_items() {
        // The point of T148. Everything else here checks that a manifest
        // parses; this checks that the launcher can drive somebody else's
        // program through the protocol and get an answer back. Without it,
        // search would list commands that do nothing when activated.
        let installed = Installed {
            manifest: read_manifest(&example("hello-bash")).unwrap(),
            root: example("hello-bash"),
        };
        let runner = Runner::start().expect("the worker should start");
        runner.run(&installed, "hello", "", BTreeMap::new());

        // Waits for the worker rather than for a fixed time: a sleep here
        // would pass or fail on how busy the machine is.
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        let finished = loop {
            if let Some((command, finished)) = runner.take() {
                assert_eq!(command, "hello");
                break finished;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the extension never answered"
            );
            std::thread::yield_now();
        };

        match finished {
            Finished::Items(titles) => assert_eq!(titles, ["Xin chào Việt Nam!"]),
            Finished::Effect(effect) => panic!("expected items, got {effect:?}"),
            Finished::Failed(reason) => panic!("the extension failed: {reason}"),
        }
    }

    #[test]
    fn an_effect_comes_back_carrying_the_text_the_owner_typed() {
        // An extension that translates or rewrites text has no list to show
        // — it has an answer. The protocol carried `Response::Effect` from
        // the start and the launcher replied "the extension returned
        // nothing usable" to every one of them, which was false: the
        // extension returned exactly what the contract defines.
        let dir = tempfile::tempdir().expect("a temporary directory");
        let root = dir.path();
        std::fs::create_dir_all(root.join("bin")).expect("bin/");
        std::fs::write(
            root.join("kestrel-extension.toml"),
            "schema_version = 1\n\
             id = \"dev.test.effect\"\n\
             name = \"Effect\"\n\
             version = \"1.0.0\"\n\
             executable = \"bin/run\"\n\n\
             [[commands]]\n\
             id = \"echo\"\n\
             title = \"Echo\"\n\
             mode = \"action\"\n",
        )
        .expect("the manifest");

        let script = root.join("bin/run");
        std::fs::write(
            &script,
            "#!/usr/bin/env python3\n\
             import json, sys\n\
             for line in sys.stdin:\n\
             \x20   line = line.strip()\n\
             \x20   if not line:\n\
             \x20       continue\n\
             \x20   msg = json.loads(line)\n\
             \x20   method = msg.get('method')\n\
             \x20   if method == 'initialize':\n\
             \x20       out = {'protocol_version': 1, 'commands': ['echo']}\n\
             \x20   elif method == 'shutdown':\n\
             \x20       print(json.dumps({'jsonrpc':'2.0','id':msg['id'],'result':{}}), flush=True)\n\
             \x20       break\n\
             \x20   else:\n\
             \x20       q = msg.get('params', {}).get('query', '<no query>')\n\
             \x20       out = {'effect': {'kind': 'copy-text', 'text': q}}\n\
             \x20   print(json.dumps({'jsonrpc':'2.0','id':msg['id'],'result':out}), flush=True)\n",
        )
        .expect("the script");
        std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .expect("executable");

        let installed = Installed {
            manifest: read_manifest(root).expect("the manifest should parse"),
            root: root.to_path_buf(),
        };
        let runner = Runner::start().expect("the worker should start");
        runner.run(&installed, "echo", "Xin chào", BTreeMap::new());

        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        let finished = loop {
            if let Some((_, finished)) = runner.take() {
                break finished;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the extension never answered"
            );
            std::thread::yield_now();
        };

        match finished {
            // Two claims in one answer: the effect came back, and the text
            // the owner typed reached the extension. The launcher sent an
            // empty query to every command until this was wired, so a
            // command that works on text was given none.
            Finished::Effect(Effect::CopyText { text }) => assert_eq!(text, "Xin chào"),
            other => panic!("expected the query echoed as copy-text, got {other:?}"),
        }
    }

    #[test]
    fn a_declared_preference_reaches_the_extension() {
        // The launcher passed BTreeMap::new() to every extension, so a
        // declared preference reached nobody: an extension needing an API
        // key could be installed, prompted for and stored in the Keychain,
        // and still start with nothing. This drives the whole chain —
        // manifest declaration, resolution, handshake — and makes the
        // extension report what it was actually handed.
        let dir = tempfile::tempdir().expect("a temporary directory");
        let root = dir.path();
        std::fs::create_dir_all(root.join("bin")).expect("bin/");
        std::fs::write(
            root.join("kestrel-extension.toml"),
            "schema_version = 1\n\
             id = \"dev.test.prefs\"\n\
             name = \"Prefs\"\n\
             version = \"1.0.0\"\n\
             executable = \"bin/run\"\n\n\
             [[commands]]\n\
             id = \"show\"\n\
             title = \"Show\"\n\
             mode = \"action\"\n\n\
             [[preferences]]\n\
             id = \"model\"\n\
             title = \"Model\"\n\
             type = \"string\"\n\
             default = \"anthropic/claude-sonnet-4\"\n",
        )
        .expect("the manifest");

        let script = root.join("bin/run");
        std::fs::write(
            &script,
            "#!/usr/bin/env python3\n\
             import json, sys\n\
             model = '<none>'\n\
             for line in sys.stdin:\n\
             \x20   line = line.strip()\n\
             \x20   if not line:\n\
             \x20       continue\n\
             \x20   msg = json.loads(line)\n\
             \x20   method = msg.get('method')\n\
             \x20   if method == 'initialize':\n\
             \x20       prefs = msg.get('params', {}).get('preferences', {})\n\
             \x20       model = prefs.get('model', '<missing>')\n\
             \x20       out = {'protocol_version': 1, 'commands': ['show']}\n\
             \x20   elif method == 'shutdown':\n\
             \x20       print(json.dumps({'jsonrpc':'2.0','id':msg['id'],'result':{}}), flush=True)\n\
             \x20       break\n\
             \x20   else:\n\
             \x20       out = {'effect': {'kind': 'show-message', 'message': model}}\n\
             \x20   print(json.dumps({'jsonrpc':'2.0','id':msg['id'],'result':out}), flush=True)\n",
        )
        .expect("the script");
        std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .expect("executable");

        let installed = Installed {
            manifest: read_manifest(root).expect("the manifest should parse"),
            root: root.to_path_buf(),
        };
        // No store, so the declared default is what should travel.
        let preferences = resolve_preferences(&installed, None);
        assert_eq!(
            preferences.get("model").and_then(serde_json::Value::as_str),
            Some("anthropic/claude-sonnet-4"),
            "the default should resolve before anything is sent"
        );

        let runner = Runner::start().expect("the worker should start");
        runner.run(&installed, "show", "", preferences);

        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        let finished = loop {
            if let Some((_, finished)) = runner.take() {
                break finished;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the extension never answered"
            );
            std::thread::yield_now();
        };

        match finished {
            Finished::Effect(Effect::ShowMessage { message }) => {
                assert_eq!(
                    message, "anthropic/claude-sonnet-4",
                    "the extension should have been handed the preference"
                );
            }
            other => panic!("expected the model echoed back, got {other:?}"),
        }
    }

    #[test]
    fn a_missing_manifest_is_reported_rather_than_panicking() {
        let reason = read_manifest(Path::new("/nonexistent/extension")).unwrap_err();
        assert!(reason.contains(MANIFEST), "{reason}");
    }

    #[test]
    fn a_command_uses_the_timeout_its_manifest_declares() {
        let manifest = read_manifest(&example("hello-bash")).unwrap();
        let declared = manifest.commands[0].timeout_ms;
        let installed = Installed {
            manifest,
            root: example("hello-bash"),
        };
        assert_eq!(
            installed.timeout("hello"),
            Duration::from_millis(u64::try_from(declared).unwrap())
        );
    }

    #[test]
    fn an_unknown_command_falls_back_rather_than_waiting_forever() {
        let installed = Installed {
            manifest: read_manifest(&example("hello-bash")).unwrap(),
            root: example("hello-bash"),
        };
        assert_eq!(installed.timeout("no-such-command"), FALLBACK_TIMEOUT);
    }
}
