use super::*;
use crate::protocol::{Extension, Host, Message, Session, initialize};
use std::{collections::BTreeMap, path::PathBuf};
use tokio::net::UnixListener;

const BOUND: Duration = Duration::from_secs(5);

fn pool(cap: usize) -> Supervisor {
    Supervisor::new(cap.try_into().unwrap())
}
fn shell(script: &str) -> Command {
    let mut cmd = Command::new("/bin/sh");
    cmd.args(["-c", script]);
    cmd
}
async fn report(process: Process) -> Report {
    time::timeout(BOUND, process.wait()).await.unwrap().unwrap()
}
async fn init(process: &Process, timeout: Duration) -> mpsc::Receiver<Message> {
    process
        .request(
            initialize(
                &Host {
                    name: "Kestrel".into(),
                    version: "1".into(),
                },
                &Extension {
                    id: "test.extension".into(),
                    data_dir: PathBuf::new(),
                },
                &BTreeMap::new(),
            ),
            timeout,
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn exits_preserve_the_success_code_error_code_or_crashing_signal() {
    for (script, expected) in [
        ("exit 0", Exit::Clean),
        ("exit 23", Exit::Error(23)),
        ("kill -ABRT $$", Exit::Crash(libc::SIGABRT)),
    ] {
        let result = report(pool(1).launch("test".into(), shell(script))).await;
        assert_eq!(result.outcome, Outcome::Exit(expected));
    }
}

#[tokio::test]
async fn closing_stdout_while_waiting_for_input_reports_protocol_death() {
    let result = report(pool(1).launch("test".into(), shell("exec 1>&-; read -r line"))).await;
    assert_eq!(result.outcome, Outcome::Exit(Exit::ProtocolDeath));
}

#[tokio::test]
async fn megabytes_of_stderr_before_a_response_leave_only_the_last_64_kib() {
    let script = "dd if=/dev/zero bs=65536 count=48 >&2 2>/dev/null; read -r line; printf tail >&2; printf '%s\\n' '{\"jsonrpc\":\"2.0\",\"id\":0,\"result\":{}}'";
    let process = pool(1).launch("test".into(), shell(script));
    let mut frames = init(&process, BOUND).await;
    assert!(matches!(
        time::timeout(BOUND, frames.recv()).await.unwrap(),
        Some(Message::Response { id: 0, .. })
    ));
    let result = report(process).await;
    assert_eq!(result.outcome, Outcome::Exit(Exit::Clean));
    assert_eq!(result.stderr.len(), STDERR_BYTES);
    assert_eq!(result.stderr.capacity(), STDERR_BYTES);
    assert!(result.stderr.iter().take(STDERR_BYTES - 4).all(|b| *b == 0));
    assert!(result.stderr.iter().skip(STDERR_BYTES - 4).eq(b"tail"));
}

#[tokio::test]
async fn the_executed_shell_inherits_the_three_kernel_limits_and_its_own_group() {
    let script =
        "test $(ps -o pgid= -p $$) -eq $$ || exit 18; ulimit -t >&2; ulimit -n >&2; ulimit -c >&2";
    let result = report(pool(1).launch("test".into(), shell(script))).await;
    assert_eq!(result.outcome, Outcome::Exit(Exit::Clean));
    assert_eq!(
        result.stderr.into_iter().collect::<Vec<_>>(),
        b"10\n256\n0\n"
    );
}

#[tokio::test]
async fn a_request_timeout_kills_a_term_ignoring_grandchild_after_its_parent_exits() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("ready");
    let listener = UnixListener::bind(&socket).unwrap();
    let mut cmd = shell(
        "trap 'printf term >&2; exit 0' TERM; (trap '' TERM; exec /usr/bin/nc -d -U \"$1\") & wait",
    );
    cmd.arg("sh").arg(&socket);
    let process = pool(1).launch("test".into(), cmd);
    let (mut peer, _) = time::timeout(BOUND, listener.accept())
        .await
        .unwrap()
        .unwrap();
    let duration = Duration::from_millis(40);
    let _frames = init(&process, duration).await;
    let result = report(process).await;
    assert_eq!(result.outcome, Outcome::Exit(Exit::Hung(duration)));
    assert_eq!(result.stderr.into_iter().collect::<Vec<_>>(), b"term");
    assert_eq!(
        time::timeout(BOUND, peer.read(&mut [0]))
            .await
            .unwrap()
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn a_live_child_whose_footprint_stays_over_budget_is_terminated() {
    let mut supervisor = pool(1);
    supervisor.memory_budget = 1;
    let result = report(supervisor.launch("test".into(), shell("read -r line"))).await;
    assert!(matches!(result.outcome, Outcome::MemoryBudget { footprint } if footprint > 1));
}

#[tokio::test]
async fn queued_instances_share_their_extension_slot_without_reserving_a_global_slot() {
    let supervisor = pool(2);
    let script = "read -r line; printf '%s\\n' '{\"jsonrpc\":\"2.0\",\"id\":0,\"result\":{\"protocol_version\":1,\"commands\":[]}}'; read -r line";
    let first = supervisor.launch("a".into(), shell(script));
    let mut frames = init(&first, BOUND).await;
    let session =
        Session::negotiate(time::timeout(BOUND, frames.recv()).await.unwrap().unwrap()).unwrap();
    let queued = supervisor.launch("a".into(), shell("exit 27"));
    let second = supervisor.launch("b".into(), shell(script));
    let mut frames = init(&second, BOUND).await;
    assert!(time::timeout(BOUND, frames.recv()).await.unwrap().is_some());
    assert_eq!(supervisor.global.available_permits(), 0);
    assert_eq!(
        supervisor.extensions.lock().await["a"]
            .upgrade()
            .unwrap()
            .available_permits(),
        0
    );
    let _reply = first
        .request(session.shutdown().unwrap(), BOUND)
        .await
        .unwrap();
    assert_eq!(report(first).await.outcome, Outcome::Exit(Exit::Clean));
    assert_eq!(report(queued).await.outcome, Outcome::Exit(Exit::Error(27)));
    drop(second);
    let _all_released = time::timeout(BOUND, supervisor.global.acquire_many(2))
        .await
        .unwrap()
        .unwrap();
}
