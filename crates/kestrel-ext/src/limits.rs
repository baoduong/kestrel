use std::{io, mem::MaybeUninit, time::Duration};
use tokio::{process::Command, time};

pub(crate) const MEMORY_BYTES: u64 = 256 * 1024 * 1024;

#[expect(
    unsafe_code,
    reason = "Darwin resource limits must be installed between fork and exec"
)]
pub(crate) fn configure(command: &mut Command) {
    // SAFETY: only Darwin setrlimit syscalls on stack values and a raw errno read on
    // failure. No formatting, heap allocation, destructors with side effects, or locks.
    unsafe {
        command.pre_exec(|| {
            for (resource, value) in [
                (libc::RLIMIT_CPU, 10),
                (libc::RLIMIT_NOFILE, 256),
                (libc::RLIMIT_CORE, 0),
            ] {
                let limit = libc::rlimit {
                    rlim_cur: value,
                    rlim_max: value,
                };
                if libc::setrlimit(resource, &raw const limit) != 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
}

#[expect(
    unsafe_code,
    reason = "Darwin exposes physical footprint through libproc"
)]
fn footprint(pid: i32) -> io::Result<u64> {
    let mut info = MaybeUninit::<libc::rusage_info_v2>::zeroed();
    // SAFETY: the writable, aligned buffer matches the requested flavor and lives
    // through the call. libproc initializes the record on success.
    unsafe {
        if libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, info.as_mut_ptr().cast()) != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(info.assume_init().ri_phys_footprint)
    }
}

pub(crate) async fn watchdog(pid: i32, budget: u64) -> io::Result<u64> {
    let mut previous_over = false;
    loop {
        // Fresh delay per sample: a stalled runtime cannot manufacture back-to-back samples.
        time::sleep(Duration::from_millis(250)).await;
        let bytes = footprint(pid)?;
        if previous_over && bytes > budget {
            return Ok(bytes);
        }
        previous_over = bytes > budget;
    }
}
