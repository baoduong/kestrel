// This spike exists to probe raw syscall behaviour, so `unsafe` is its
// subject rather than an incidental cost. The workspace forbids `unsafe`
// outside kestrel-ui and kestrel-platform; this exemption is recorded in
// research.md under D-16 rather than applied silently.
#![allow(unsafe_code)]

//! Spike S-05: can macOS actually cap a child process's memory?
//!
//! Constitution Principle VI is marked NON-NEGOTIABLE and says an extension
//! that "leaks memory" must not take down the launcher, which reads as a
//! promise of enforcement. Research decision D-16 claims macOS accepts
//! `RLIMIT_AS` and then does not honour it, which would make that promise
//! unkeepable and is why plan.md carries deviation C-01.
//!
//! C-01 is an admission that the project cannot do something. It should rest
//! on a measurement, not on a claim. This binary settles it.
//!
//! Test A: spawn a child with `RLIMIT_AS` set below what it then tries to
//!         allocate. If the allocation succeeds, the limit is not enforced.
//! Test B: read a live child's `ri_phys_footprint`, the figure the watchdog
//!         in T119 would poll, and confirm it tracks real growth.

use std::process::{Command, Stdio};
use std::time::Duration;
use std::{env, thread};

const LIMIT_MIB: u64 = 64;
const CHILD_ALLOC_MIB: usize = 256;
const HOLD_MIB: usize = 128;
const MIB: usize = 1024 * 1024;

fn main() {
    match env::args().nth(1).as_deref() {
        Some("alloc") => child_alloc(),
        Some("hold") => child_hold(),
        _ => parent(),
    }
}

fn parent() {
    println!("Spike S-05: macOS child-process memory limits\n");

    let enforced = test_rlimit_as();
    let footprint = test_phys_footprint();

    println!("\n--- Verdict ---");
    if enforced {
        println!("RLIMIT_AS IS enforced on this macOS release.");
        println!("  D-16 is wrong and plan.md deviation C-01 can be removed.");
        println!("  Constitution Principle VI stands unamended: a hard cap is available.");
    } else {
        println!("RLIMIT_AS is NOT enforced on this macOS release.");
        println!("  D-16 confirmed. A hard memory cap for a child is unavailable,");
        println!("  so extension memory can only be monitored and terminated (T119).");
        println!("  Constitution Principle VI overpromises and needs the v1.1.0 amendment.");
    }

    match footprint {
        Some(mib) => {
            println!("\nri_phys_footprint readable for a spawned child: {mib} MiB observed.");
        }
        None => println!("\nri_phys_footprint NOT readable - the T119 watchdog has no mechanism."),
    }
}

/// Returns true if the kernel actually enforced the address-space limit.
fn test_rlimit_as() -> bool {
    println!(
        "Test A: set RLIMIT_AS to {LIMIT_MIB} MiB, then have the child allocate {CHILD_ALLOC_MIB} MiB"
    );

    let exe = env::current_exe().expect("current_exe");
    let out = Command::new(exe)
        .arg("alloc")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("spawn child");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);

    println!("  child exit: {:?}", out.status.code());
    for line in stdout.lines().chain(stderr.lines()) {
        println!("  child says: {line}");
    }

    let allocated = stdout.contains("ALLOCATED");
    if allocated {
        println!(
            "  -> child allocated {CHILD_ALLOC_MIB} MiB despite a {LIMIT_MIB} MiB limit: NOT ENFORCED"
        );
    } else {
        println!("  -> child failed to exceed the limit: ENFORCED");
    }
    !allocated
}

/// Returns the observed footprint in MiB, or None if the call is unusable.
fn test_phys_footprint() -> Option<u64> {
    println!("\nTest B: read ri_phys_footprint of a live child holding {HOLD_MIB} MiB");

    let exe = env::current_exe().expect("current_exe");
    let mut child = Command::new(exe)
        .arg("hold")
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn child");

    thread::sleep(Duration::from_millis(900));

    let pid = i32::try_from(child.id()).expect("pid fits in i32");
    let mut info = std::mem::MaybeUninit::<libc::rusage_info_v2>::zeroed();
    let rc = unsafe {
        libc::proc_pid_rusage(
            pid,
            libc::RUSAGE_INFO_V2,
            std::ptr::from_mut(&mut info).cast::<libc::rusage_info_t>(),
        )
    };

    let result = if rc == 0 {
        let footprint = unsafe { info.assume_init() }.ri_phys_footprint;
        let mib = footprint / MIB as u64;
        println!("  proc_pid_rusage returned 0; ri_phys_footprint = {mib} MiB");
        if mib >= (HOLD_MIB as u64) / 2 {
            println!("  -> tracks the child's real allocation: usable for the T119 watchdog");
        } else {
            println!("  -> suspiciously low; the watchdog would need a different figure");
        }
        Some(mib)
    } else {
        println!(
            "  proc_pid_rusage failed: rc={rc} errno={}",
            std::io::Error::last_os_error()
        );
        None
    };

    let _ = child.kill();
    let _ = child.wait();
    result
}

fn child_alloc() {
    let mut current = std::mem::MaybeUninit::<libc::rlimit>::zeroed();
    let got = unsafe { libc::getrlimit(libc::RLIMIT_AS, current.as_mut_ptr()) };
    if got == 0 {
        let c = unsafe { current.assume_init() };
        println!("GETRLIMIT soft={} hard={}", c.rlim_cur, c.rlim_max);
    } else {
        println!("GETRLIMIT_FAILED {}", std::io::Error::last_os_error());
    }

    let want = LIMIT_MIB * MIB as u64;
    let lim = libc::rlimit {
        rlim_cur: want,
        rlim_max: want,
    };
    if unsafe { libc::setrlimit(libc::RLIMIT_AS, &raw const lim) } == 0 {
        println!("SETRLIMIT_OK soft=hard={want}");
    } else {
        println!("SETRLIMIT_FAILED {}", std::io::Error::last_os_error());
    }

    let mut block: Vec<u8> = Vec::new();
    block.try_reserve_exact(CHILD_ALLOC_MIB * MIB).map_or_else(
        |e| println!("RESERVE_FAILED {e}"),
        |()| {
            block.resize(CHILD_ALLOC_MIB * MIB, 0);
            // Touch every page: a reservation the kernel never backs would
            // otherwise prove nothing about enforcement.
            for i in (0..block.len()).step_by(4096) {
                block[i] = 1;
            }
            println!("ALLOCATED {CHILD_ALLOC_MIB} MiB and touched every page");
            std::hint::black_box(&block);
        },
    );
}

fn child_hold() {
    let mut block = vec![0u8; HOLD_MIB * MIB];
    for i in (0..block.len()).step_by(4096) {
        block[i] = 1;
    }
    std::hint::black_box(&block);
    thread::sleep(Duration::from_secs(5));
}
