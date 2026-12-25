//! Kestrel: a keyboard-first macOS launcher.
//!
//! Runs as a background agent with no Dock icon, summoned by a global hotkey.

use global_hotkey::hotkey::{Code, Modifiers};
use kestrel_core::QuicklinkDestination;
use std::rc::Rc;

use kestrel_core::calc;
use kestrel_core::corpus::{Corpus, Exclusions, ItemId, SearchableItem};
use kestrel_core::layouts::{Layout, Rect, RestoreState};
use kestrel_core::matcher::Matcher;
use kestrel_core::ranking::{UsageHistory, UsageRecord};
use kestrel_core::snippets::SnippetContext;
use kestrel_platform::apps::{self, App};
use kestrel_platform::expansion::{self, Outcome};
use kestrel_platform::hotkey::{Action, Binding, Hotkeys};
use kestrel_platform::instance::Instance;
use kestrel_platform::spotlight::{self, FileResults, FileSearch, SearchError, SearchScope};
use kestrel_platform::system;
use kestrel_platform::watch::AppWatcher;
use kestrel_platform::windows::{self, Frame};
use kestrel_platform::{clipboard, datetime, focus, insertion, permissions};
use kestrel_store::Store;
use kestrel_ui::confirm::{Choice, Confirmation, Outcome as Answer};
use kestrel_ui::panel::Panel;
use kestrel_ui::results::{Emphasis, FileEmptyState, empty_state_for_query, empty_state_for_scope};
use kestrel_ui::results::{ResultList, Row, VISIBLE_ROWS};
use kestrel_ui::runloop;
use kestrel_ui::search::{Command, QueryField};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use objc2_foundation::{MainThreadMarker, NSPoint};
use std::collections::HashMap;
use std::time::Duration;

/// How long the loop waits for an event before checking the hotkey again.
/// Short enough that a press feels immediate, long enough that an idle agent
/// is not spinning: Principle II caps idle CPU at 1% of one core.
const TICK: Duration = Duration::from_millis(40);

const PANEL_WIDTH: f64 = 680.0;

mod actions;
mod alias_cli;
use actions::{Choice as MenuChoice, ExtensionItem};
use kestrel_ui::actions::{ActionMenu, Outcome as MenuOutcome};
mod bus;
mod extension_cli;
mod extensions;
mod logging;
mod quicklink_cli;
mod snippet_cli;
mod update;

fn main() {
    // `kestrel snippet ...` manages snippets and exits. Anything else starts
    // the agent, which is what a launcher does when launched normally.
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("snippet") => std::process::exit(snippet_cli::run(&args[1..])),
        Some("quicklink") => std::process::exit(quicklink_cli::run(&args[1..])),
        Some("alias") => std::process::exit(alias_cli::run(&args[1..])),
        Some("extension") => std::process::exit(extension_cli::run(&args[1..])),
        Some("update") => std::process::exit(check_for_updates()),
        _ => {}
    }

    // Two launchers fight over the hotkey and open the same database twice,
    // so the second asks the first to show itself and leaves.
    let Ok(instance) = Instance::acquire() else {
        eprintln!("kestrel: already running; asked the running copy to open");
        std::process::exit(0);
    };

    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("kestrel must run on the main thread");
        std::process::exit(1);
    };

    // Without this no text field in the application can paste: an agent with
    // no main menu has nowhere for Cmd-V to resolve.
    kestrel_ui::menu::install(mtm);

    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    logging::init();
    let (store, mut catalog) = open_store_and_catalog();

    // A failed watch costs live updates, never the launcher: the owner would
    // need a restart to see a newly installed application, nothing worse.
    let scanner = bus::Scanner::start();
    if scanner.is_none() {
        eprintln!("kestrel: not rescanning applications in the background");
    }
    let mut scanner = scanner;

    // Extensions run on their own worker with their own runtime; a refusal
    // to start costs extensions alone (Principle V).
    let runner = extensions::Runner::start();
    if runner.is_none() {
        eprintln!("kestrel: extension commands are unavailable in this session");
    }

    let watcher = AppWatcher::start();
    if watcher.is_none() {
        eprintln!("kestrel: not watching for new applications; restart to pick them up");
    }

    let (tap, expansion_enabled, exclusions) = start_expansion(store.as_deref());
    expansion::set_keywords(keywords(&catalog.snippets));

    let binding = Binding::default();
    let hotkeys = match bind_hotkeys(binding) {
        Ok(hotkeys) => hotkeys,
        Err(error) => {
            eprintln!("kestrel: {error}");
            std::process::exit(1);
        }
    };
    let mut restore = RestoreState::default();
    let mut trust = permissions::TrustWatcher::new();
    let mut summons = SummonRequests::default();

    let mut surface = Surface::new(mtm);

    eprintln!(
        "kestrel ready: {} applications, press {}",
        catalog.installed.len(),
        binding.describe()
    );

    loop {
        runloop::pump_once(mtm, TICK);

        tick_expansion(
            tap.as_ref(),
            expansion_enabled,
            &exclusions,
            &catalog,
            surface.open,
        );

        // Rescan only while the panel is hidden. A directory walk during a
        // summon would land straight on the interaction path that SC-002
        // constrains, and the owner cannot see a corpus change mid-query.
        // Ask off-thread rather than walking the directories here: the scan
        // costs up to half a second and SC-002 gives the whole interaction
        // path 50 ms.
        if watcher.as_ref().is_some_and(AppWatcher::take_stale)
            && let Some(scanner) = scanner.as_mut()
        {
            scanner.request();
        }

        // An extension answered. Collected whether or not the panel is
        // open: the worker does not stop because the owner looked away,
        // and the answer is held for the next summon rather than dropped.
        if let Some(done) = runner.as_ref().and_then(extensions::Runner::take) {
            surface.show_extension_result(done);
        }

        // Applied only while hidden: the owner cannot see the corpus change
        // under a query they are part way through typing.
        if !surface.open
            && let Some(installed) = scanner.as_mut().and_then(bus::Scanner::take)
        {
            catalog.adopt(installed, store.as_deref());
            expansion::set_keywords(keywords(&catalog.snippets));
        }

        if trust.poll() {
            eprintln!("kestrel: Accessibility granted; window management is live");
        }

        let summoned =
            dispatch_hotkeys(&hotkeys, &mut restore, &trust, mtm) || summons.take(&instance);
        let turn = Turn::plan(surface.open, surface.field.take_focus_lost(), summoned);
        turn.apply(&mut surface, &mut catalog, store.as_deref(), mtm);

        if !surface.open {
            continue;
        }

        // take_dirty runs first so the flag always clears; a gathering
        // index redraws on its own because no keystroke is coming.
        if surface.field.take_dirty() || surface.gathering {
            surface.refresh(&catalog, store.as_deref());
        }

        surface.handle_keys(&catalog, store.as_ref(), runner.as_ref());

        // Once per turn rather than after each of the fifteen places that
        // change the rows. Missing one of those is this project's most
        // repeated defect, and `fit` costs nothing when the height is
        // already right.
        if surface.open {
            surface.fit();
        }
    }
}

/// Everything searchable, rebuilt together.
///
/// These four move as one: a rescan replaces the applications and snippets,
/// and the corpus is derived from both under the same exclusion rules.
/// Threading them separately through every call was how `refresh` and
/// `render` each reached eight parameters.
struct Catalog {
    corpus: Corpus,
    installed: Vec<App>,
    snippets: Vec<kestrel_store::Snippet>,
    quicklinks: Vec<kestrel_store::Quicklink>,
    extensions: Vec<extensions::Installed>,
    rules: Exclusions,
}

impl Catalog {
    fn load(store: Option<&Store>) -> Option<Self> {
        let rules = exclusions(store);
        let installed = apps::discover();
        let snippets = load_snippets(store);
        let quicklinks = load_quicklinks(store);
        let extensions = extensions::load(store);
        let corpus = Corpus::try_from(items(
            &installed,
            &snippets,
            &quicklinks,
            &extensions,
            &rules,
        ))
        .ok()?;
        Some(Self {
            corpus,
            installed,
            snippets,
            quicklinks,
            extensions,
            rules,
        })
    }

    fn adopt(&mut self, installed: Vec<App>, store: Option<&Store>) {
        self.installed = installed;
        self.reload_from_store(store);
    }

    /// Re-reads everything the store owns and rebuilds the corpus.
    ///
    /// Snippets and Quicklinks were read once at startup, so anything added
    /// afterwards — by the CLI, or by the preferences window — stayed
    /// invisible to search until the next restart. The owner saw "No
    /// matches" for something they had just created.
    ///
    /// The installed applications are deliberately not re-read here:
    /// `apps::discover` takes 140-660ms and already has its own watcher.
    fn reload_from_store(&mut self, store: Option<&Store>) {
        self.snippets = load_snippets(store);
        self.quicklinks = load_quicklinks(store);
        self.extensions = extensions::load(store);
        if let Ok(rebuilt) = Corpus::try_from(items(
            &self.installed,
            &self.snippets,
            &self.quicklinks,
            &self.extensions,
            &self.rules,
        )) {
            self.corpus = rebuilt;
        } else {
            logging::record(&logging::Event::FeatureFailure(
                logging::Feature::Search,
                std::io::ErrorKind::Other,
            ));
        }
    }
}

/// What a visible row will do when activated.
///
/// A calculation is not a corpus item: it exists only for the current query,
/// so it cannot be an `ItemId` and cannot be ranked. It is prepended instead,
/// which is also why it always lands on row 0 and starts selected.
enum Hit {
    Calculation {
        plain: String,
    },
    Application(ItemId),
    Snippet {
        id: String,
    },
    SystemCommand(system::Command),
    Quicklink {
        id: String,
    },
    ExtensionCommand {
        ext: String,
        cmd: String,
    },
    Preferences,
    /// Enters file search, which is a mode rather than a result.
    SearchFiles,
    /// A file match, carrying the path that opens it.
    File(String),
    /// A section heading. Nothing happens on it; the arrow keys step over
    /// it and Return never lands here.
    Header,
    ExtensionItem(ExtensionItem),
}

/// The id the preferences entry carries in the corpus.
///
/// A background agent has no menu bar and no Dock icon, so search is the
/// only way in. Until this existed the window could be built and never
/// opened — including the start-at-login switch that the 14-day trial
/// depends on.
const PREFERENCES_ID: &str = "preferences";

/// The id the file-search entry carries in the corpus.
///
/// FR-013 wants file search behind an explicit mode so its results never
/// crowd out applications and commands. Entering it through a command
/// keeps one query field doing one job at a time.
const SEARCH_FILES_ID: &str = "search-files";

/// How many file matches a single query shows.
const FILE_RESULT_LIMIT: std::num::NonZeroUsize = std::num::NonZeroUsize::new(20).unwrap();

/// What the panel is collecting an argument for.
///
/// Quicklinks had this flow and extension commands did not, so an extension
/// could be run and never told what to work on — the launcher sent an empty
/// query every time. Both now take the same path.
enum Awaiting {
    Quicklink(String),
    Extension { ext: String, cmd: String },
}

/// What activating a row asked for.
enum Activation {
    CopyAnswer,
    /// Finished; close the panel.
    Done,
    /// Destructive, so it waits behind a confirmation gate (FR-040).
    Confirm(system::Command),
    /// The Quicklink has a `{query}` placeholder, so it needs an argument
    /// before it can run (FR-044).
    NeedsArgument(String),
    /// An extension command, which runs off the interaction path because
    /// nobody knows how long someone else's program takes.
    RunExtension {
        ext: String,
        cmd: String,
    },
    RunExtensionAction {
        ext: String,
        cmd: String,
        invocation: extensions::Invocation,
    },
    StayOpen,
    /// The preferences window, which is the only way to reach any setting.
    OpenPreferences,
    /// Switches the panel into file search (FR-013).
    EnterFileSearch,
}

fn items(
    installed: &[App],
    snippets: &[kestrel_store::Snippet],
    quicklinks: &[kestrel_store::Quicklink],
    extensions: &[extensions::Installed],
    rules: &Exclusions,
) -> Vec<SearchableItem> {
    use kestrel_core::corpus::{Action, IconRef, ItemSource};

    let apps = installed
        .iter()
        .map(|app| {
            let id = ItemId::App(app.bundle_id.clone());
            let location = app.path.to_string_lossy().into_owned();
            (id, location, app)
        })
        .filter(|(id, location, _)| !rules.excludes(id, location))
        .map(|(id, _, app)| SearchableItem {
            id,
            title: app.name.clone(),
            subtitle: Some(app.bundle_id.clone()),
            keywords: Vec::new(),
            icon: IconRef::BundlePath(app.path.clone()),
            source: ItemSource::Application,
            actions: vec![Action::Open],
        });

    let file_search = std::iter::once(SearchableItem {
        id: ItemId::Command(SEARCH_FILES_ID.to_owned()),
        title: "Search Files".to_owned(),
        subtitle: Some("Kestrel".to_owned()),
        keywords: vec!["find".to_owned(), "file".to_owned(), "spotlight".to_owned()],
        icon: IconRef::SystemSymbol("doc.text.magnifyingglass".into()),
        source: ItemSource::System,
        actions: Vec::new(),
    });

    let preferences = std::iter::once(SearchableItem {
        id: ItemId::Command(PREFERENCES_ID.to_owned()),
        // The same string the row draws. Match positions are counted
        // against this title and applied to that one, so two spellings of
        // the same thing would mark the wrong characters.
        title: "Settings".to_owned(),
        subtitle: Some("Kestrel".to_owned()),
        keywords: vec!["preferences".to_owned(), "options".to_owned()],
        icon: IconRef::SystemSymbol("slider.horizontal.3".into()),
        source: ItemSource::System,
        actions: Vec::new(),
    });

    let commands = system::ALL.iter().map(|command| SearchableItem {
        id: ItemId::Command(command.id().to_owned()),
        title: command.title().to_owned(),
        subtitle: Some("System".to_owned()),
        keywords: Vec::new(),
        icon: IconRef::SystemSymbol("gearshape".into()),
        source: ItemSource::System,
        actions: vec![Action::Run],
    });

    let snippets = snippets.iter().map(|snippet| SearchableItem {
        id: ItemId::Snippet(snippet.id.clone()),
        title: snippet.name.clone(),
        subtitle: Some(preview(&snippet.body)),
        // The keyword is searchable too: the owner who assigned it is the one
        // most likely to type it looking for the snippet.
        keywords: snippet.keyword.clone().into_iter().collect(),
        icon: IconRef::SystemSymbol("text.quote".into()),
        source: ItemSource::Snippet,
        actions: vec![Action::Insert],
    });

    let links = quicklinks.iter().map(|link| SearchableItem {
        id: ItemId::Quicklink(link.id.clone()),
        title: link.name.clone(),
        subtitle: Some(link.destination.clone()),
        keywords: Vec::new(),
        icon: IconRef::SystemSymbol("link".into()),
        source: ItemSource::Quicklink,
        actions: vec![Action::Open],
    });

    // FR-045: an extension's commands sit alongside the built-in ones,
    // attributed to the extension that brought them.
    let extension_commands = extensions.iter().flat_map(|extension| {
        let id = extension.manifest.id.clone();
        extension.manifest.commands.iter().map(move |command| {
            SearchableItem::extension_command(
                &id,
                &command.id,
                &command.title,
                command.subtitle.clone(),
                command.keywords.clone(),
            )
        })
    });

    apps.chain(snippets)
        .chain(commands)
        .chain(links)
        .chain(extension_commands)
        .chain(preferences)
        .chain(file_search)
        .collect()
}

/// Quicklinks the owner has saved.
///
/// A store that will not read them costs the feature and not the launcher,
/// but the loss is reported rather than swallowed: a search with no
/// Quicklinks in it is indistinguishable from having saved none, and the
/// owner would have no reason to look further (FR-065).
fn load_quicklinks(store: Option<&Store>) -> Vec<kestrel_store::Quicklink> {
    let Some(store) = store else {
        return Vec::new();
    };
    report_lost(store.list_quicklinks(), logging::Feature::Quicklinks)
}

/// Snippets the owner has saved. Reported on failure, for the same reason as
/// Quicklinks above.
fn load_snippets(store: Option<&Store>) -> Vec<kestrel_store::Snippet> {
    let Some(store) = store else {
        return Vec::new();
    };
    report_lost(store.list_snippets(), logging::Feature::Snippets)
}

/// Unwraps a list the launcher can live without, saying so when it is gone.
///
/// Returning empty is the right behaviour; doing it quietly is not. Whatever
/// vanished was the owner's, and nothing else will mention it.
fn report_lost<T>(
    read: Result<Vec<T>, kestrel_store::StoreError>,
    feature: logging::Feature,
) -> Vec<T> {
    match read {
        Ok(items) => items,
        Err(error) => {
            eprintln!("kestrel: {feature:?} are unavailable this session: {error}");
            logging::record(&logging::Event::FeatureFailure(
                feature,
                std::io::ErrorKind::Other,
            ));
            Vec::new()
        }
    }
}

/// One line of a snippet body, for the result row.
fn preview(body: &str) -> String {
    const MAX: usize = 60;
    let line = body.lines().next().unwrap_or_default().trim();
    if line.chars().count() > MAX {
        let cut: String = line.chars().take(MAX).collect();
        format!("{cut}...")
    } else {
        line.to_owned()
    }
}

/// Reads the owner's exclusion lists (FR-014). Absent or malformed settings
/// mean "exclude nothing", never a failure to start.
fn exclusions(store: Option<&Store>) -> Exclusions {
    let Some(store) = store else {
        return Exclusions::default();
    };
    let read = |key: &str| -> Vec<String> {
        store
            .preference(key)
            .ok()
            .flatten()
            .and_then(|value| serde_json::from_value::<Vec<String>>(value).ok())
            .unwrap_or_default()
    };
    Exclusions::new(read("excluded_apps"), read("excluded_folders"))
}

/// Shows the running version and opens the releases page.
///
/// Kestrel never fetches a version manifest: Principle I makes an outbound
/// socket in this process a bug, so the browser does the connecting and the
/// owner sees what is on offer before anything is downloaded (FR-060).
fn check_for_updates() -> i32 {
    println!("Kestrel {}", update::current_version());
    match update::open_releases_page() {
        Ok(()) => {
            println!("Opened the releases page in your browser.");
            0
        }
        Err(error) => {
            eprintln!("kestrel: {error}");
            1
        }
    }
}

/// Completes uninstalls that were interrupted part way through.
///
/// `uninstall_extension` removes the row first and sweeps the Keychain and
/// data directory afterwards, so a crash in between leaves a cleanup request
/// behind. `pending_extension_cleanup` exists to find those on startup and
/// nothing was calling it: an interrupted uninstall left credentials and
/// files on disk permanently, with the extension already gone from the list.
fn finish_interrupted_uninstalls(store: &Store) {
    let Ok(pending) = store.pending_extension_cleanup() else {
        return;
    };

    for id in pending {
        if let Err(error) = store.finish_extension_cleanup(&id, &mut |service, account| {
            kestrel_ui::preferences::extensions_tab::sweep(service, account)
        }) {
            // Left in the queue deliberately: the next launch tries again
            // rather than forgetting that something is still on disk.
            eprintln!("kestrel: could not finish removing {id}: {error}");
            logging::record(&logging::Event::FeatureFailure(
                logging::Feature::Extensions,
                std::io::ErrorKind::Other,
            ));
        }
    }
}

/// Whether the Accessibility prompt has been shown this run.
///
/// The prompt opens System Settings, so asking again on every keypress would
/// bury the owner in windows while they are trying to grant it.
static ASKED_FOR_ACCESSIBILITY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Polls for another launch asking this one to open.
///
/// Throttled rather than checked every frame: it is a filesystem probe, the
/// request is rare, and a tenth of a second is below what anyone notices
/// between pressing the hotkey and the panel appearing.
struct SummonRequests {
    last_checked: std::time::Instant,
}

impl Default for SummonRequests {
    fn default() -> Self {
        Self {
            last_checked: std::time::Instant::now(),
        }
    }
}

impl SummonRequests {
    const INTERVAL: std::time::Duration = std::time::Duration::from_millis(100);

    fn take(&mut self, instance: &Instance) -> bool {
        if self.last_checked.elapsed() < Self::INTERVAL {
            return false;
        }
        self.last_checked = std::time::Instant::now();
        instance.take_summon_request()
    }
}

/// What the hotkey does when it is pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Toggle {
    /// The panel was closed: open it.
    Summon,
    /// The panel was open and key: close it and start clean next time.
    Dismiss,
}

/// What one turn of the loop does to the panel before reading its keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Turn {
    /// Close it because the owner clicked away, keeping the query.
    conceal: bool,
    /// Then act on the hotkey, if it was pressed.
    toggle: Option<Toggle>,
}

impl Turn {
    /// Decides the turn from whether the panel is open, whether it lost
    /// focus since the last turn, and whether the hotkey was pressed.
    ///
    /// The click away is settled first. One pump can deliver both the click
    /// and the hotkey, and deciding the toggle on a panel that is open only
    /// because its loss has not been handled yet made the press a dismissal:
    /// the query was wiped and a second press was needed to open it.
    ///
    /// A focus loss on a closed panel is one its own closing caused; there
    /// is nothing left to conceal.
    const fn plan(open: bool, focus_lost: bool, summoned: bool) -> Self {
        let conceal = open && focus_lost;
        let toggle = if !summoned {
            None
        } else if open && !conceal {
            Some(Toggle::Dismiss)
        } else {
            Some(Toggle::Summon)
        };
        Self { conceal, toggle }
    }

    /// Carries the plan out: the click away first, then the hotkey.
    fn apply(
        self,
        surface: &mut Surface,
        catalog: &mut Catalog,
        store: Option<&Store>,
        mtm: MainThreadMarker,
    ) {
        if self.conceal {
            surface.conceal();
        }
        match self.toggle {
            Some(Toggle::Dismiss) => surface.dismiss(),
            Some(Toggle::Summon) => {
                // Cheap next to the 100ms summon budget, and the only
                // thing that makes a snippet saved a moment ago findable.
                catalog.reload_from_store(store);
                expansion::set_keywords(keywords(&catalog.snippets));
                surface.summon(mtm, catalog, store);
            }
            None => {}
        }
    }
}

/// The panel and everything whose state changes with it.
///
/// These move as one: summoning clears the field and rebuilds both the rows
/// and the hits behind them, and a confirmation gate replaces those rows
/// until it is answered. Passing them separately meant eight arguments to
/// anything that touched the panel.
struct Surface {
    panel: Panel,
    field: QueryField,
    list: ResultList,
    shown: Vec<Hit>,
    /// The corpus identifier behind each visible row, where it has one.
    ///
    /// Separate from `shown` because a hit says what Return does and this
    /// says what the row *is* — pinning needs the second, and a calculation
    /// or a file match is not something the corpus can pin.
    shown_ids: Vec<Option<ItemId>>,
    matcher: Matcher,
    open: bool,
    gate: Option<(Confirmation, system::Command)>,
    menu: Option<(ActionMenu<MenuChoice>, usize)>,
    result_rows: Vec<Row>,
    awaiting: Option<Awaiting>,
    /// The command still running, if one is.
    ///
    /// Survives a dismissal: the worker does not stop because the panel
    /// closed, and the owner who looked away during a slow translation
    /// expects to find it waiting, not gone.
    awaiting_extension: Option<String>,
    /// A result that arrived while the panel was closed, held for the next
    /// summon rather than dropped. Dropping it loses work already paid for
    /// — the request was made, the tokens were spent.
    held: Option<extensions::Completion>,
    /// Built the first time it is asked for: it needs the store, and most
    /// sessions never open it.
    preferences: Option<kestrel_ui::preferences::PreferencesWindow>,
    /// Present only while file search is the active mode, which is what
    /// keeps file matches out of the default query (FR-013).
    files: Option<FileSearch>,
    /// What was selected in the application underneath when the panel was
    /// summoned.
    ///
    /// Captured then rather than at activation because by activation the
    /// owner has been typing into the panel, and an application that lost
    /// its selection in the meantime would leave a command with nothing to
    /// work on. The panel never activates, so this reads the application
    /// the owner was actually in.
    selection: Option<String>,
    /// The last answer an extension produced, kept so the owner can act on
    /// it: Cmd-C copies it, Cmd-V puts it where the selection was.
    answer: Option<String>,
    /// Whether the index is still gathering, which is the only reason to
    /// redraw without a keystroke: the answer arrives on its own time.
    gathering: bool,
    /// The text the index is currently answering.
    ///
    /// Polling must not re-send it: `set_query` retires the running query
    /// and starts another, so a poll that re-sent would restart gathering
    /// every tick and never finish.
    file_query: String,
    /// Present when the panel was last closed by clicking somewhere else,
    /// which is the one close that keeps what the owner typed.
    parked: Option<Parked>,
}

/// What a click away leaves for the next summon.
///
/// Escape, the hotkey and a finished action all mean the owner is done, so
/// the next summon starts clean. A click away means they looked somewhere
/// else for a moment; wiping a half-typed query punished that.
struct Parked {
    /// The row that was selected, by what it says rather than where it was:
    /// the summon re-runs the query, and the rows can come back reordered.
    selected: Option<(String, Option<String>)>,
}

impl Surface {
    fn new(mtm: MainThreadMarker) -> Self {
        let (panel, field, list) = build_panel(mtm);
        Self {
            panel,
            field,
            list,
            shown: Vec::new(),
            shown_ids: Vec::new(),
            matcher: Matcher::default(),
            open: false,
            gate: None,
            menu: None,
            result_rows: Vec::new(),
            awaiting: None,
            awaiting_extension: None,
            held: None,
            preferences: None,
            files: None,
            gathering: false,
            selection: None,
            answer: None,
            file_query: String::new(),
            parked: None,
        }
    }

    fn summon(&mut self, mtm: MainThreadMarker, catalog: &Catalog, store: Option<&Store>) {
        // Cleared on the way in as well as on the way out. Relying on the
        // close to have tidied up means every way of closing has to be
        // perfect, and one of them was not: clicking away left the panel
        // showing a finished translation, and Control-Space brought it
        // back instead of a fresh search.
        //
        // The one exception is a click away, which keeps the query: the
        // owner looked somewhere else, they did not finish. What the query
        // produced is still rebuilt below, so a finished translation does
        // not come back — only what was typed does.
        //
        // Work in flight keeps what it was started on. Re-reading would
        // replace it with whatever is selected now — nothing, usually,
        // because the owner clicked away — and Cmd-V would then paste the
        // answer somewhere other than over the text it answers.
        let busy = self.awaiting_extension.is_some() || self.held.is_some();
        let carried = busy.then(|| self.selection.clone()).flatten();
        // Anything queued while the panel was hidden belongs to the session
        // that ended. Opening the preferences window takes key from the
        // panel just before it closes, and left behind, that would close
        // the next summon the moment it opened.
        let _ = self.field.take_commands();
        let _ = self.field.take_focus_lost();
        let parked = self.parked.take();
        if parked.is_none() {
            self.reset();
        }
        // Read before the panel appears, and only here: this is the last
        // moment the application underneath is still the one in front.
        self.selection = carried.or_else(focus::selected_text);
        self.panel.show(mtm);
        self.open = true;
        // `refresh` reads the query itself; a dirty flag left over would
        // render it a second time next turn and lose the selection below.
        let _ = self.field.take_dirty();
        self.refresh(catalog, store);

        // An argument prompt is a single row; there is nothing to restore.
        if self.awaiting.is_none()
            && let Some(selected) = parked.and_then(|parked| parked.selected)
            && let Some(index) = reselect(&self.result_rows, &selected)
        {
            self.list.select(index);
            self.update_footer(store);
        }

        // Work that outlived the last dismissal takes the panel back.
        match (self.held.take(), self.awaiting_extension.clone()) {
            (Some(done), _) => {
                self.render_extension_result(&done);
            }
            (None, Some(running)) => self.show_message(&format!("Running {running}…")),
            (None, None) => {}
        }
    }

    fn dismiss(&mut self) {
        self.panel.hide();
        self.reset();
        self.open = false;
    }

    /// Closes the panel because the owner clicked somewhere else, keeping
    /// what they typed for the next summon.
    ///
    /// Closes from every state. A confirmation or an action menu was a
    /// question put to the owner who was here a moment ago, so both are
    /// dropped rather than kept waiting; the query under them is kept. An
    /// argument half typed is kept with its prompt, since that text is
    /// exactly what the owner would otherwise have to type again.
    ///
    /// Focus is not handed back to anything: the panel never activated
    /// Kestrel, and the owner's click already chose where focus goes.
    fn conceal(&mut self) {
        let source = match &self.menu {
            Some((_, source)) => Some(*source),
            None if self.gate.is_some() => None,
            None => self.list.selected(),
        };
        let selected = source
            .and_then(|index| self.result_rows.get(index))
            .map(|row| (row.title.clone(), row.subtitle.clone()));

        self.panel.hide();
        self.open = false;
        self.gate = None;
        self.menu = None;
        self.parked = Some(Parked { selected });
    }

    /// Returns the panel to the state a summon should find it in.
    ///
    /// Everything here is something a previous session could leave behind:
    /// a confirmation half answered, an argument half typed, a file-search
    /// session, an answer waiting for Cmd-V.
    fn reset(&mut self) {
        self.field.clear();
        let _ = self.field.take_dirty();
        self.gate = None;
        self.menu = None;
        self.result_rows.clear();
        self.awaiting = None;
        self.files = None;
        self.gathering = false;
        self.selection = None;
        self.answer = None;
        self.shown.clear();
        self.panel.set_answering(false);
        self.panel.set_footer("", &[]);
        self.file_query.clear();
        self.field.set_placeholder("Search");
        self.parked = None;
    }

    /// Runs every key pressed since the last turn.
    fn handle_keys(
        &mut self,
        catalog: &Catalog,
        store: Option<&Rc<Store>>,
        runner: Option<&extensions::Runner>,
    ) {
        for command in self.field.take_commands() {
            // A destructive command holds the panel open behind its gate, so
            // keys go there until it is answered.
            if self.gate.is_some() {
                if answer_gate(&mut self.gate, command) {
                    self.dismiss();
                } else {
                    // The answer moved; the rows have to say so.
                    self.paint_gate();
                }
                continue;
            }

            let command = if let Some((menu, source)) = self.menu.as_mut() {
                let source = *source;
                let outcome = menu.handle(command);
                if matches!(outcome, MenuOutcome::Pending) {
                    self.paint_menu();
                    continue;
                }
                self.menu = None;
                self.list.set_rows(&self.result_rows);
                self.list.select(source);
                self.update_footer(store.map(AsRef::as_ref));
                match outcome {
                    MenuOutcome::Choose(MenuChoice::Shortcut(key)) => key,
                    MenuOutcome::Choose(MenuChoice::Declared(action)) => {
                        self.activate_selected(catalog, store, runner, action);
                        continue;
                    }
                    MenuOutcome::Pending | MenuOutcome::Cancelled => continue,
                }
            } else {
                command
            };

            // A Quicklink waiting for its argument takes the typed text on
            // Return; everything else still moves or closes the panel.
            if self.awaiting.is_some() {
                match command {
                    Command::Activate => {
                        if self.run_awaiting(catalog, runner, store.map(AsRef::as_ref)) {
                            self.dismiss();
                        }
                    }
                    Command::Dismiss => self.escape(catalog, store.map(AsRef::as_ref)),
                    // An argument is being typed; there is no answer yet
                    // for Cmd-C or Cmd-V to act on.
                    Command::MoveUp
                    | Command::MoveDown
                    | Command::CopyAnswer
                    | Command::ReplaceSelection
                    | Command::ToggleFavorite
                    | Command::OpenActions => {}
                }
                continue;
            }

            match command {
                Command::OpenActions => self.open_actions(store.map(AsRef::as_ref)),
                Command::MoveDown => {
                    self.list.move_down();
                    self.update_footer(store.map(AsRef::as_ref));
                }
                Command::MoveUp => {
                    self.list.move_up();
                    self.update_footer(store.map(AsRef::as_ref));
                }
                Command::Dismiss => self.escape(catalog, store.map(AsRef::as_ref)),
                Command::CopyAnswer => self.copy_answer(),
                Command::ReplaceSelection => {
                    if let Some(answer) = self.selected_answer().map(str::to_owned) {
                        self.replace_selection(&answer);
                    }
                }
                Command::ToggleFavorite => {
                    if self.files.is_none() {
                        self.toggle_favorite(catalog, store);
                    }
                }
                Command::Activate => self.activate_selected(catalog, store, runner, 0),
            }
        }
    }

    fn activate_selected(
        &mut self,
        catalog: &Catalog,
        store: Option<&Rc<Store>>,
        runner: Option<&extensions::Runner>,
        action: usize,
    ) {
        match self.activate(catalog, store, action) {
            Activation::CopyAnswer => self.copy_answer(),
            Activation::Done => self.dismiss(),
            Activation::StayOpen => {}
            Activation::Confirm(pending) => {
                self.gate = Some((Confirmation::new(format!("{}?", pending.title())), pending));
                self.paint_gate();
            }
            Activation::NeedsArgument(id) => self.await_argument(&id, catalog),
            // The text comes before the run: an extension that
            // translates has nothing to translate otherwise.
            Activation::RunExtension { ext, cmd } => {
                // What the owner had selected is what they meant.
                // Asking them to retype it is the thing this flow
                // exists to avoid; the prompt is the fallback for
                // when there was no selection to read.
                match self.selection.clone() {
                    Some(selected) => self.start_extension(
                        catalog,
                        runner,
                        store.map(AsRef::as_ref),
                        &ext,
                        &cmd,
                        extensions::Invocation::Command(selected),
                    ),
                    None => self.await_extension_argument(catalog, &ext, &cmd),
                }
            }
            Activation::RunExtensionAction {
                ext,
                cmd,
                invocation,
            } => self.start_extension(
                catalog,
                runner,
                store.map(AsRef::as_ref),
                &ext,
                &cmd,
                invocation,
            ),
            Activation::OpenPreferences => {
                self.open_preferences(store);
                self.dismiss();
            }
            Activation::EnterFileSearch => self.enter_file_search(),
        }
    }

    /// Switches the panel into file search, scoped to the owner's home.
    ///
    /// A scope that cannot be probed is reported here rather than on every
    /// keystroke, because the answer will not change while the panel is up.
    fn enter_file_search(&mut self) {
        let home = std::env::home_dir();
        let probed = home
            .as_deref()
            .ok_or(SearchError::InvalidScope)
            .and_then(SearchScope::probe);
        let scope = match probed {
            Ok(scope) => scope,
            Err(error) => {
                let state = empty_state_for_scope(error);
                self.show_message(state.headline());
                return;
            }
        };

        self.files = Some(FileSearch::new(&scope));
        self.field.set_placeholder("Search files");
        self.file_query.clear();
        self.shown.clear();
        self.field.clear();
        let _ = self.field.take_dirty();
        self.show_message("Type to search files");
    }

    /// Shows an empty file-search state on two lines: what happened, then
    /// what to do about it.
    ///
    /// The second line is the point. "Indexing is off for this volume" and
    /// "no files match" are the same shrug without the sentence naming where
    /// to go, and flattening these onto a one-line message threw that away
    /// for every state at once.
    ///
    /// Spotlight also hides results the caller may not read, so a locked
    /// folder and a genuine miss arrive here identical. Naming the folders
    /// turns a false "no matches" into something actionable.
    fn show_file_state(&mut self, state: FileEmptyState) {
        let locked = spotlight::unreadable_folders();
        if matches!(state, FileEmptyState::NoMatches) && !locked.is_empty() {
            self.list.set_two_line_message(
                "No matches Kestrel can see",
                &format!(
                    "It cannot read {}. Grant access in System Settings → \
                     Privacy & Security → Files and Folders.",
                    locked.join(", ")
                ),
            );
            return;
        }
        self.list.set_file_search_state(state);
    }

    /// Rebuilds the rows from the file index for the current query.
    fn refresh_files(&mut self) {
        let Some(files) = self.files.as_mut() else {
            return;
        };
        let query = self.field.query();
        if query.is_empty() {
            self.gathering = false;
            self.shown.clear();
            self.show_message("Type to search files");
            return;
        }

        // Only a changed query goes to the index; a poll just reads what
        // the running one has gathered so far.
        let sent = if query == self.file_query {
            Ok(())
        } else {
            let sent = files.set_query(&query);
            self.file_query.clone_from(&query);
            sent
        };
        let outcome = sent.map(|()| files.results(FILE_RESULT_LIMIT));
        let outcome = match outcome.as_ref() {
            Ok(results) => Ok(results),
            Err(error) => Err(*error),
        };

        if let Some(state) = empty_state_for_query(outcome) {
            // Gathering finishes on the index's schedule, not the typist's,
            // so this is the one state that must be polled again without a
            // keystroke to prompt it.
            self.gathering = matches!(state, FileEmptyState::Gathering);
            self.shown.clear();
            self.show_file_state(state);
            return;
        }
        self.gathering = false;

        let Ok(FileResults::Matches(paths)) = outcome else {
            return;
        };
        let rows: Vec<Row> = paths
            .iter()
            .map(|path| Row {
                emphasis: Emphasis::Normal,
                title: file_label(path),
                subtitle: Some(path.to_string_lossy().into_owned()),
                highlights: Vec::new(),
                // iconForFile answers for any path, not just bundles, so a
                // document shows its own icon for the cost of passing it.
                pinned: false,
                symbol: None,
                icon_path: Some(path.to_string_lossy().into_owned()),
            })
            .collect();
        self.shown = paths
            .iter()
            .map(|path| Hit::File(path.to_string_lossy().into_owned()))
            .collect();
        self.list.set_rows(&rows);
        self.result_rows = rows;
        self.shown_ids.clear();
    }

    /// Shows the preferences window, building it on first use.
    ///
    /// Without a store there is nothing to configure, and saying so beats
    /// opening a window whose every control would fail to save.
    fn open_preferences(&mut self, store: Option<&Rc<Store>>) {
        let Some(store) = store else {
            eprintln!("kestrel: preferences need the database, which did not open");
            return;
        };
        let window = self.preferences.get_or_insert_with(|| {
            kestrel_ui::preferences::PreferencesWindow::new(
                MainThreadMarker::new().expect("the launcher runs on the main thread"),
                Rc::clone(store),
            )
        });
        window.show();
    }

    /// Hands a command to the extension worker and says so.
    ///
    /// The panel stays open: somebody else's program is running and the
    /// owner has nothing to look at until it answers. Closing would hide the
    /// only place its result can appear.
    fn start_extension(
        &mut self,
        catalog: &Catalog,
        runner: Option<&extensions::Runner>,
        store: Option<&Store>,
        ext: &str,
        cmd: &str,
        invocation: extensions::Invocation,
    ) {
        let Some(runner) = runner else {
            self.show_message("Extensions are not running in this session.");
            return;
        };
        let Some(installed) = catalog
            .extensions
            .iter()
            .find(|installed| installed.manifest.id == ext)
        else {
            return;
        };

        // Resolved here because the store lives on this thread, and a
        // secret is read once rather than travelling as a key the worker
        // would have to look up.
        let preferences = extensions::resolve_preferences(installed, store);
        match invocation {
            extensions::Invocation::Command(query) => {
                runner.run(installed, cmd, query, preferences);
            }
            extensions::Invocation::Action { item, action } => {
                runner.run_action(installed, cmd, item, action, preferences);
            }
        }
        self.awaiting_extension = Some(installed.manifest.name.clone());
        self.show_message(&format!("Running {}…", installed.manifest.name));
        // Nothing to open while it runs; Escape is the only key that means
        // anything, so it is the only one named.
        self.panel
            .set_footer(&installed.manifest.name, &[("Esc", "Dismiss")]);
    }

    /// Puts a finished extension command on screen.
    fn show_extension_result(&mut self, done: extensions::Completion) {
        if self.awaiting_extension.take().is_none() {
            return;
        }
        // Holding rather than dropping: the panel being closed says nothing
        // about whether the owner still wants the answer they asked for.
        if !self.open {
            self.held = Some(done);
            return;
        }
        self.render_extension_result(&done);
    }

    /// Puts a finished command's result on screen.
    fn render_extension_result(&mut self, done: &extensions::Completion) {
        self.menu = None;
        let command = &done.command;
        match &done.result {
            extensions::Finished::Items(items) if items.as_slice().is_empty() => {
                self.show_message(&format!("{command} returned nothing"));
            }
            extensions::Finished::Items(items) => self.show_items(&done.ext, command, items),
            extensions::Finished::Effect(effect) => self.perform_effect(&done.ext, command, effect),
            // FR-047 asks for an actionable error rather than silence; the
            // supervisor's own wording already names what went wrong.
            extensions::Finished::Failed(reason) => {
                self.show_message(&format!("{command}: {reason}"));
            }
        }
    }

    /// Puts an extension's results on screen.
    ///
    /// One hit per visible row. Without these the rows on screen and the
    /// hits behind them disagreed, and Return on the second result ran
    /// whatever had been second in the query that launched the command.
    fn show_items(&mut self, ext: &str, command: &str, items: &kestrel_ext::protocol::Items) {
        let (rows, hits): (Vec<_>, Vec<_>) = items
            .as_slice()
            .iter()
            .take(VISIBLE_ROWS)
            .map(|item| extension_item_row(ext, command, item))
            .unzip();
        self.shown = hits;
        self.shown_ids.clear();
        self.list.set_rows(&rows);
        self.result_rows = rows;
        self.update_footer(None);
    }

    /// Escape clears what was typed; a second Escape closes the panel.
    ///
    /// Sizes the panel to what is on screen and puts the field and list
    /// where the new height needs them.
    ///
    /// Called after anything that changes the rows. The top edge does not
    /// move, so the query field stays under the caret the owner is already
    /// looking at.
    fn fit(&mut self) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let content = self.list.content_height();
        self.panel.set_content_height(mtm, content);

        let bottom = Panel::rows_bottom();
        // The list container is always eight rows tall and draws from its
        // own top, so moving its origin is what puts row zero under the
        // query field. The unused rows fall below the panel's edge, where
        // nothing draws them.
        self.list
            .view()
            .setFrameOrigin(NSPoint::new(0.0, bottom + content - MAX_ROWS_HEIGHT));
        // Centred in the query band rather than sitting on its floor, so
        // the text lands in the middle of the space reserved for it.
        let inset = self.field.inset_in(kestrel_ui::panel::QUERY_HEIGHT);
        self.field.view().setFrameOrigin(NSPoint::new(
            18.0,
            bottom + content + kestrel_ui::panel::GAP + inset,
        ));
    }

    /// One key doing two things in sequence beats two keys doing one each:
    /// the owner who mistyped wants the query gone, the owner who is
    /// finished wants the panel gone, and which one they are is answered by
    /// whether anything is typed.
    fn escape(&mut self, catalog: &Catalog, store: Option<&Store>) {
        if self.field.query().is_empty() {
            self.dismiss();
            return;
        }
        self.field.clear();
        let _ = self.field.take_dirty();
        self.refresh(catalog, store);
    }

    /// Draws the confirmation gate: its two choices, the tint on whichever
    /// is chosen, and the keys that answer it.
    ///
    /// One place rather than two. The rows and the selection have to agree,
    /// and the gate tracks its own answer rather than the list's — which is
    /// why it used to draw radio marks instead of relying on the tint.
    fn paint_gate(&mut self) {
        self.shown.clear();
        self.shown_ids.clear();
        self.list.set_rows(&confirmation_rows(self.gate.as_ref()));

        let Some((confirmation, pending)) = self.gate.as_ref() else {
            return;
        };
        self.list.select(match confirmation.choice() {
            Choice::Cancel => 1,
            Choice::Confirm => 2,
        });
        self.panel.set_footer(
            pending.title(),
            &[("↑↓", "Move"), ("↩", "Choose"), ("Esc", "Cancel")],
        );
    }

    /// What the panel is listing, for the footer's left side.
    ///
    /// Naming the mode is what stops the keys on the right from looking
    /// like they belong to the whole application rather than to what is on
    /// screen right now.
    fn context_label(&self) -> String {
        if self.files.is_some() {
            return "Files".to_owned();
        }
        if self.awaiting.is_some() {
            return "Argument".to_owned();
        }
        if let Some(running) = &self.awaiting_extension {
            return running.clone();
        }
        "Applications".to_owned()
    }

    fn selected_hit(&self) -> Option<&Hit> {
        self.list.selected().and_then(|index| self.shown.get(index))
    }

    fn selected_answer(&self) -> Option<&str> {
        match self.selected_hit() {
            Some(Hit::Calculation { plain }) => Some(plain),
            None => self.answer.as_deref(),
            _ => None,
        }
    }

    fn copy_answer(&mut self) {
        if let Some(answer) = self.selected_answer() {
            clipboard::write_text(answer);
            self.dismiss();
        }
    }

    fn pinned(&self, store: Option<&Store>) -> Option<bool> {
        let id = self.shown_ids.get(self.list.selected()?)?.as_ref()?;
        Some(store?.is_favorite(&favorite_key(id)).unwrap_or(false))
    }

    fn open_actions(&mut self, store: Option<&Store>) {
        if let Some(source) = self.list.selected()
            && let Some(menu) = self
                .shown
                .get(source)
                .and_then(|hit| hit.action_menu(self.pinned(store)))
        {
            self.menu = Some((menu, source));
            self.paint_menu();
        }
    }

    fn paint_menu(&mut self) {
        if let Some((menu, source)) = &self.menu {
            self.list.set_actions(menu);
            self.panel.set_footer(
                &self.result_rows[*source].title,
                &[("↑↓", "Move"), ("↩", "Choose"), ("Esc", "Cancel")],
            );
        }
    }

    /// Says what Cmd-Return would do to the row under the selection.
    ///
    /// Not what it just did. A footer holding "Pinned" after the fact is a
    /// label that has stopped describing anything — the owner reported it
    /// as text that got stuck, which is exactly what it was.
    fn update_footer(&mut self, store: Option<&Store>) {
        if self.awaiting.is_some() {
            self.panel
                .set_footer("Argument", &[("↩", "Run"), ("Esc", "Cancel")]);
            return;
        }
        let hit = self.selected_hit();
        self.panel.set_answering(self.selected_answer().is_some());
        if self.answer.is_some() && hit.is_none() {
            return;
        }
        let context = self.context_label();
        let mut keys = Vec::new();
        let has_actions = hit.is_some_and(Hit::has_actions);
        if has_actions {
            keys.push(("⌘K", "Actions"));
        }
        let context = match hit {
            Some(Hit::ExtensionItem(item)) => {
                if has_actions {
                    keys.push(("↩", "Run"));
                }
                keys.push(("Esc", "Dismiss"));
                &item.cmd
            }
            Some(Hit::Calculation { .. }) => {
                keys.extend([("⌘V", "Replace Selection"), ("↩", "Copy")]);
                "Calculator"
            }
            _ => {
                if has_actions {
                    if let Some(pinned) = self.pinned(store) {
                        keys.push(("⌘↩", if pinned { "Unpin" } else { "Pin" }));
                    }
                    keys.push(("↩", "Open"));
                }
                if self.files.is_some() {
                    keys.push(("Esc", "Close"));
                }
                &context
            }
        };
        self.panel.set_footer(context, &keys);
    }

    /// Pins the selected row, or unpins it, and says which it became.
    ///
    /// Only items the corpus knows can be pinned: a calculation and a file
    /// match are results, not things with a place on a shelf.
    fn toggle_favorite(&mut self, catalog: &Catalog, store: Option<&Rc<Store>>) {
        let Some(store) = store else {
            self.panel
                .set_footer("Favourites need the database, which did not open", &[]);
            return;
        };
        let Some(id) = self
            .list
            .selected()
            .and_then(|index| self.shown_ids.get(index))
            .and_then(Option::as_ref)
        else {
            self.panel.set_footer("Nothing here can be pinned", &[]);
            return;
        };

        match store.toggle_favorite(&favorite_key(id), now_seconds()) {
            // No announcement: `refresh` calls `update_footer`, which says
            // what the key would do to the row as it now stands. Saying
            // "Pinned" here would put a message about the past in the slot
            // that describes the present.
            Ok(_) => self.refresh(catalog, Some(store)),
            Err(error) => {
                eprintln!("kestrel: {error}");
                self.panel.set_footer("Could not change favourites", &[]);
            }
        }
    }

    /// Puts an answer where the owner's selection was.
    ///
    /// The panel is dismissed first: insertion goes to whatever holds
    /// focus, and the application underneath only has it again once this
    /// is out of the way. Typing over a selection replaces it, which is
    /// what makes this a replacement rather than an insertion.
    ///
    /// `orderOut` returns before the window server has moved focus, so the
    /// wait is not politeness — pasting immediately sends Cmd-V while
    /// Kestrel still holds it, and the text lands in the panel that is on
    /// its way out instead of in the owner's document.
    fn replace_selection(&mut self, answer: &str) {
        self.dismiss();
        wait_for_focus_to_return();
        if let Err(error) = insertion::insert(answer, 0) {
            eprintln!("kestrel: {error}");
            logging::record(&logging::Event::FeatureFailure(
                logging::Feature::Extensions,
                std::io::ErrorKind::Other,
            ));
        }
    }

    /// Carries out what an extension asked the launcher to do.
    ///
    /// This is how an extension hands back an answer rather than a list: a
    /// translation to copy, a rewritten sentence to paste where the owner
    /// was typing, a page to open. Insertion happens before the panel
    /// closes, the same order snippet insertion uses, because the panel
    /// never took keyboard focus from the application underneath.
    fn perform_effect(&mut self, ext: &str, command: &str, effect: &kestrel_ext::protocol::Effect) {
        use kestrel_ext::protocol::Effect;

        match effect {
            Effect::None => self.show_message(&format!("{command} finished")),
            Effect::CopyText { text } => {
                clipboard::write_text(text);
                self.show_message("Copied");
            }
            Effect::PasteText { text } => {
                if let Err(error) = insertion::insert(text, 0) {
                    eprintln!("kestrel: {error}");
                    logging::record(&logging::Event::FeatureFailure(
                        logging::Feature::Extensions,
                        std::io::ErrorKind::Other,
                    ));
                    self.show_message(&format!("Could not paste: {error}"));
                    return;
                }
                self.dismiss();
            }
            Effect::OpenUrl { url } => self.open_destination(command, url),
            Effect::OpenPath { path } => self.open_destination(command, path),
            Effect::ShowMessage { message } => {
                self.answer = Some(message.clone());
                self.shown.clear();
                self.list.set_answer(message);
                self.panel.set_answering(true);
                self.panel
                    .set_footer("Answer", &[("⌘V", "Replace the selection"), ("⌘C", "Copy")]);
            }
            Effect::ShowItems { items } => self.show_items(ext, command, items),
        }
    }

    /// Opens a destination an extension named, saying so if it will not open.
    fn open_destination(&mut self, command: &str, destination: &str) {
        if let Err(error) = apps::open_destination(destination, None) {
            eprintln!("kestrel: {error}");
            self.show_message(&format!("{command}: {error}"));
            return;
        }
        self.dismiss();
    }

    /// Replaces the rows with a single line of text.
    ///
    /// The hits go with them. A message occupies row zero and stays
    /// selectable, so leaving the previous query's hits in place meant
    /// Return on "Running Hello…" activated whatever had been first before.
    fn show_message(&mut self, message: &str) {
        // `set_message` rather than a one-row list: a row is indented into
        // the icon gutter and drawn as an attributed string, which carries
        // its own paragraph style and so ignored the field's truncation —
        // a long message was cut mid-character with no ellipsis to say so.
        self.shown.clear();
        self.shown_ids.clear();
        self.list.set_message(message);
        self.answer = None;
        self.update_footer(None);
    }

    /// Switches the panel into argument entry for a Quicklink.
    fn await_argument(&mut self, id: &str, catalog: &Catalog) {
        let Some(link) = catalog.quicklinks.iter().find(|l| l.id == id) else {
            return;
        };
        self.awaiting = Some(Awaiting::Quicklink(id.to_owned()));
        self.field.set_placeholder("Argument");
        self.field.clear();
        let _ = self.field.take_dirty();
        self.list.set_rows(&[Row {
            emphasis: Emphasis::Normal,
            title: link.name.clone(),
            subtitle: Some("Type an argument, then Return".to_owned()),
            highlights: Vec::new(),
            pinned: false,
            symbol: None,
            icon_path: None,
        }]);
        self.update_footer(None);
    }

    /// Substitutes the typed text into the waiting Quicklink and opens it.
    fn run_awaiting(
        &mut self,
        catalog: &Catalog,
        runner: Option<&extensions::Runner>,
        store: Option<&Store>,
    ) -> bool {
        let Some(awaiting) = self.awaiting.take() else {
            return true;
        };
        let typed = self.field.query();
        // The argument has been taken, so the field is a query again even
        // when the panel stays open for an extension's answer.
        self.field.set_placeholder("Search");
        match awaiting {
            Awaiting::Quicklink(id) => {
                if let Some(link) = catalog.quicklinks.iter().find(|l| l.id == id) {
                    open_quicklink(link, &typed);
                }
                true
            }
            Awaiting::Extension { ext, cmd } => {
                self.start_extension(
                    catalog,
                    runner,
                    store,
                    &ext,
                    &cmd,
                    extensions::Invocation::Command(typed),
                );
                // The panel stays open: the extension is running and its
                // answer has nowhere else to appear.
                false
            }
        }
    }

    /// Switches the panel into argument entry for an extension command.
    fn await_extension_argument(&mut self, catalog: &Catalog, ext: &str, cmd: &str) {
        let title = catalog
            .extensions
            .iter()
            .find(|installed| installed.manifest.id == ext)
            .and_then(|installed| {
                installed
                    .manifest
                    .commands
                    .iter()
                    .find(|declared| declared.id == cmd)
            })
            .map_or_else(|| cmd.to_owned(), |declared| declared.title.clone());

        self.awaiting = Some(Awaiting::Extension {
            ext: ext.to_owned(),
            cmd: cmd.to_owned(),
        });
        self.field.set_placeholder("Text");
        self.shown.clear();
        self.field.clear();
        let _ = self.field.take_dirty();
        self.list.set_rows(&[Row {
            emphasis: Emphasis::Normal,
            title,
            subtitle: Some("Type the text, then Return".to_owned()),
            highlights: Vec::new(),
            pinned: false,
            symbol: None,
            icon_path: None,
        }]);
        self.update_footer(None);
    }

    /// Rebuilds the rows for the current query.
    ///
    /// Repeats if the text moved while the search ran: a fast typist can
    /// commit another character mid-render, and showing a prefix they have
    /// already moved past reads as lag.
    fn refresh(&mut self, catalog: &Catalog, store: Option<&Store>) {
        const MAX_CATCHUP: usize = 4;
        self.menu = None;
        self.answer = None;
        self.panel.set_answering(false);

        // While an argument is being typed the text is not a query. Running
        // the corpus search over it replaced the prompt with "No matches"
        // and made a working command look broken: Return still ran it with
        // exactly what had been typed, and the panel said otherwise.
        if self.awaiting.is_some() {
            // Its own footer: the one left by the state before it names
            // keys that do nothing here, which is worse than naming none.
            self.update_footer(store);
            return;
        }

        if self.files.is_some() {
            self.refresh_files();
            self.update_footer(store);
            return;
        }

        for _ in 0..MAX_CATCHUP {
            let (rendered, rows) = render(
                &mut self.matcher,
                &self.field,
                &mut self.list,
                &mut self.shown,
                &mut self.shown_ids,
                catalog,
                store,
            );
            self.result_rows = rows;
            if rendered == self.field.query() {
                self.update_footer(store);
                return;
            }
        }
    }

    fn activate(&self, catalog: &Catalog, store: Option<&Rc<Store>>, action: usize) -> Activation {
        let Some(index) = self.list.selected() else {
            return Activation::Done;
        };
        let Some(hit) = self.shown.get(index) else {
            return Activation::Done;
        };

        let bundle_id = match hit {
            Hit::Calculation { .. } => return Activation::CopyAnswer,
            Hit::Snippet { id } => {
                insert_snippet(id, &catalog.snippets);
                return Activation::Done;
            }
            Hit::SystemCommand(command) => {
                if command.is_destructive() {
                    return Activation::Confirm(*command);
                }
                run_system_command(*command);
                return Activation::Done;
            }
            Hit::Preferences => return Activation::OpenPreferences,
            Hit::SearchFiles => return Activation::EnterFileSearch,
            Hit::File(path) => {
                if let Err(error) = apps::open_destination(path, None) {
                    eprintln!("kestrel: {error}");
                    logging::record(&logging::Event::FeatureFailure(
                        logging::Feature::Search,
                        std::io::ErrorKind::Other,
                    ));
                }
                return Activation::Done;
            }
            Hit::ExtensionCommand { ext, cmd } => {
                return Activation::RunExtension {
                    ext: ext.clone(),
                    cmd: cmd.clone(),
                };
            }
            Hit::Quicklink { id } => {
                let Some(link) = catalog.quicklinks.iter().find(|l| &l.id == id) else {
                    return Activation::Done;
                };
                // A Quicklink with no placeholder has everything it needs, so
                // it runs now rather than asking for an argument it will not
                // use (FR-044).
                return match QuicklinkDestination::parse(&link.destination) {
                    Ok(destination) if destination.has_query() => {
                        Activation::NeedsArgument(id.clone())
                    }
                    Ok(_) => {
                        open_quicklink(link, "");
                        Activation::Done
                    }
                    Err(error) => {
                        eprintln!("kestrel: {}: {error}", link.name);
                        Activation::Done
                    }
                };
            }
            Hit::Application(ItemId::App(bundle_id)) => bundle_id,
            Hit::ExtensionItem(item) => return item.activation(action),
            Hit::Header | Hit::Application(_) => {
                return Activation::Done;
            }
        };
        let Some(app) = catalog.installed.iter().find(|a| &a.bundle_id == bundle_id) else {
            return Activation::Done;
        };

        if let Err(error) = apps::launch(app) {
            eprintln!("kestrel: {error}");
            logging::record(&logging::Event::FeatureFailure(
                logging::Feature::Launcher,
                std::io::ErrorKind::Other,
            ));
            return Activation::Done;
        }

        // Recording the choice is what makes the next search rank it first. A
        // failure here costs ranking quality, never the launch that happened.
        if let Some(store) = store.as_ref()
            && let Err(error) =
                store.record_selection(bundle_id, &self.field.query(), now_seconds())
        {
            eprintln!("kestrel: could not record selection: {error}");
        }

        Activation::Done
    }
}

fn extension_item_row(ext: &str, cmd: &str, item: &kestrel_ext::protocol::Item) -> (Row, Hit) {
    let row = Row {
        emphasis: Emphasis::Normal,
        title: item.title.clone(),
        subtitle: item.subtitle.clone(),
        highlights: Vec::new(),
        pinned: false,
        symbol: None,
        icon_path: None,
    };
    let hit = Hit::ExtensionItem(ExtensionItem::new(ext, cmd, item));
    (row, hit)
}

/// The name a file shows, falling back to the whole path when it has none.
fn file_label(path: &std::path::Path) -> String {
    path.file_name().map_or_else(
        || path.to_string_lossy().into_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// The row for an entry that opens a mode or window rather than running
/// something, or nothing for any other item.
fn mode_row(id: &ItemId, indices: &[u32]) -> Option<(Row, Hit)> {
    let ItemId::Command(command) = id else {
        return None;
    };
    let (title, symbol, hit) = match command.as_str() {
        PREFERENCES_ID => ("Settings", "slider.horizontal.3", Hit::Preferences),
        SEARCH_FILES_ID => ("Search Files", "doc.text.magnifyingglass", Hit::SearchFiles),
        _ => return None,
    };
    Some((
        Row {
            emphasis: Emphasis::Normal,
            title: title.to_owned(),
            subtitle: Some("Kestrel".to_owned()),
            highlights: indices.to_vec(),
            pinned: false,
            symbol: Some(symbol.to_owned()),
            icon_path: None,
        },
        hit,
    ))
}

/// The row for an extension command, attributed to the extension that
/// brought it (FR-045), or nothing if the manifest no longer declares it.
fn extension_row(catalog: &Catalog, id: &ItemId, indices: &[u32]) -> Option<(Row, Hit)> {
    let ItemId::Extension { ext, cmd } = id else {
        return None;
    };
    let installed = catalog
        .extensions
        .iter()
        .find(|installed| &installed.manifest.id == ext)?;
    let command = installed
        .manifest
        .commands
        .iter()
        .find(|declared| &declared.id == cmd)?;

    Some((
        Row {
            emphasis: Emphasis::Normal,
            title: command.title.clone(),
            // Named so a result is never mistaken for one the launcher itself
            // provides.
            subtitle: Some(installed.manifest.name.clone()),
            highlights: indices.to_vec(),
            // The manifest has declared an icon since US6 and nothing read
            // it, so every extension command showed the same blank gutter.
            pinned: false,
            symbol: None,
            icon_path: installed
                .manifest
                .icon
                .as_ref()
                .map(|icon| installed.root.join(icon).to_string_lossy().into_owned()),
        },
        Hit::ExtensionCommand {
            ext: ext.clone(),
            cmd: cmd.clone(),
        },
    ))
}

fn render(
    matcher: &mut Matcher,
    field: &QueryField,
    list: &mut ResultList,
    shown: &mut Vec<Hit>,
    shown_ids: &mut Vec<Option<ItemId>>,
    catalog: &Catalog,
    store: Option<&Store>,
) -> (String, Vec<Row>) {
    let query = field.query();
    let now = now_seconds();
    let usage = history(store, &query);
    let alias = alias_target(store, &query);

    let mut results = matcher.search(&catalog.corpus, &query, &usage, now, alias.as_ref());

    // With nothing typed the panel is a shelf, not a search: what the owner
    // pinned comes first, under its own heading, and everything the ranker
    // suggests follows under another. With a query there are no sections —
    // the list is an answer to what was typed.
    // Read whatever is typed: the sections are an empty-query idea, but the
    // mark beside a pinned row is what tells the owner, mid-search, that
    // this is one of theirs — there is no heading overhead to say it.
    let favorites = pinned_keys(store);
    let split = if query.is_empty() && !favorites.is_empty() {
        let count = partition_pinned(&mut results, &favorites);
        (count > 0).then_some(count)
    } else {
        None
    };

    shown.clear();
    shown_ids.clear();
    let mut rows = Vec::with_capacity(VISIBLE_ROWS);

    // An answer goes above the applications because when a query evaluates,
    // that is almost always what was wanted; anything else that happens to
    // match "12*7" is a coincidence.
    if let Some(answer) = calc::evaluate(&query) {
        rows.push(Row {
            // The reason the panel was summoned, so it is drawn as the
            // answer rather than as one more row in a list.
            emphasis: Emphasis::Answer,
            title: answer.display.clone(),
            subtitle: Some(query.clone()),
            highlights: Vec::new(),
            pinned: false,
            symbol: Some("equal".to_owned()),
            icon_path: None,
        });
        shown.push(Hit::Calculation {
            plain: answer.plain,
        });
        // A sum is an answer, not a thing with a place on a shelf.
        shown_ids.push(None);
    }

    build_rows(
        &results,
        &Sections {
            split,
            pinned: &favorites,
        },
        &mut rows,
        shown,
        shown_ids,
        catalog,
    );

    if rows.is_empty() {
        let message = if query.is_empty() {
            "Type to search applications"
        } else {
            "No matches"
        };
        list.set_message(message);
    } else {
        list.set_rows(&rows);
    }

    (query, rows)
}

/// Where the row a click away left selected sits once the query has been
/// run again, if it is still there.
fn reselect(rows: &[Row], selected: &(String, Option<String>)) -> Option<usize> {
    rows.iter()
        .position(|row| row.title == selected.0 && row.subtitle == selected.1)
}

/// Applies one keystroke to an open confirmation gate, running the command
/// if it was confirmed. Reports whether the gate closed.
fn answer_gate(gate: &mut Option<(Confirmation, system::Command)>, command: Command) -> bool {
    let Some((confirmation, pending)) = gate.as_mut() else {
        return false;
    };

    match confirmation.handle(command) {
        Answer::Pending => false,
        Answer::Cancelled => {
            *gate = None;
            true
        }
        Answer::Confirmed => {
            let pending = *pending;
            *gate = None;
            run_system_command(pending);
            true
        }
    }
}

/// The two rows a confirmation gate shows, with the selected one marked.
///
/// Cancel is listed first and selected, so the gate opens on the safe answer.
fn confirmation_rows(gate: Option<&(Confirmation, system::Command)>) -> Vec<Row> {
    let Some((confirmation, _)) = gate else {
        return Vec::new();
    };
    // Both choices are drawn, and the chosen one is marked. Before this the
    // gate rendered a fixed prompt and the word "Cancel", never redrew, and
    // never showed Confirm at all: moving changed the answer with nothing on
    // screen to say so, so the gate looked like it ignored the arrow keys.
    // No radio marks. They existed because the selection was invisible;
    // now the tint says which choice is current, the same way it does for
    // every other row, and ●/○ is a web form pattern for something chosen
    // with arrow keys.
    let choice = |title: &str, emphasis| Row {
        emphasis,
        title: title.to_owned(),
        subtitle: None,
        highlights: Vec::new(),
        pinned: false,
        symbol: None,
        icon_path: None,
    };
    vec![
        Row {
            emphasis: Emphasis::Question,
            title: confirmation.prompt().to_owned(),
            subtitle: None,
            highlights: Vec::new(),
            pinned: false,
            symbol: None,
            icon_path: None,
        },
        choice("Cancel", Emphasis::Normal),
        choice("Confirm", Emphasis::Danger),
    ]
}

/// Substitutes an argument into a Quicklink and opens the result.
///
/// Parsing again here rather than carrying the parsed value: the destination
/// borrows from the record, and re-parsing a string this short costs nothing
/// next to opening an application.
fn open_quicklink(link: &kestrel_store::Quicklink, argument: &str) {
    let destination = match QuicklinkDestination::parse(&link.destination) {
        Ok(destination) => destination,
        Err(error) => {
            eprintln!("kestrel: {}: {error}", link.name);
            return;
        }
    };

    if let Err(error) = apps::open_destination(
        &destination.substitute(argument),
        link.opens_with.as_deref(),
    ) {
        eprintln!("kestrel: {}: {error}", link.name);
        logging::record(&logging::Event::FeatureFailure(
            logging::Feature::Quicklinks,
            std::io::ErrorKind::Other,
        ));
    }
}

/// Runs a system command, reporting a refused permission by name rather than
/// leaving the owner with a command that silently did nothing (FR-058).
fn run_system_command(command: system::Command) {
    let Err(error) = command.run() else {
        return;
    };
    eprintln!("kestrel: {}: {error}", command.title());

    match error {
        system::CommandError::AutomationDenied { .. } => {
            logging::record(&logging::Event::PermissionDenied(
                logging::Permission::Automation,
                logging::GrantFailure::Denied,
            ));
        }
        system::CommandError::Failed { .. } => {
            logging::record(&logging::Event::FeatureFailure(
                logging::Feature::System,
                std::io::ErrorKind::Other,
            ));
        }
    }
}

/// Resolves a snippet's placeholders and types it into the application that
/// had focus before the panel was summoned.
///
/// The clock and the clipboard are read here because `kestrel-core` resolves
/// placeholders without touching either.
fn insert_snippet(id: &str, snippets: &[kestrel_store::Snippet]) {
    let Some(snippet) = snippets.iter().find(|s| s.id == id) else {
        return;
    };
    let (text, caret_from_end) = resolve_snippet(snippet);
    if let Err(error) = insertion::insert(&text, caret_from_end) {
        eprintln!("kestrel: {error}");
        logging::record(&logging::Event::FeatureFailure(
            logging::Feature::Snippets,
            std::io::ErrorKind::Other,
        ));
    }
}

/// Resolves a snippet's placeholders into text and a caret offset counted
/// from the end, which is what both the panel and keyword expansion need.
///
/// The clock and the clipboard are read here because `kestrel-core` resolves
/// placeholders without touching either.
fn resolve_snippet(snippet: &kestrel_store::Snippet) -> (String, usize) {
    let date = datetime::today();
    let time = datetime::now();
    // A clipboard that will not read turns {clipboard} into nothing, which
    // looks like an empty clipboard rather than a failure. Worth recording.
    let clipboard = clipboard::read_text().unwrap_or_else(|| {
        logging::record(&logging::Event::FeatureFailure(
            logging::Feature::Clipboard,
            std::io::ErrorKind::Other,
        ));
        String::new()
    });
    let context = SnippetContext {
        date: &date,
        time: &time,
        clipboard: &clipboard,
    };

    let resolved = kestrel_core::snippets::resolve(&snippet.body, &context);
    let caret_from_end = resolved
        .text
        .encode_utf16()
        .count()
        .saturating_sub(resolved.caret_utf16);
    (resolved.text, caret_from_end)
}

/// Turns ranked results into rows, inserting the two section headings when
/// the panel is showing a shelf rather than an answer.
/// How a result set is grouped and which of it the owner pinned.
///
/// Passed together because they come from the same question — what is on
/// the shelf — and separately they would be two more arguments on a
/// function that already takes six.
struct Sections<'a> {
    /// Where Suggestions begin, when the panel is showing a shelf.
    split: Option<usize>,
    pinned: &'a std::collections::HashSet<String>,
}

fn build_rows(
    results: &[kestrel_core::matcher::MatchResult],
    sections: &Sections<'_>,
    rows: &mut Vec<Row>,
    shown: &mut Vec<Hit>,
    shown_ids: &mut Vec<Option<ItemId>>,
    catalog: &Catalog,
) {
    for (index, result) in results.iter().enumerate() {
        let pinned = sections.pinned.contains(&favorite_key(&result.item_id));
        if rows.len() >= VISIBLE_ROWS {
            break;
        }
        if let Some(count) = sections.split {
            if index == 0 {
                push_header(rows, shown, shown_ids, "Favourites");
            } else if index == count {
                push_header(rows, shown, shown_ids, "Suggestions");
            }
        }
        if rows.len() >= VISIBLE_ROWS {
            break;
        }
        if let ItemId::Snippet(id) = &result.item_id {
            let Some(snippet) = catalog.snippets.iter().find(|s| &s.id == id) else {
                continue;
            };
            rows.push(Row {
                emphasis: Emphasis::Normal,
                title: snippet.name.clone(),
                subtitle: Some(preview(&snippet.body)),
                highlights: result.indices.clone(),
                pinned,
                symbol: Some("text.quote".to_owned()),
                icon_path: None,
            });
            shown.push(Hit::Snippet { id: id.clone() });
            shown_ids.push(Some(result.item_id.clone()));
            continue;
        }

        if let Some((row, hit)) = extension_row(catalog, &result.item_id, &result.indices) {
            rows.push(row);
            shown.push(hit);
            shown_ids.push(Some(result.item_id.clone()));
            continue;
        }

        if let ItemId::Quicklink(id) = &result.item_id {
            let Some(link) = catalog.quicklinks.iter().find(|l| &l.id == id) else {
                continue;
            };
            rows.push(Row {
                emphasis: Emphasis::Normal,
                title: link.name.clone(),
                subtitle: Some(link.destination.clone()),
                highlights: result.indices.clone(),
                pinned,
                symbol: Some("link".to_owned()),
                icon_path: None,
            });
            shown.push(Hit::Quicklink { id: id.clone() });
            shown_ids.push(Some(result.item_id.clone()));
            continue;
        }

        if let Some((row, hit)) = mode_row(&result.item_id, &result.indices) {
            rows.push(row);
            shown.push(hit);
            shown_ids.push(Some(result.item_id.clone()));
            continue;
        }

        if let ItemId::Command(id) = &result.item_id {
            let Some(command) = system::ALL.iter().find(|c| c.id() == id) else {
                continue;
            };
            rows.push(Row {
                emphasis: Emphasis::Normal,
                title: command.title().to_owned(),
                subtitle: Some(if command.is_destructive() {
                    "System - asks first".to_owned()
                } else {
                    "System".to_owned()
                }),
                highlights: result.indices.clone(),
                pinned,
                symbol: Some("gearshape".to_owned()),
                icon_path: None,
            });
            shown.push(Hit::SystemCommand(*command));
            shown_ids.push(Some(result.item_id.clone()));
            continue;
        }

        let ItemId::App(bundle_id) = &result.item_id else {
            continue;
        };
        let Some(app) = catalog.installed.iter().find(|a| &a.bundle_id == bundle_id) else {
            continue;
        };
        rows.push(Row {
            emphasis: Emphasis::Normal,
            title: app.name.clone(),
            subtitle: Some(app.bundle_id.clone()),
            highlights: result.indices.clone(),
            pinned,
            symbol: None,
            icon_path: Some(app.path.to_string_lossy().into_owned()),
        });
        shown.push(Hit::Application(result.item_id.clone()));
        shown_ids.push(Some(result.item_id.clone()));
    }
}

/// Adds a section heading to the three parallel lists at once.
///
/// They are built together and read by index, so a heading pushed into one
/// and not the others silently shifts every row after it.
fn push_header(
    rows: &mut Vec<Row>,
    shown: &mut Vec<Hit>,
    shown_ids: &mut Vec<Option<ItemId>>,
    title: &str,
) {
    rows.push(Row {
        emphasis: Emphasis::Heading,
        title: title.to_owned(),
        subtitle: None,
        highlights: Vec::new(),
        pinned: false,
        symbol: None,
        icon_path: None,
    });
    shown.push(Hit::Header);
    shown_ids.push(None);
}

/// The keys the owner has pinned, or none when the store cannot say.
fn pinned_keys(store: Option<&Store>) -> std::collections::HashSet<String> {
    store
        .and_then(|store| store.list_favorites().ok())
        .map(|keys| keys.into_iter().collect())
        .unwrap_or_default()
}

/// Moves pinned results to the front, keeping each group's order, and
/// reports how many ended up there.
fn partition_pinned(
    results: &mut [kestrel_core::matcher::MatchResult],
    pinned: &std::collections::HashSet<String>,
) -> usize {
    let mut front = 0;
    for index in 0..results.len() {
        if pinned.contains(&favorite_key(&results[index].item_id)) {
            results[front..=index].rotate_right(1);
            front += 1;
        }
    }
    front
}

/// The string a favourite is stored under.
///
/// Prefixed by kind so an application and a snippet that happen to share
/// an identifier cannot pin each other. Stable across restarts because
/// every part of it comes from the item's own identity, not from where it
/// happened to sit in a list.
fn favorite_key(id: &ItemId) -> String {
    match id {
        ItemId::App(bundle_id) => format!("app:{bundle_id}"),
        ItemId::Command(command) => format!("command:{command}"),
        ItemId::Snippet(snippet) => format!("snippet:{snippet}"),
        ItemId::Quicklink(link) => format!("quicklink:{link}"),
        ItemId::File(path) => format!("file:{path}"),
        ItemId::Extension { ext, cmd } => format!("extension:{ext}:{cmd}"),
    }
}

/// Blocks until the frontmost application is no longer this one.
///
/// Hiding a window is a request, not an event: `orderOut` returns at once
/// and the window server moves focus afterwards. Anything that must land in
/// the application underneath has to wait for that, and the only honest
/// signal is the frontmost process changing.
///
/// Gives up after a short deadline rather than hanging. A paste that goes
/// to the wrong place is bad; a launcher that stops responding is worse.
fn wait_for_focus_to_return() {
    const DEADLINE: std::time::Duration = std::time::Duration::from_millis(600);
    const STEP: std::time::Duration = std::time::Duration::from_millis(20);

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    // pid_t is i32 on macOS; naming it i32 keeps libc out of this crate.
    let ours = i32::try_from(std::process::id()).unwrap_or(-1);
    let started = std::time::Instant::now();

    while started.elapsed() < DEADLINE {
        // Pumping rather than sleeping: the focus change is delivered to
        // this run loop, so a sleep would wait for something that cannot
        // arrive while it waits.
        runloop::pump_until(mtm, STEP);
        if focus::frontmost_pid().is_none_or(|front| front != ours) {
            return;
        }
    }
}

/// Opens the store and builds the search corpus.
///
/// A store that will not open costs learned ranking, not the launcher:
/// matching still works, so it degrades rather than exits. A corpus that
/// cannot be built leaves nothing to search, so that does exit.
fn open_store_and_catalog() -> (Option<Rc<Store>>, Catalog) {
    let store = match Store::open() {
        Ok(store) => {
            let store = Rc::new(store);
            // A store that opened after recovering is not the same as one
            // that opened normally: the owner's snippets, Quicklinks and
            // aliases are gone. Saying nothing would let them discover that
            // by finding an empty list, with no idea why or where the old
            // file went. Quickstart scenario 3e expects this to be reported.
            if let Some(recovery) = store.recovery() {
                eprintln!("kestrel: {recovery}");
                logging::record(&logging::Event::FeatureFailure(
                    logging::Feature::Store,
                    std::io::ErrorKind::InvalidData,
                ));
            }
            finish_interrupted_uninstalls(&store);
            Some(store)
        }
        Err(error) => {
            eprintln!("kestrel: running without learned ranking: {error}");
            logging::record(&logging::Event::FeatureFailure(
                logging::Feature::Store,
                std::io::ErrorKind::Other,
            ));
            let _ = error;
            None
        }
    };

    let Some(catalog) = Catalog::load(store.as_deref()) else {
        eprintln!("kestrel: could not build the search corpus");
        std::process::exit(1);
    };

    (store, catalog)
}

/// Runs every hotkey pressed since the last turn, reporting whether summon
/// was among them.
fn dispatch_hotkeys(
    hotkeys: &Hotkeys,
    restore: &mut RestoreState,
    trust: &permissions::TrustWatcher,
    mtm: MainThreadMarker,
) -> bool {
    let mut summoned = false;
    for action in hotkeys.poll() {
        match action {
            Action::Summon => summoned = true,
            Action::Layout(name) => apply_layout(&name, restore, trust, mtm),
            Action::Command(_) => {}
        }
    }
    summoned
}

/// Claims the summon combination and the default layout combinations.
///
/// A layout combination the system or another application already owns is
/// reported and skipped: losing one arrangement is not a reason to refuse to
/// start, while losing summon is (FR-037).
fn bind_hotkeys(summon: Binding) -> Result<Hotkeys, kestrel_platform::hotkey::BindingError> {
    let mut hotkeys = Hotkeys::new()?;
    hotkeys.bind(summon, Action::Summon)?;

    let layout_modifiers = Modifiers::CONTROL | Modifiers::ALT;
    for (code, name) in [
        (Code::ArrowLeft, "left-half"),
        (Code::ArrowRight, "right-half"),
        (Code::ArrowUp, "maximize"),
        (Code::ArrowDown, "center"),
        (Code::KeyN, "next-display"),
        (Code::KeyR, "restore"),
    ] {
        let Ok(binding) = Binding::new(layout_modifiers, code) else {
            continue;
        };
        if let Err(error) = hotkeys.bind(binding, Action::Layout(name.to_owned())) {
            eprintln!("kestrel: no hotkey for {name}: {error}");
        }
    }

    Ok(hotkeys)
}

/// Maps a stored layout name to its geometry. Restore is not a layout, so it
/// has no entry here and is handled by the caller.
fn layout_named(name: &str) -> Option<Layout> {
    Some(match name {
        "left-half" => Layout::LeftHalf,
        "right-half" => Layout::RightHalf,
        "top-half" => Layout::TopHalf,
        "bottom-half" => Layout::BottomHalf,
        "maximize" => Layout::Maximize,
        "center" => Layout::Center,
        "reasonable-size" => Layout::ReasonableSize,
        _ => return None,
    })
}

/// Rearranges the focused window.
///
/// The frame is captured before the first arrangement so restore returns the
/// window to where the owner had it, not to the previous arrangement.
fn apply_layout(
    name: &str,
    restore: &mut RestoreState,
    trust: &permissions::TrustWatcher,
    mtm: MainThreadMarker,
) {
    if !trust.trusted() {
        // FR-058 asks for the permission at the point the feature is used,
        // with an explanation. Asked once per run: the prompt opens System
        // Settings, and a held layout key would otherwise reopen it on every
        // repeat.
        if !ASKED_FOR_ACCESSIBILITY.swap(true, std::sync::atomic::Ordering::Relaxed) {
            eprintln!(
                "kestrel: window management needs Accessibility, which lets Kestrel {}",
                permissions::Permission::Accessibility.enables()
            );
            let _ = permissions::request_trust();
        }
        logging::record(&logging::Event::PermissionDenied(
            logging::Permission::Accessibility,
            logging::GrantFailure::Denied,
        ));
        return;
    }

    let Some(window) = windows::focused_window() else {
        eprintln!("kestrel: no focused window");
        return;
    };
    let Some(current) = windows::frame(&window, mtm) else {
        eprintln!("kestrel: could not read the window's frame");
        return;
    };

    let key = windows::window_key(&window);
    let target = if name == "restore" {
        let Some(original) = restore.take(key) else {
            eprintln!("kestrel: nothing to restore for this window");
            return;
        };
        original
    } else {
        restore.capture_if_absent(key, to_rect(current));
        let displays = windows::visible_frames(mtm);
        let Some(index) = windows::display_of(current, &displays) else {
            eprintln!("kestrel: the window is not on any display");
            return;
        };
        if name == "next-display" {
            let Some(moved) = windows::next_display_frame(current, &displays) else {
                eprintln!("kestrel: only one display");
                return;
            };
            to_rect(moved)
        } else {
            let Some(layout) = layout_named(name) else {
                eprintln!("kestrel: no layout called {name}");
                return;
            };
            layout.target(to_rect(displays[index]), to_rect(current))
        }
    };

    if let Err(error) = windows::set_frame(&window, to_frame(target), mtm) {
        eprintln!("kestrel: {error}");
        logging::record(&logging::Event::FeatureFailure(
            logging::Feature::Windows,
            std::io::ErrorKind::Other,
        ));
    }
}

const fn to_rect(frame: Frame) -> Rect {
    Rect {
        x: frame.x,
        y: frame.y,
        width: frame.width,
        height: frame.height,
    }
}

const fn to_frame(rect: Rect) -> Frame {
    Frame {
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
    }
}

/// Builds the panel and the query field and result list it contains.
/// The tallest the rows area ever gets: the eight rows the list can draw.
const MAX_ROWS_HEIGHT: f64 = 38.0 * 8.0;

fn build_panel(mtm: MainThreadMarker) -> (Panel, QueryField, ResultList) {
    // The field is built first so the panel can share its command queue:
    // Cmd-C and Cmd-V have to be claimed before the field editor sees them,
    // and they must arrive in order with the navigation keys around them.
    let field = QueryField::new(mtm, PANEL_WIDTH - 36.0);
    let panel = Panel::new(mtm, field.shared());
    panel.content_view().addSubview(field.view());

    // Always eight rows tall. `fit` moves it so row zero sits under the
    // query field, and the rows past the end fall below the panel's edge
    // where nothing draws them.
    let list = ResultList::new(mtm, PANEL_WIDTH, MAX_ROWS_HEIGHT);
    panel.content_view().addSubview(list.view());

    // The footer is created with the panel and so sits under everything
    // added here. Once the panel is short, the list reaches the bottom and
    // would cover it.
    panel.raise_footer();

    (panel, field, list)
}

/// Starts the keyword tap and reads the settings that govern it.
///
/// Returns no tap when Input Monitoring is refused, which costs this one
/// feature and leaves the launcher working (Principle V). Settings are read
/// once here rather than per keystroke; without a readable store the shipped
/// exclusions still apply, so a broken database cannot turn expansion loose
/// on applications it should decline.
fn start_expansion(store: Option<&Store>) -> (Option<expansion::Tap>, bool, Vec<String>) {
    let tap = expansion::Tap::start();

    // Asked directly, because the tap cannot answer it. CGEventTapCreate
    // returns a valid port whether or not Input Monitoring was granted and
    // then silently delivers nothing, so a tap that exists proves only that
    // macOS was willing to make one. Without this the owner types a keyword,
    // nothing happens, and the launcher has not noticed either (FR-058).
    let listening = permissions::Permission::InputMonitoring.state();

    // A tap that exists can still be switched off, which is how a refused
    // grant usually looks from inside the process: no error, no events.
    // Reported separately from the permission because they can disagree,
    // and the owner needs to know which one is the problem.
    if let Some(live) = tap.as_ref() {
        if live.is_enabled() {
            eprintln!("kestrel: keyword expansion is listening");
        } else {
            eprintln!(
                "kestrel: the keystroke tap was created but macOS switched it off,\n\
                 so no keyword will expand. This is what a refused Input\n\
                 Monitoring grant looks like from inside."
            );
        }
    }

    if tap.is_none() || listening != permissions::State::Granted {
        eprintln!(
            "kestrel: keyword expansion is off — grant Input Monitoring to \"Kestrel\" in\n\
             System Settings > Privacy & Security > Input Monitoring, then restart Kestrel.\n\
             Everything else works without it."
        );
        logging::record(&logging::Event::PermissionDenied(
            logging::Permission::InputMonitoring,
            logging::GrantFailure::Denied,
        ));
    }
    let enabled = store.is_some_and(|store| store.expansion_enabled().unwrap_or(true));
    let exclusions = store
        .and_then(|store| store.expansion_exclusions().ok())
        .unwrap_or_else(|| {
            kestrel_store::DEFAULT_EXPANSION_EXCLUSIONS
                .iter()
                .map(|id| (*id).to_owned())
                .collect()
        });
    (tap, enabled, exclusions)
}

/// Does one turn of expansion work and reports anything the owner should know.
///
/// While the panel is open the owner is typing into Kestrel's own field, so
/// nothing typed there is a keyword meant for another application.
fn tick_expansion(
    tap: Option<&expansion::Tap>,
    enabled: bool,
    exclusions: &[String],
    catalog: &Catalog,
    panel_open: bool,
) {
    let Some(tap) = tap else { return };
    if panel_open {
        expansion::reset();
        return;
    }

    let outcome = expansion::drain(
        tap,
        enabled,
        focus::frontmost_bundle_id,
        exclusions,
        |keyword| {
            catalog
                .snippets
                .iter()
                .find(|snippet| snippet.keyword.as_deref() == Some(keyword))
                .map(resolve_snippet)
        },
    );

    match outcome {
        Some(Outcome::Declined { keyword, why }) => {
            eprintln!("kestrel: did not expand '{keyword}': {why}");
        }
        Some(Outcome::Failed { keyword, error }) => {
            eprintln!("kestrel: could not expand '{keyword}': {error}");
            // FR-065 wants the target application named, not just that an
            // insertion failed: which application refused it is the whole
            // diagnostic.
            if let Some(app) = focus::frontmost_bundle_id()
                .and_then(|id| catalog.installed.iter().find(|a| a.bundle_id == id))
            {
                logging::record(&logging::Event::InsertionFailure(app, &error));
            }
        }
        Some(Outcome::Expanded(_)) | None => {}
    }
}

/// Every keyword currently assigned, which is what the tap watches for.
fn keywords(snippets: &[kestrel_store::Snippet]) -> Vec<String> {
    snippets
        .iter()
        .filter_map(|snippet| snippet.keyword.clone())
        .collect()
}

fn history(store: Option<&Store>, query: &str) -> UsageHistory {
    let mut history = UsageHistory::new();
    let Some(store) = store else { return history };

    for key in std::iter::once("").chain((!query.is_empty()).then_some(query)) {
        let Ok(records) = store.usage_for_query(key) else {
            continue;
        };
        let bucket: HashMap<ItemId, UsageRecord> = records
            .into_iter()
            .map(|record| {
                (
                    ItemId::App(record.item_id),
                    UsageRecord {
                        score: narrow(record.score),
                        last_used_at: record.last_used_at,
                    },
                )
            })
            .collect();
        history.insert(key.to_owned(), bucket);
    }
    history
}

fn alias_target(store: Option<&Store>, query: &str) -> Option<ItemId> {
    if query.is_empty() {
        return None;
    }
    store
        .as_ref()?
        .resolve_alias(query)
        .ok()
        .flatten()
        .map(ItemId::App)
}

/// The store keeps scores as f64 and the ranker takes f32. Scores are small
/// decayed counts, so the narrowing loses nothing a ranking can perceive; the
/// clamp is what stops a corrupted row from producing a non-finite score.
#[expect(
    clippy::cast_possible_truncation,
    reason = "clamped into finite f32 range on the line below; narrowing is the intent"
)]
fn narrow(value: f64) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, f64::from(f32::MAX)) as f32
    } else {
        0.0
    }
}

fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kestrel_core::corpus::ItemSource;

    fn reference(name: &str) -> extensions::Installed {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../examples/extensions/{name}"));
        extensions::Installed {
            manifest: extensions::read_manifest(&root).expect("reference manifest"),
            root,
            // A fixture must never write into the example it is driving.
            data_dir: std::env::temp_dir().join("kestrel-test-extension-data"),
        }
    }

    #[test]
    fn a_snippet_and_a_quicklink_saved_after_startup_become_searchable() {
        // The owner created both with the CLI while Kestrel was running and
        // got "No matches" for each. Catalog read them once at startup and
        // only the application watcher ever re-read them, so anything saved
        // afterwards — by the CLI or by the preferences window — did not
        // exist as far as search was concerned until the next restart.
        let dir = tempfile::tempdir().expect("a temporary directory");
        let mut store =
            Store::open_at(dir.path().join("kestrel.db")).expect("the store should open");

        // A catalog as it stands just after startup, with nothing saved yet.
        let mut catalog = Catalog {
            corpus: Corpus::try_from(items(&[], &[], &[], &[], &Exclusions::default()))
                .expect("the corpus should build"),
            installed: Vec::new(),
            snippets: Vec::new(),
            quicklinks: Vec::new(),
            extensions: Vec::new(),
            rules: Exclusions::default(),
        };

        store
            .create_snippet(kestrel_store::SnippetDraft {
                name: "Địa chỉ nhà",
                body: "123 Lê Lợi",
                keyword: None,
                group_label: None,
            })
            .expect("the snippet should save");
        store
            .create_quicklink(kestrel_store::QuicklinkDraft {
                name: "GitHub",
                destination: "https://github.com",
                opens_with: None,
            })
            .expect("the quicklink should save");

        catalog.reload_from_store(Some(&store));

        // Reaching the corpus is the claim, not merely reaching the list:
        // the owner searched for these and the search is what failed.
        let mut matcher = Matcher::default();
        let found = |matcher: &mut Matcher, query: &str| {
            !matcher
                .search(&catalog.corpus, query, &UsageHistory::new(), 0, None)
                .is_empty()
        };
        assert!(
            found(&mut matcher, "Địa chỉ nhà"),
            "a snippet saved after startup must be searchable without a restart"
        );
        assert!(
            found(&mut matcher, "GitHub"),
            "a quicklink saved after startup must be searchable without a restart"
        );
    }

    #[test]
    fn rebuilding_the_corpus_fits_inside_the_summon_budget() {
        // reload_from_store now runs on every summon so a snippet saved a
        // moment ago is findable. Rebuilding the corpus is the expensive
        // half of it, and SC-001 gives the whole summon 100ms.
        let installed: Vec<App> = (0..300)
            .map(|n| App {
                name: format!("Application {n}"),
                bundle_id: format!("com.example.app{n}"),
                path: std::path::PathBuf::from(format!("/Applications/App{n}.app")),
            })
            .collect();
        let snippets: Vec<kestrel_store::Snippet> = Vec::new();
        let quicklinks: Vec<kestrel_store::Quicklink> = Vec::new();

        let started = std::time::Instant::now();
        let built = items(
            &installed,
            &snippets,
            &quicklinks,
            &[],
            &Exclusions::default(),
        );
        let corpus = Corpus::try_from(built).expect("the corpus should build");
        let elapsed = started.elapsed();

        drop(corpus);
        assert!(
            elapsed < std::time::Duration::from_millis(20),
            "rebuilding took {elapsed:?}, which eats the summon budget"
        );
        println!("corpus rebuild for 300 applications: {elapsed:?}");
    }

    #[test]
    fn pinned_results_move_to_the_front_without_shuffling_either_group() {
        // The order inside each group is the ranker's answer and the
        // owner's shelf order; neither is ours to rearrange.
        use kestrel_core::matcher::MatchResult;

        let make = |id: ItemId| MatchResult {
            item_id: id,
            tier: kestrel_core::matcher::MatchTier::Scattered,
            score: 0.0,
            final_score: 0.0,
            indices: Vec::new(),
        };
        let mut results = vec![
            make(ItemId::App("a".into())),
            make(ItemId::App("pinned-1".into())),
            make(ItemId::App("b".into())),
            make(ItemId::App("pinned-2".into())),
            make(ItemId::App("c".into())),
        ];
        let pinned: std::collections::HashSet<String> =
            ["app:pinned-1".to_owned(), "app:pinned-2".to_owned()]
                .into_iter()
                .collect();

        let count = partition_pinned(&mut results, &pinned);

        assert_eq!(count, 2);
        let order: Vec<String> = results.iter().map(|r| favorite_key(&r.item_id)).collect();
        assert_eq!(
            order,
            ["app:pinned-1", "app:pinned-2", "app:a", "app:b", "app:c"]
        );
    }

    #[test]
    fn a_favourite_key_cannot_collide_across_kinds() {
        // An application and a snippet that happen to share an identifier
        // would otherwise pin and unpin each other.
        assert_ne!(
            favorite_key(&ItemId::App("x".into())),
            favorite_key(&ItemId::Snippet("x".into()))
        );
        assert_eq!(
            favorite_key(&ItemId::Extension {
                ext: "e".into(),
                cmd: "c".into()
            }),
            "extension:e:c"
        );
    }

    #[test]
    fn preferences_is_reachable_from_search() {
        // A background agent has no Dock icon and no menu bar, so search is
        // the only way in. Until this entry existed the window could be
        // built and never opened — including the start-at-login switch the
        // 14-day trial depends on.
        let built = items(&[], &[], &[], &[], &Exclusions::default());
        let found = built
            .iter()
            .find(|item| matches!(&item.id, ItemId::Command(id) if id == PREFERENCES_ID))
            .expect("preferences should be searchable");

        assert_eq!(found.title, "Settings");
        assert!(
            found.keywords.iter().any(|k| k == "preferences"),
            "the old name has to keep finding it"
        );
        assert!(matches!(
            mode_row(&found.id, &[]),
            Some((_, Hit::Preferences))
        ));
    }

    #[test]
    fn file_search_is_reachable_from_search() {
        // FR-013 wants file search explicitly invoked. Everything behind it
        // — MDQuery, scope probing, the empty states — was written and had
        // no caller, so no query could reach a file.
        let built = items(&[], &[], &[], &[], &Exclusions::default());
        let found = built
            .iter()
            .find(|item| matches!(&item.id, ItemId::Command(id) if id == SEARCH_FILES_ID))
            .expect("file search should be searchable");

        assert_eq!(found.title, "Search Files");
        assert!(matches!(
            mode_row(&found.id, &[]),
            Some((_, Hit::SearchFiles))
        ));
    }

    #[test]
    fn an_installed_extensions_commands_reach_the_corpus() {
        // FR-045: without this, search lists applications and snippets while
        // an installed extension's commands are nowhere, which is how the
        // whole of US6 stayed unreachable.
        let hello = reference("hello-bash");
        let expected = hello.manifest.commands[0].id.clone();
        let built = items(&[], &[], &[], &[hello], &Exclusions::default());

        let found = built
            .iter()
            .find(|item| matches!(&item.id, ItemId::Extension { cmd, .. } if cmd == &expected))
            .expect("the command should be in the corpus");

        assert!(matches!(&found.source, ItemSource::Extension(_)));
    }

    fn catalog_with(extensions: Vec<extensions::Installed>) -> Catalog {
        let built = items(&[], &[], &[], &extensions, &Exclusions::default());
        Catalog {
            corpus: Corpus::try_from(built).expect("corpus"),
            installed: Vec::new(),
            snippets: Vec::new(),
            quicklinks: Vec::new(),
            extensions,
            rules: Exclusions::default(),
        }
    }

    #[test]
    fn extension_rows_keep_their_subtitle_and_only_offer_their_own_action() {
        let items: kestrel_ext::protocol::Items = serde_json::from_str(r#"[
            {"id":"note","title":"Greeting","subtitle":"Read only"},
            {"id":"message","title":"Greeting","actions":[{"id":"open","title":"Open"},{"id":"copy","title":"Copy","primary":true}]}
        ]"#).unwrap();
        let [note, message] = items.as_slice() else {
            panic!("expected two items")
        };
        let (row, hit) = extension_item_row("dev.test", "hello", note);
        assert_eq!(row.title, "Greeting");
        assert_eq!(row.subtitle.as_deref(), Some("Read only"));
        assert!(hit.action_menu(None).is_none());
        let Hit::ExtensionItem(note) = hit else {
            panic!("expected extension item")
        };
        assert!(matches!(note.activation(0), Activation::StayOpen));
        let (_, hit) = extension_item_row("dev.test", "hello", message);
        let Hit::ExtensionItem(message) = hit else {
            panic!("expected extension item")
        };
        assert!(
            matches!(message.activation(0), Activation::RunExtensionAction {ext, cmd, invocation: extensions::Invocation::Action {item, action}} if (ext.as_str(), cmd.as_str(), item.as_str(), action.as_str()) == ("dev.test", "hello", "message", "copy"))
        );
    }

    #[test]
    fn choosing_a_secondary_action_builds_its_own_invocation() {
        let item = serde_json::from_str(r#"{"id":"number","title":"42","actions":[{"id":"paste","title":"Insert"},{"id":"copy","title":"Copy","primary":true}]}"#).unwrap();
        let (_, hit) = extension_item_row("dev.calc", "calculate", &item);
        let mut menu = hit.action_menu(None).unwrap();
        menu.handle(Command::MoveDown);
        let MenuOutcome::Choose(MenuChoice::Declared(index)) = menu.handle(Command::Activate)
        else {
            panic!("expected a declared action")
        };
        let Hit::ExtensionItem(item) = hit else {
            panic!("expected extension item")
        };
        assert!(
            matches!(item.activation(index), Activation::RunExtensionAction {ext, cmd, invocation: extensions::Invocation::Action {item, action}} if (ext.as_str(), cmd.as_str(), item.as_str(), action.as_str()) == ("dev.calc", "calculate", "number", "paste"))
        );
    }

    #[test]
    fn built_in_choices_dispatch_the_existing_shortcuts() {
        for (hit, pinned, first, last) in [
            (
                Hit::Preferences,
                Some(true),
                Command::Activate,
                Command::ToggleFavorite,
            ),
            (
                Hit::File("test.txt".into()),
                None,
                Command::Activate,
                Command::Activate,
            ),
            (
                Hit::Calculation { plain: "42".into() },
                None,
                Command::CopyAnswer,
                Command::ReplaceSelection,
            ),
        ] {
            let mut menu = hit.action_menu(pinned).unwrap();
            for expected in [first, last] {
                assert!(
                    matches!(menu.handle(Command::Activate), MenuOutcome::Choose(MenuChoice::Shortcut(key)) if key == expected)
                );
                menu.handle(Command::MoveDown);
            }
        }
        assert!(Hit::Header.action_menu(None).is_none());
    }

    #[test]
    fn a_result_row_names_the_extension_that_brought_the_command() {
        // FR-045 asks for visible attribution. The corpus item carries
        // ItemSource::Extension, but the owner never sees that — they see
        // this row, and until it is checked the attribution is a claim.
        let hello = reference("hello-bash");
        let expected_name = hello.manifest.name.clone();
        let cmd = hello.manifest.commands[0].id.clone();
        let catalog = catalog_with(vec![hello]);

        let id = ItemId::Extension {
            ext: "dev.example.hello-bash".to_owned(),
            cmd: cmd.clone(),
        };
        let (row, hit) = extension_row(&catalog, &id, &[]).expect("a row for an installed command");

        assert_eq!(row.subtitle.as_deref(), Some(expected_name.as_str()));
        assert!(matches!(hit, Hit::ExtensionCommand { cmd: got, .. } if got == cmd));
    }

    #[test]
    fn a_command_its_manifest_no_longer_declares_produces_no_row() {
        // An extension can be updated with a command removed while a stale
        // corpus entry survives. Showing it would offer something that
        // cannot run.
        let catalog = catalog_with(vec![reference("hello-bash")]);
        let id = ItemId::Extension {
            ext: "dev.example.hello-bash".to_owned(),
            cmd: "withdrawn".to_owned(),
        };
        assert!(extension_row(&catalog, &id, &[]).is_none());
    }

    #[test]
    fn identically_named_commands_from_two_extensions_stay_distinct() {
        // The spec's named edge case. ItemId::Extension carries the owning
        // extension, so one cannot shadow the other.
        let bash = reference("hello-bash");
        let python = reference("hello-python");
        assert_eq!(
            bash.manifest.commands[0].id, python.manifest.commands[0].id,
            "the references share a command name, which is what makes this a test"
        );

        let built = items(&[], &[], &[], &[bash, python], &Exclusions::default());
        // Filtered because items() also carries the built-in system commands,
        // which have nothing to do with what this is testing.
        let ids: Vec<&ItemId> = built
            .iter()
            .map(|item| &item.id)
            .filter(|id| matches!(id, ItemId::Extension { .. }))
            .collect();
        assert_eq!(ids.len(), 2, "both commands should survive");
        assert_ne!(ids[0], ids[1], "they must not collapse into one id");
    }

    fn row(title: &str, subtitle: Option<&str>) -> Row {
        Row {
            emphasis: Emphasis::Normal,
            title: title.to_owned(),
            subtitle: subtitle.map(str::to_owned),
            highlights: Vec::new(),
            pinned: false,
            symbol: None,
            icon_path: None,
        }
    }

    #[test]
    fn a_click_away_comes_back_to_the_row_it_left_even_when_the_rows_move() {
        // The summon after a click away runs the kept query again, and the
        // ranking can change in between: a launch counts toward it, and a
        // rescan can add an application. Restoring by position would put
        // the selection on whatever moved into that slot.
        let selected = ("Safari".to_owned(), Some("com.apple.Safari".to_owned()));
        let rebuilt = [
            row(
                "Safari Technology Preview",
                Some("com.apple.SafariTechnologyPreview"),
            ),
            row("Safari", Some("com.apple.Safari")),
        ];
        assert_eq!(reselect(&rebuilt, &selected), Some(1));

        // Two rows can share a title; the subtitle is what tells them apart.
        let same_title = [
            row("Safari", Some("/Volumes/Old/Safari.app")),
            row("Safari", Some("com.apple.Safari")),
        ];
        assert_eq!(reselect(&same_title, &selected), Some(1));

        // Gone is gone: the list keeps its own first selectable row rather
        // than landing somewhere arbitrary.
        assert_eq!(reselect(&[row("Notes", None)], &selected), None);
    }

    /// Runs one turn's plan against what `conceal`, `dismiss` and `summon`
    /// do to the query: concealing parks it, dismissing drops it, and a
    /// summon shows it again only if it was parked. Returns whether the
    /// panel ends the turn open, and whether the query survived.
    fn after(open: bool, focus_lost: bool, summoned: bool) -> (bool, bool) {
        let turn = Turn::plan(open, focus_lost, summoned);
        let (mut open, mut kept) = (open, true);
        if turn.conceal {
            open = false;
        }
        match turn.toggle {
            Some(Toggle::Dismiss) => (open, kept) = (false, false),
            // Only a query parked this turn is in play here; one parked
            // by an earlier turn is the same path through `summon`.
            Some(Toggle::Summon) => (open, kept) = (true, turn.conceal),
            None => {}
        }
        (open, kept)
    }

    #[test]
    fn a_click_away_and_the_hotkey_in_one_pump_reopen_with_the_query() {
        // One pump can deliver both. Deciding the hotkey first saw a panel
        // still marked open, dismissed it, wiped the query, and left the
        // owner pressing Control-Space a second time to get it back.
        let turn = Turn::plan(true, true, true);
        assert_eq!(
            turn,
            Turn {
                conceal: true,
                toggle: Some(Toggle::Summon),
            }
        );
        assert_eq!(after(true, true, true), (true, true), "open, query kept");
    }

    #[test]
    fn the_hotkey_and_a_click_away_keep_their_own_meanings_apart() {
        // The hotkey on a panel that still has focus is a dismissal.
        assert_eq!(Turn::plan(true, false, true).toggle, Some(Toggle::Dismiss));
        assert_eq!(after(true, false, true), (false, false));
        // A click away alone closes and keeps the query for later.
        assert_eq!(
            Turn::plan(true, true, false),
            Turn {
                conceal: true,
                toggle: None,
            }
        );
        // A loss reported by the panel's own closing is not a click away.
        assert_eq!(
            Turn::plan(false, true, true),
            Turn {
                conceal: false,
                toggle: Some(Toggle::Summon),
            }
        );
        assert_eq!(Turn::plan(false, true, false).toggle, None);
    }
}
