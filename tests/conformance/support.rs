use kestrel_ext::{
    protocol::{Extension, Host, Message, Response, Session, initialize},
    supervisor::{Exit, Outcome, Process, Supervisor},
};
use std::{collections::BTreeMap, future::Future, num::NonZeroUsize, path::Path, time::Duration};
use tokio::{io::AsyncReadExt, net::UnixListener, process::Command, time};

pub const BOUND: Duration = Duration::from_secs(5);
pub const ID: &str = "dev.example.hello-bash";

pub fn supervisor() -> Supervisor {
    Supervisor::new(NonZeroUsize::MIN)
}

pub async fn bounded<F: Future>(event: F) -> F::Output {
    time::timeout(BOUND, event).await.expect("event timed out")
}

pub async fn init(process: &Process, budget: Duration) -> tokio::sync::mpsc::Receiver<Message> {
    let host = Host {
        name: "Kestrel".into(),
        version: "1".into(),
    };
    let extension = Extension {
        id: ID.into(),
        data_dir: std::path::PathBuf::new(),
    };
    bounded(process.request(initialize(&host, &extension, &BTreeMap::new()), budget))
        .await
        .unwrap()
}

pub async fn session(process: &Process) -> Session {
    let mut replies = init(process, BOUND).await;
    Session::negotiate(bounded(replies.recv()).await.expect("initialize response")).unwrap()
}

pub async fn assert_responsive(pool: &Supervisor) {
    let hello =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/extensions/hello-bash/hello");
    let process = pool.launch(ID.into(), Command::new(hello));
    let mut session = session(&process).await;
    assert_eq!(session.commands, ["hello"]);
    let mut replies = bounded(process.request(
        session.command("hello", "", &BTreeMap::new()).unwrap(),
        BOUND,
    ))
    .await
    .unwrap();
    assert!(
        matches!(bounded(replies.recv()).await, Some(Message::Response { id: 1, response: Response::Items(items) }) if matches!(items.as_slice(), [item] if item.id == "greeting"))
    );
    let mut replies = bounded(process.request(session.shutdown().unwrap(), BOUND))
        .await
        .unwrap();
    assert!(matches!(
        bounded(replies.recv()).await,
        Some(Message::Response {
            id: 2,
            response: Response::Shutdown
        })
    ));
    assert_eq!(
        bounded(process.wait()).await.unwrap().outcome,
        Outcome::Exit(Exit::Clean)
    );
}

pub async fn witnessed(pool: &Supervisor, script: &str) -> (Process, tokio::net::UnixStream) {
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let socket = dir.path().join("ready");
    let listener = UnixListener::bind(&socket).unwrap();
    let mut command = Command::new("/usr/bin/python3");
    command
        .arg(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("fixtures")
                .join(script),
        )
        .arg(&socket);
    let process = pool.launch(ID.into(), command);
    let (peer, _) = bounded(listener.accept()).await.unwrap();
    (process, peer)
}

pub async fn flood(pool: &Supervisor) -> Duration {
    let (process, mut witness) = witnessed(pool, "flood.py").await;
    assert_eq!(bounded(witness.read_u8()).await.unwrap(), b'R');
    let resident = std::time::Instant::now();
    assert_eq!(bounded(witness.read(&mut [0])).await.unwrap(), 0);
    let elapsed = resident.elapsed();
    let outcome = bounded(process.wait()).await.unwrap().outcome;
    assert!(
        matches!(outcome, Outcome::MemoryBudget { footprint } if footprint > 256 * 1024 * 1024),
        "{outcome:?}"
    );
    elapsed
}
