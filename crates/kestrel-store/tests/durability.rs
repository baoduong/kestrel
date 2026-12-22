use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

use kestrel_store::{SnippetDraft, Store};
use rusqlite::Connection;
use tempfile::tempdir;

#[test]
fn committed_snippets_survive_kill_during_next_write() {
    const CHILD_DB: &str = "KESTREL_SNIPPET_DURABILITY_CHILD_DB";
    const READY: &str = "uncommitted snippet written";
    if let Some(path) = std::env::var_os(CHILD_DB) {
        let mut store = Store::open_at(&path).unwrap();
        for name in ["First", "Second"] {
            store
                .create_snippet(SnippetDraft {
                    name,
                    body: name,
                    keyword: Some(name),
                    group_label: None,
                })
                .unwrap();
        }
        let writer = Connection::open(path).unwrap();
        writer
            .execute_batch(
                "BEGIN IMMEDIATE; UPDATE snippets SET body='unfinished' WHERE name='Second'",
            )
            .unwrap();
        println!("\n{READY}");
        std::io::stdout().flush().unwrap();
        // Keep the transaction open until the parent kills the writer or closes its pipe.
        std::io::stdin().read_line(&mut String::new()).unwrap();
        return;
    }
    for _ in 0..50 {
        let dir = tempdir().unwrap();
        let path = dir.path().join("kestrel.db");
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "committed_snippets_survive_kill_during_next_write",
                "--nocapture",
            ])
            .env(CHILD_DB, &path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        assert!(output.lines().any(|line| line.unwrap() == READY));
        child.kill().unwrap();
        assert!(!child.wait().unwrap().success());
        let reopened = Store::open_at(path).unwrap();
        assert!(reopened.recovery().is_none());
        let rows = reopened.list_snippets().unwrap();
        let records: Vec<_> = rows
            .iter()
            .map(|s| (s.name.as_str(), s.body.as_str(), s.keyword.as_deref()))
            .collect();
        assert_eq!(
            records,
            [
                ("First", "First", Some("First")),
                ("Second", "Second", Some("Second"))
            ]
        );
    }
}
