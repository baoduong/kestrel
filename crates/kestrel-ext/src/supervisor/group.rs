use std::{io, mem::MaybeUninit};
use tokio::signal::unix::Signal;

#[expect(unsafe_code, reason = "Unix group signalling is a libc call")]
pub(super) fn signal(pid: i32, signal: i32) -> io::Result<()> {
    // SAFETY: the supervisor owns this positive, unreaped leader PID; negation
    // selects exactly its process group. ESRCH means there is nobody left to signal.
    if unsafe { libc::kill(-pid, signal) } == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(libc::ESRCH) {
        Ok(())
    } else {
        Err(error)
    }
}

#[expect(
    unsafe_code,
    reason = "Tokio's try_wait reaps; waitid can observe without releasing the PID"
)]
pub(super) fn has_exited(pid: i32) -> io::Result<bool> {
    let mut info = MaybeUninit::<libc::siginfo_t>::zeroed();
    // SAFETY: waitid writes into an aligned siginfo_t. Zero initialization also
    // covers Darwin leaving the buffer untouched when no exit is observable.
    unsafe {
        if libc::waitid(
            libc::P_PID,
            pid.try_into().map_err(io::Error::other)?,
            info.as_mut_ptr(),
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        ) != 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(info.assume_init().si_pid() == pid)
    }
}

pub(super) async fn exited(pid: i32, notifications: &mut Signal) -> io::Result<()> {
    while !has_exited(pid)? {
        notifications
            .recv()
            .await
            .ok_or_else(|| io::Error::other("SIGCHLD listener closed"))?;
    }
    Ok(())
}

#[expect(
    unsafe_code,
    reason = "signal zero probes group existence without delivering a signal"
)]
pub(super) fn finish_signals(result: io::Result<()>, pid: i32) -> io::Result<()> {
    if let Err(error) = result {
        // Darwin can return EPERM for a group containing only a zombie. After wait,
        // ESRCH distinguishes that case from a surviving group we could not kill.
        // SAFETY: signal zero has no delivery side effects even if the PGID was reused.
        if error.raw_os_error() == Some(libc::EPERM)
            && unsafe { libc::kill(-pid, 0) } == -1
            && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
        {
            return Ok(());
        }
        return Err(error);
    }
    Ok(())
}
