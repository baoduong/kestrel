//! Run `target/release/idle [seconds]` in an idle login session, with Kestrel
//! stopped so the measured agent can claim its hotkeys. Leave its panel closed.

use kestrel_platform::system;
use kestrel_store::{QuicklinkDraft, SnippetDraft, Store};
use std::error::Error;
use std::fs;
use std::io::{self, BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_dir_all(&self.0) {
            eprintln!("fixture cleanup: {e}");
        }
    }
}

struct Agent(Child);

impl Drop for Agent {
    fn drop(&mut self) {
        if let Err(e) = self.0.kill().and_then(|()| self.0.wait()).map(|_| ()) {
            eprintln!("launcher cleanup: {e}");
        }
    }
}

fn seed(home: &Path, synthetic: usize) -> Result<()> {
    for i in 0..synthetic {
        let contents = home.join(format!("Applications/Idle {i}.app/Contents"));
        fs::create_dir_all(&contents)?;
        fs::write(
            contents.join("Info.plist"),
            format!(
                "<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>dev.kestrel.idle.app{i}</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>"
            ),
        )?;
    }
    let mut store = Store::open_at(home.join("Library/Application Support/Kestrel/kestrel.db"))?;
    for i in 0..200 {
        store.create_snippet(SnippetDraft {
            name: &format!("Snippet {i}"),
            body: &format!("Fixture {i} for {{date}}"),
            keyword: Some(&format!("@@fixture{i:03}")),
            group_label: None,
        })?;
        store.create_quicklink(QuicklinkDraft {
            name: &format!("Search {i}"),
            destination: &format!("https://example.invalid/{i}/?q={{query}}"),
            opens_with: None,
        })?;
    }
    // The current catalog can index a command file as a Quicklink, but has
    // no loader for additional ItemId::Command entries. Keep the two counts separate.
    let commands = home.join("Commands");
    fs::create_dir(&commands)?;
    for i in 0..100_usize.saturating_sub(system::ALL.len()) {
        let path = commands.join(format!("fixture-{i}.command"));
        fs::write(&path, format!("#!/bin/sh\nprintf '%s\\n' 'Command {i}'\n"))?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
        store.create_quicklink(QuicklinkDraft {
            name: &format!("Command {i}"),
            destination: path.to_str().ok_or("non-UTF-8 command path")?,
            opens_with: None,
        })?;
    }
    Ok(())
}

fn start(home: &Path) -> Result<(Agent, usize)> {
    let mut agent = Agent(
        Command::new(std::env::current_exe()?.with_file_name("kestrel-app"))
            .env("HOME", home)
            .stderr(Stdio::piped())
            .spawn()?,
    );
    let stderr = agent.0.stderr.take().ok_or("missing launcher stderr")?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr)
            .lines()
            .map_while(std::result::Result::ok)
        {
            if let Some(count) = line
                .strip_prefix("kestrel ready: ")
                .and_then(|s| s.split_once(" applications,"))
                .map(|(n, _)| n.to_owned())
            {
                let _ = tx.send(Ok(count));
            } else if line.contains("running without learned ranking") {
                let _ = tx.send(Err("launcher failed to open fixture store"));
            } else {
                eprintln!("{line}");
            }
        }
    });
    let count = rx
        .recv_timeout(Duration::from_secs(15))
        .map_err(|e| format!("launcher readiness: {e}"))??
        .parse()?;
    Ok((agent, count))
}

#[expect(
    unsafe_code,
    reason = "S-05 uses the Darwin rusage ABI to read the measured child"
)]
fn usage(pid: i32) -> io::Result<libc::rusage_info_v2> {
    let mut info = std::mem::MaybeUninit::<libc::rusage_info_v2>::uninit();
    // SAFETY: the selected flavor matches the size and alignment of info;
    // libproc fills it on success and does not retain the pointer.
    unsafe {
        if libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, info.as_mut_ptr().cast()) != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(info.assume_init())
    }
}

#[expect(
    unsafe_code,
    reason = "Darwin CPU counters use the machine's Mach timebase"
)]
fn cpu_duration(ticks: u64) -> Result<Duration> {
    #[repr(C)]
    struct Timebase {
        numer: u32,
        denom: u32,
    }
    unsafe extern "C" {
        fn mach_timebase_info(info: *mut Timebase) -> libc::c_int;
    }
    let mut scale = Timebase { numer: 0, denom: 0 };
    // SAFETY: the kernel writes one timebase into this live, aligned object.
    if unsafe { mach_timebase_info(&raw mut scale) } != 0 || scale.denom == 0 || scale.numer == 0 {
        return Err("Mach clock conversion unavailable".into());
    }
    let nanos = u128::from(ticks) * u128::from(scale.numer) / u128::from(scale.denom);
    Ok(Duration::from_nanos(nanos.try_into()?))
}

fn run() -> Result<bool> {
    let mut args = std::env::args().skip(1);
    let seconds = args
        .next()
        .map(|s| s.parse::<u64>())
        .transpose()?
        .unwrap_or(5);
    if args.next().is_some() || seconds == 0 {
        return Err("usage: idle [positive duration in seconds]; use 600 for SC-005".into());
    }
    let full = seconds >= 600;
    println!(
        "Idle launcher: {seconds}s, {}. Leave the window closed.",
        if full {
            "full SC-005 interval"
        } else {
            "short sample; does NOT establish SC-005"
        }
    );
    let path = std::env::temp_dir().join(format!("kestrel-idle-{}", std::process::id()));
    fs::create_dir(&path)?;
    let home = Home(path);
    let discovery = Command::new(std::env::current_exe()?.with_file_name("list_apps"))
        .env("HOME", &home.0)
        .output()?;
    if !discovery.status.success() {
        return Err(format!("baseline application discovery: {}", discovery.status).into());
    }
    let real: usize = std::str::from_utf8(&discovery.stdout)?
        .lines()
        .next()
        .and_then(|line| line.strip_suffix(" applications discovered"))
        .ok_or("baseline application count unavailable")?
        .parse()?;
    let synthetic = 300_usize.saturating_sub(real);
    println!(
        "{real} real applications visible to the isolated launcher; adding {synthetic} fixture bundles to target 300"
    );
    seed(&home.0, synthetic)?;
    let (mut agent, apps) = start(&home.0)?;
    let commands = system::ALL.len();
    println!(
        "Launcher reported {apps} apps; {commands} built-in commands; seeded 200 snippets, 200 Quicklinks and {} extra command-file Quicklinks",
        100_usize.saturating_sub(commands)
    );
    let pid = agent.0.id().try_into()?;
    let start = Instant::now();
    let first = usage(pid)?;
    let mut peak = first.ri_phys_footprint;
    let interval = Duration::from_secs(seconds);
    let last = loop {
        std::thread::sleep(
            interval
                .saturating_sub(start.elapsed())
                .min(Duration::from_secs(1)),
        );
        let sample = usage(pid)?;
        peak = peak.max(sample.ri_phys_footprint);
        if start.elapsed() >= interval {
            break sample;
        }
    };
    let elapsed = start.elapsed();
    if let Some(status) = agent.0.try_wait()? {
        return Err(format!("launcher exited: {status}").into());
    }
    let cpu = cpu_duration(
        (last.ri_user_time - first.ri_user_time) + (last.ri_system_time - first.ri_system_time),
    )?;
    let percent = 100.0 * cpu.as_secs_f64() / elapsed.as_secs_f64();
    let cpu_ok = percent < 1.0;
    let mem_ok = peak < 150_000_000 && peak != 0;
    let corpus_ok = apps >= 300 && commands >= 100;
    let verdict = |ok| if ok { "PASS" } else { "FAIL" };
    println!(
        "  {}  CPU: {percent:.3}% of one core over {:.3}s ({:.3}s CPU)",
        verdict(cpu_ok),
        elapsed.as_secs_f64(),
        cpu.as_secs_f64()
    );
    println!(
        "  {}  Memory: {peak} bytes peak sampled physical footprint (limit 150000000)",
        verdict(mem_ok)
    );
    println!(
        "  {}  SC-006 corpus: {apps}/300 applications, {commands}/100 native commands (command-file links are not native commands)",
        verdict(corpus_ok)
    );
    println!(
        "SC-005: {}; SC-006: {}",
        if full { verdict(cpu_ok) } else { "sample only" },
        verdict(mem_ok && corpus_ok)
    );
    Ok(cpu_ok && mem_ok && corpus_ok)
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("FAIL  idle measurement: {error}");
            ExitCode::FAILURE
        }
    }
}
