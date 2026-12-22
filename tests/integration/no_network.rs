//! Zero outbound connections from the launcher (SC-016, Principle I).
//!
//! Seatbelt checks outbound IP operations in the kernel, starting at exec. A
//! forbidden attempt kills even a client that ignores socket errors or exits
//! between two samples. Unix-domain IPC remains available. These cases run no
//! user extensions; sandbox restrictions would be inherited by their children.

use std::net::TcpListener;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const POLICY: &str = "(version 1)(allow default)\n\
    (deny network-outbound (remote ip \"*:*\") (with send-signal SIGKILL))";

fn monitored(exe: &Path) -> Command {
    let mut cmd = Command::new("/usr/bin/sandbox-exec");
    cmd.args(["-p", POLICY]).arg(exe);
    cmd
}

struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.0) {
            eprintln!("could not remove {}: {error}", self.0.display());
        }
    }
}

#[test]
fn headless_features_make_no_outbound_connections() -> Result<(), Box<dyn std::error::Error>> {
    let nc = Path::new("/usr/bin/nc");
    for ip in ["127.0.0.1", "::1"] {
        let listener = TcpListener::bind((ip, 0))?;
        let port = listener.local_addr()?.port().to_string();
        let args = ["-n", "-z", "-G", "2", ip, &port];
        assert!(
            Command::new(nc).args(args).status()?.success(),
            "{ip}: control connection failed"
        );
        let status = monitored(nc).args(args).status()?;
        assert_eq!(
            status.signal(),
            Some(9),
            "{ip}: monitor did not kill a known connection: {status}"
        );
        println!("  PASS  {ip}: known connection detected");
    }

    let path = std::env::temp_dir().join(format!("kestrel-network-{}", std::process::id()));
    std::fs::create_dir(&path)?;
    let home = Home(path);
    // Resolved from the manifest rather than the working directory: cargo
    // runs a test from its package root, so a relative "target/release"
    // would point inside tests/integration.
    let release = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/release");
    // Built here rather than assumed: this test exercises the shipped
    // binaries, and a gate that only passes when someone remembered to build
    // them first is a gate that reports on the wrong thing.
    let built = Command::new(env!("CARGO"))
        .args([
            "build",
            "--release",
            "-p",
            "kestrel-app",
            "-p",
            "kestrel-bench",
        ])
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .status()?;
    assert!(built.success(), "could not build the release binaries");
    let cases: &[(&str, &[&str])] = &[
        (
            "kestrel-app",
            &[
                "snippet",
                "add",
                "--name",
                "email",
                "--body",
                "Today: {date}",
                "--keyword",
                "@@email",
            ],
        ),
        ("kestrel-app", &["snippet", "list"]),
        (
            "kestrel-app",
            &[
                "quicklink",
                "add",
                "--name",
                "local search",
                "--destination",
                "https://example.invalid/?q={query}",
            ],
        ),
        ("kestrel-app", &["quicklink", "list"]),
        ("verify_calc", &[]),
        ("verify_search", &[]),
        ("verify_snippets", &[]),
    ];
    let mut failures = 0;
    for &(exe, args) in cases {
        let output = monitored(&release.join(exe))
            .env("HOME", &home.0)
            .args(args)
            .output()?;
        let case = format!(
            "{exe} {}",
            args.iter().take(2).copied().collect::<Vec<_>>().join(" ")
        );
        if output.status.success() {
            println!("  PASS  {case}");
        } else {
            failures += 1;
            eprintln!(
                "  FAIL  {case}: {} {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
    println!(
        "{}/{} headless cases exited cleanly under outbound monitoring",
        cases.len() - failures,
        cases.len()
    );
    assert_eq!(
        failures, 0,
        "outbound attempt or unsuccessful feature exercise"
    );
    Ok(())
}
