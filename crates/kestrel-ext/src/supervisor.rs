use crate::limits;
use std::{
    collections::{HashMap, VecDeque},
    io,
    num::NonZeroUsize,
    os::unix::process::ExitStatusExt,
    process::Stdio,
    sync::{Arc, Weak},
    time::Duration,
};
use tokio::{
    io::AsyncReadExt,
    process::Command,
    signal::unix::{SignalKind, signal},
    sync::{Mutex, Semaphore, mpsc, oneshot},
    time,
};

mod group;
mod transport;
pub use transport::Process;
use transport::{Call, Stop};

const GRACE: Duration = Duration::from_millis(500);
const STDERR_BYTES: usize = 64 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Exit {
    Clean,
    Error(i32),
    Crash(i32),
    Hung(Duration),
    ProtocolDeath,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Exit(Exit),
    MemoryBudget { footprint: u64 },
    CpuBudget,
}

#[derive(Debug)]
pub struct Report {
    pub outcome: Outcome,
    pub stderr: VecDeque<u8>,
}

pub struct Supervisor {
    global: Arc<Semaphore>,
    extensions: Arc<Mutex<HashMap<String, Weak<Semaphore>>>>,
    memory_budget: u64,
}

impl Supervisor {
    #[must_use]
    pub fn new(global_cap: NonZeroUsize) -> Self {
        Self {
            global: Arc::new(Semaphore::new(global_cap.get())),
            extensions: Arc::default(),
            memory_budget: limits::MEMORY_BYTES,
        }
    }

    /// Schedules admission and spawn on the current Tokio runtime. Dropping the handle
    /// cancels queued admission or asks the owning task to terminate and reap the group.
    #[must_use]
    pub fn launch(&self, id: String, command: Command) -> Process {
        let global = self.global.clone();
        let extensions = self.extensions.clone();
        let budget = self.memory_budget;
        let (send, calls) = mpsc::channel(1);
        let (mut done, report) = oneshot::channel();
        tokio::spawn(async move {
            let local = {
                let mut map = extensions.lock().await;
                map.retain(|_, weak| weak.strong_count() != 0);
                map.get(&id).and_then(Weak::upgrade).unwrap_or_else(|| {
                    let gate = Arc::new(Semaphore::new(1));
                    map.insert(id, Arc::downgrade(&gate));
                    gate
                })
            };
            let admission = async {
                let local = local.acquire().await.map_err(io::Error::other)?;
                Ok::<_, io::Error>((local, global.acquire().await.map_err(io::Error::other)?))
            };
            let permits = tokio::select! { biased; () = done.closed() => return, permits = admission => permits };
            let result = match permits {
                Ok(_permits) => supervise(command, calls, budget).await,
                Err(error) => Err(error),
            };
            // A dismissed caller no longer needs its report; cleanup has already finished.
            drop(done.send(result));
        });
        Process { send, report }
    }
}

async fn supervise(
    mut command: Command,
    calls: mpsc::Receiver<Call>,
    budget: u64,
) -> io::Result<Report> {
    let mut exits = signal(SignalKind::child())?;
    limits::configure(&mut command);
    let mut child = command
        .process_group(0)
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let (Some(raw), Some(mut stdin), Some(stdout), Some(mut stderr)) = (
        child.id(),
        child.stdin.take(),
        child.stdout.take(),
        child.stderr.take(),
    ) else {
        child.kill().await?;
        return Err(io::Error::other(
            "freshly spawned child missing PID or pipe",
        ));
    };
    let pid = i32::try_from(raw).map_err(io::Error::other)?;
    let mut ring = VecDeque::with_capacity(STDERR_BYTES);
    let drain = async {
        let mut buf = [0; 8192];
        loop {
            let n = stderr.read(&mut buf).await?;
            if n == 0 {
                return Ok::<_, io::Error>(());
            }
            ring.drain(..(ring.len() + n).saturating_sub(STDERR_BYTES));
            ring.extend(&buf[..n]);
        }
    };
    let lifecycle = async {
        let wire = transport::serve(&mut stdin, stdout, calls);
        tokio::pin!(wire);
        let exited = group::exited(pid, &mut exits);
        tokio::pin!(exited);
        // Keep the leader waitable until the last signal: reaping it first permits
        // Darwin to recycle the numeric PGID while the grace timer is running.
        let stop = tokio::select! {
            biased;
            result = &mut wire => result,
            result = &mut exited => {
                result.and(Ok(Stop::Exited))
            },
            sample = limits::watchdog(pid, budget) => sample.map(Stop::Memory),
        };
        let stop = match stop {
            Ok(Stop::Exited) => {
                // Deliver a final frame already in the pipe even if SIGCHLD arrived first.
                let _remaining = time::timeout(GRACE, wire).await;
                Ok(Stop::Exited)
            }
            Ok(Stop::Eof) => {
                // Kernel pipe closure can precede publication of exit status. Await the
                // actual exit notification, bounded for a child that deliberately closed fd 1.
                match time::timeout(Duration::from_millis(50), exited).await {
                    Ok(result) => result.map(|()| Stop::Exited),
                    Err(_) => Ok(Stop::Eof),
                }
            }
            other => other,
        };
        let natural = group::has_exited(pid);
        let signals = if matches!(stop, Ok(Stop::Memory(_))) {
            group::signal(pid, libc::SIGKILL)
        } else {
            let term = group::signal(pid, libc::SIGTERM);
            time::sleep(GRACE).await;
            let kill = group::signal(pid, libc::SIGKILL);
            term.and(kill)
        };
        let status = child.wait().await?;
        group::finish_signals(signals, pid)?;
        if natural? || matches!(stop, Ok(Stop::Exited | Stop::Closed)) {
            return classify(status);
        }
        Ok(match stop? {
            Stop::Memory(footprint) => Outcome::MemoryBudget { footprint },
            Stop::Timeout(duration) => Outcome::Exit(Exit::Hung(duration)),
            Stop::Eof | Stop::Invalid => Outcome::Exit(Exit::ProtocolDeath),
            Stop::Closed | Stop::Exited => unreachable!(),
        })
    };
    let outcome = {
        tokio::pin!(drain, lifecycle);
        tokio::select! {
            finished = &mut drain => { let result = lifecycle.await; finished?; result },
            result = &mut lifecycle => {
                // A deliberately detached descendant can retain stderr indefinitely.
                if let Ok(finished) = time::timeout(GRACE, drain).await { finished?; }
                result
            }
        }
    }?;
    Ok(Report {
        outcome,
        stderr: ring,
    })
}

fn classify(status: std::process::ExitStatus) -> io::Result<Outcome> {
    match (status.code(), status.signal()) {
        (Some(0), _) => Ok(Outcome::Exit(Exit::Clean)),
        (Some(code), _) => Ok(Outcome::Exit(Exit::Error(code))),
        (_, Some(libc::SIGXCPU)) => Ok(Outcome::CpuBudget),
        (_, Some(sig)) => Ok(Outcome::Exit(Exit::Crash(sig))),
        _ => Err(io::Error::other("no exit code or signal")),
    }
}

#[cfg(test)]
mod tests;
