//! Reports whether keyword expansion can actually work right now (spike S-04).
//!
//! Creating an event tap succeeds even when Input Monitoring is refused:
//! macOS hands back a valid port and then never delivers anything. So a
//! started tap proves nothing, and the only honest test is to count what
//! arrives. That is what this does.
//!
//! Listen-only. It types nothing, moves nothing, and changes nothing. Run it,
//! then type in whichever field you are testing and watch the count.

use kestrel_platform::expansion::{self, Refusal};
use kestrel_platform::focus::{self, FieldKind};
use kestrel_platform::permissions;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use objc2_foundation::MainThreadMarker;
use std::time::Duration;

/// Long enough to switch to another application and type a few words.
const WINDOW: Duration = Duration::from_secs(20);
const KEYWORD: &str = "kestrelprobe";

fn main() {
    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("must run on the main thread");
        std::process::exit(1);
    };

    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    println!("Permissions\n");
    for permission in permissions::Permission::ALL {
        println!(
            "  {:<17} {:?}{}",
            permission.title(),
            permission.state(),
            match permission.state() {
                permissions::State::Unknown => " (no API answers this; only a refusal reveals it)",
                _ => "",
            }
        );
    }
    let trusted = permissions::Permission::Accessibility.state() == permissions::State::Granted;

    let Some(tap) = expansion::Tap::start() else {
        println!("  Input Monitoring  tap could not be created at all");
        std::process::exit(1);
    };
    println!(
        "  Event tap       created, enabled={} {}",
        tap.is_enabled(),
        if tap.is_enabled() {
            "(macOS is delivering to it)"
        } else {
            "(created but switched OFF — nothing will arrive)"
        }
    );

    expansion::set_keywords(vec![KEYWORD.to_owned()]);
    expansion::reset();

    println!(
        "\nNow switch to the field you are testing and type something,\n\
         including `{KEYWORD}` if you want to see a keyword complete.\n\
         Watching for {} seconds.\n",
        WINDOW.as_secs()
    );

    let mut fired = false;
    let deadline = std::time::Instant::now() + WINDOW;
    while std::time::Instant::now() < deadline {
        kestrel_ui::runloop::pump_once(mtm, Duration::from_millis(50));
        tap.reenable_if_disabled();
        if expansion::take_pending().is_some() {
            fired = true;
        }
    }

    let observed = expansion::observed_count();
    let decoded = expansion::decoded_count();
    println!("Result\n");
    println!("  key events seen   {observed}");
    println!("  characters read   {decoded}");
    if observed > 0 && decoded == 0 {
        println!(
            "\n  Events arrive but none decode. That is a tap placed before the\n\
             window server applies the keyboard layout, so no keyword can\n\
             ever match."
        );
    }

    if observed == 0 {
        println!(
            "\n  Nothing arrived. Either nothing was typed, or Input Monitoring\n\
             is refused: macOS creates the tap either way and stays silent.\n\
             Check System Settings > Privacy & Security > Input Monitoring."
        );
        std::process::exit(1);
    }

    println!("  keyword completed {}", if fired { "yes" } else { "no" });

    let kind = focus::focused_field();
    println!("  focused field     {kind:?}");
    let bundle = focus::frontmost_bundle_id();
    println!(
        "  frontmost app     {}",
        bundle.as_deref().unwrap_or("unknown")
    );

    // The field is read after the typing window, so this describes whatever
    // has focus now. Leave the probe focused on the field under test.
    match expansion::may_expand(bundle.as_deref(), &[]) {
        Ok(()) => println!("\n  Expansion WOULD run in this field."),
        Err(Refusal::FieldNotGuaranteed) => println!(
            "\n  Expansion would be DECLINED: {}.\n  \
             This is the correct answer for a terminal or an application that\n  \
             draws its own text field.",
            Refusal::FieldNotGuaranteed
        ),
        Err(why) => println!("\n  Expansion would be DECLINED: {why}."),
    }

    if kind == FieldKind::Unknown && trusted {
        println!(
            "\n  The field is Unknown despite Accessibility being granted,\n  \
             which usually means nothing has focus."
        );
    }
}
