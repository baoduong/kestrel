//! Does `keychain::remove_all` delete only what it should?
//!
//! `remove_all` hands `SecItemDelete` a query built by hand, and
//! `SecItemDelete` removes every item matching the attributes it is given. A
//! query missing its service attribute would match every generic password in
//! the login keychain. Clippy cannot catch that and neither can a type.
//!
//! So this stores two secrets under two different Kestrel extension services,
//! sweeps one, and checks the other survived. It uses its own
//! `dev.kestrel.probe.*` identifiers and removes them again, so it touches
//! nothing an extension or anyone else owns.
//!
//! Not a `#[test]`: it writes to the real login keychain, which may prompt,
//! and the suite stays non-interactive.

use kestrel_platform::keychain::{self, KeychainError};

const TARGET: &str = "dev.kestrel.probe.target";
const BYSTANDER: &str = "dev.kestrel.probe.bystander";

fn main() {
    let mut failures = 0;

    // A bystander under a different service is the whole point: a sweep that
    // ignores its service attribute takes this with it.
    let setup = keychain::store(TARGET, "token", "target-one")
        .and_then(|()| keychain::store(TARGET, "second", "target-two"))
        .and_then(|()| keychain::store(BYSTANDER, "token", "bystander-one"));

    if let Err(error) = setup {
        eprintln!("could not set up: {error}");
        eprintln!("Denying keychain access leaves nothing measured, which is not a pass.");
        std::process::exit(1);
    }

    println!("Before the sweep\n");
    report(
        "target/token readable",
        keychain::read(TARGET, "token").is_ok(),
        &mut failures,
    );
    report(
        "target/second readable",
        keychain::read(TARGET, "second").is_ok(),
        &mut failures,
    );
    report(
        "bystander/token readable",
        keychain::read(BYSTANDER, "token").is_ok(),
        &mut failures,
    );

    if let Err(error) = keychain::remove_all(TARGET) {
        eprintln!("\nremove_all failed: {error}");
        cleanup();
        std::process::exit(1);
    }

    println!("\nAfter sweeping {TARGET}\n");
    let token = keychain::read(TARGET, "token");
    let second = keychain::read(TARGET, "second");
    println!("    token  -> {token:?}");
    println!("    second -> {second:?}");
    report(
        "every key of the swept service is gone",
        matches!(token, Err(KeychainError::NotFound))
            && matches!(second, Err(KeychainError::NotFound)),
        &mut failures,
    );
    report(
        "the other service is untouched",
        keychain::read(BYSTANDER, "token").as_deref() == Ok("bystander-one"),
        &mut failures,
    );

    // The per-key path the store actually uses. finish_extension_cleanup
    // hands a service name already carrying the prefix; the UI strips it so
    // keychain::remove can put it back. If that round trip is off by
    // anything, the delete targets a service that does not exist and
    // reports success — the same silent failure the sweep had.
    println!("\nThe per-key path, through the same strip-and-rebuild the UI does\n");
    if let Err(error) = keychain::store(TARGET, "single", "one-key") {
        eprintln!("could not set up the per-key case: {error}");
        cleanup();
        std::process::exit(1);
    }
    let prefixed = format!("com.kestrel.ext.{TARGET}");
    let stripped = prefixed
        .strip_prefix("com.kestrel.ext.")
        .unwrap_or(&prefixed);
    report(
        "the service name round-trips back to the extension id",
        stripped == TARGET,
        &mut failures,
    );
    let removed = keychain::remove(stripped, "single");
    report(
        "removing one key reports success",
        removed.is_ok(),
        &mut failures,
    );
    report(
        "and the key is actually gone",
        matches!(
            keychain::read(TARGET, "single"),
            Err(KeychainError::NotFound)
        ),
        &mut failures,
    );

    cleanup();

    if failures == 0 {
        println!("\nThe sweep is scoped to its own service.");
    } else {
        eprintln!("\n{failures} expectation(s) did not hold.");
        std::process::exit(1);
    }
}

fn cleanup() {
    let _ = keychain::remove_all(TARGET);
    let _ = keychain::remove_all(BYSTANDER);
}

fn report(what: &str, passed: bool, failures: &mut u32) {
    println!("  {}  {what}", if passed { "PASS" } else { "FAIL" });
    if !passed {
        *failures += 1;
    }
}
