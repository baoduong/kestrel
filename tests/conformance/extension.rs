mod support;

use kestrel_ext::{
    protocol::{Message, Response},
    supervisor::{Exit, Outcome},
};
use std::{collections::BTreeMap, io, time::Duration};
use support::{BOUND, ID, assert_responsive, bounded, session, supervisor};
use tokio::{io::AsyncReadExt, process::Command};

#[tokio::test]
async fn the_supervisor_serves_another_command_after_each_stdio_fault_crash_or_hang() {
    let pool = supervisor();
    for fault in ["crash", "hang", "garbage", "oversized", "closed"] {
        let mut command = Command::new("/bin/bash");
        command
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/fault.sh"))
            .arg(fault);
        let process = pool.launch(ID.into(), command);
        let mut session = session(&process).await;
        let budget = if fault == "hang" {
            Duration::from_millis(100)
        } else {
            BOUND
        };
        let mut replies = bounded(process.request(
            session.command("exercise", "", &BTreeMap::new()).unwrap(),
            budget,
        ))
        .await
        .unwrap();
        if fault == "garbage" {
            assert!(
                matches!(bounded(replies.recv()).await, Some(Message::Response { id: 1, response: Response::Items(items) }) if items.as_slice().is_empty())
            );
        }
        let report = bounded(process.wait()).await;
        assert_responsive(&pool).await;
        match fault {
            "closed" => assert_eq!(report.unwrap_err().kind(), io::ErrorKind::BrokenPipe),
            "crash" => assert_eq!(
                report.unwrap().outcome,
                Outcome::Exit(Exit::Crash(libc::SIGSEGV))
            ),
            "hang" => assert_eq!(report.unwrap().outcome, Outcome::Exit(Exit::Hung(budget))),
            "garbage" => assert_eq!(report.unwrap().outcome, Outcome::Exit(Exit::Clean)),
            "oversized" => assert_eq!(report.unwrap().outcome, Outcome::Exit(Exit::ProtocolDeath)),
            _ => unreachable!(),
        }
    }
}

#[tokio::test]
async fn the_supervisor_serves_another_command_after_terminating_a_memory_flood() {
    let pool = supervisor();
    support::flood(&pool).await;
    assert_responsive(&pool).await;
}

#[tokio::test]
async fn a_forked_grandchild_loses_its_connection_and_the_supervisor_serves_another_command() {
    let pool = supervisor();
    let (process, mut witness) = support::witnessed(&pool, "grandchild.py").await;
    let budget = Duration::from_millis(100);
    let _replies = support::init(&process, budget).await;
    assert_eq!(
        bounded(process.wait()).await.unwrap().outcome,
        Outcome::Exit(Exit::Hung(budget))
    );
    assert_eq!(bounded(witness.read(&mut [0])).await.unwrap(), 0);
    assert_responsive(&pool).await;
}
