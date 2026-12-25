//! Two engines talking over IPv4 loopback. Multicast is disabled.

use localsend_core::engine::{
    Command, Direction, Engine, EngineHandle, EngineOptions, Event, FileState, SendItem,
    ServerStatus, Snapshot, Transfer, TransferState,
};
use localsend_core::paths::AppPaths;
use localsend_core::settings::{QuickSave, Settings};
use localsend_core::storage::{HistoryDirection, HistoryEntry, Persisted};
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

const TIMEOUT: Duration = Duration::from_secs(60);

struct Node {
    engine: EngineHandle,
    events: broadcast::Receiver<Event>,
    task: JoinHandle<()>,
    paths: AppPaths,
    root: PathBuf,
}

impl Drop for Node {
    fn drop(&mut self) {
        self.task.abort();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Node {
    async fn start(alias: &str, configure: impl FnOnce(&mut Settings)) -> Node {
        let root = std::env::temp_dir().join(format!("ls-node-{}", uuid::Uuid::new_v4()));
        let paths = AppPaths::portable(&root);
        let mut settings = Settings {
            alias: alias.to_string(),
            quick_save: QuickSave::Off,
            // Matches no interface: no multicast, no subnet scan.
            network_whitelist: Some(Vec::new()),
            ..Settings::default()
        };
        configure(&mut settings);
        settings.save(&paths.data_dir).unwrap();
        let options = EngineOptions {
            server_port: Some(0),
            presence_interval: Duration::from_millis(200),
            device_ttl: Duration::from_secs(2),
            ..EngineOptions::default()
        };
        let (engine, task) = Engine::start_with(paths.clone(), options).await.unwrap();
        let events = engine.events();
        Node {
            engine,
            events,
            task,
            paths,
            root,
        }
    }

    fn snapshot(&self) -> Snapshot {
        self.engine.state().borrow().clone()
    }

    fn port(&self) -> u16 {
        match self.snapshot().server {
            ServerStatus::Running { port } => port,
            other => panic!("server not running: {other:?}"),
        }
    }

    async fn send(&self, command: Command) {
        self.engine.send(command).await.unwrap();
    }

    async fn event<T>(&mut self, mut pick: impl FnMut(Event) -> Option<T>) -> T {
        tokio::time::timeout(TIMEOUT, async {
            loop {
                match self.events.recv().await {
                    Ok(event) => {
                        if let Some(found) = pick(event) {
                            return found;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(error) => panic!("{error}"),
                }
            }
        })
        .await
        .expect("timed out waiting for an event")
    }

    async fn finished(&mut self, direction: Direction) -> Transfer {
        let id = self
            .event(|e| match e {
                Event::TransferFinished {
                    session_id,
                    direction: d,
                    ..
                } if d == direction => Some(session_id),
                _ => None,
            })
            .await;
        self.snapshot()
            .transfers
            .into_iter()
            .find(|t| t.session_id == id)
            .unwrap()
    }

    /// Returns the peer's fingerprint once it is listed.
    async fn connect(&mut self, peer: &Node) -> String {
        let fingerprint = peer.snapshot().fingerprint;
        self.send(Command::ProbeDevice {
            host: "127.0.0.1".to_string(),
            port: peer.port(),
            protocol: None,
        })
        .await;
        let mut state = self.engine.state();
        tokio::time::timeout(
            TIMEOUT,
            state.wait_for(|s| s.devices.iter().any(|d| d.fingerprint == fingerprint)),
        )
        .await
        .expect("device not found")
        .unwrap();
        fingerprint
    }

    async fn request(&mut self) -> localsend_core::engine::IncomingRequest {
        self.event(|e| match e {
            Event::IncomingTransferRequest(request) => Some(request),
            _ => None,
        })
        .await
    }

    async fn accept_all(&mut self) {
        let request = self.request().await;
        self.send(Command::AcceptTransfer {
            session_id: request.session_id,
            file_ids: request.files.into_iter().map(|f| f.id).collect(),
        })
        .await;
    }

    fn downloaded(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.paths.download_dir.join(name)).unwrap()
    }

    fn write(&self, name: &str, content: &[u8]) -> PathBuf {
        let path = self.root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
        path
    }
}

async fn send_items(from: &Node, to: &str, items: Vec<SendItem>, pin: Option<&str>) {
    from.send(Command::Send {
        fingerprint: to.to_string(),
        items,
        pin: pin.map(str::to_string),
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn probing_discovers_both_sides_and_loses_a_stopped_peer() {
    let mut a = Node::start("A", |_| {}).await;
    let mut b = Node::start("B", |_| {}).await;
    let b_fingerprint = a.connect(&b).await;
    let a_fingerprint = a.snapshot().fingerprint;

    let mut state = b.engine.state();
    tokio::time::timeout(
        TIMEOUT,
        state.wait_for(|s| s.devices.iter().any(|d| d.fingerprint == a_fingerprint)),
    )
    .await
    .expect("B did not learn about A")
    .unwrap();

    b.send(Command::Shutdown).await;
    (&mut b.task).await.unwrap();
    let lost = a
        .event(|e| match e {
            Event::DeviceLost { fingerprint } => Some(fingerprint),
            _ => None,
        })
        .await;
    assert_eq!(lost, b_fingerprint);
}

#[tokio::test(flavor = "multi_thread")]
async fn files_folders_and_collisions() {
    let mut a = Node::start("A", |s| s.create_checksums = true).await;
    let mut b = Node::start("B", |_| {}).await;
    let to = a.connect(&b).await;

    let big: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
    let file = a.write("big.bin", &big);
    a.write("folder/one.txt", b"one");
    a.write("folder/sub/two.txt", b"two");
    let folder = a.root.join("folder");

    for _ in 0..2 {
        let items = vec![SendItem::Path(file.clone()), SendItem::Path(folder.clone())];
        send_items(&a, &to, items, None).await;
        b.accept_all().await;
        a.event(|e| match e {
            Event::TransferProgress(p) if p.bytes_done > 0 => Some(()),
            _ => None,
        })
        .await;
        assert_eq!(
            a.finished(Direction::Outgoing).await.state,
            TransferState::Completed
        );
        let received = b.finished(Direction::Incoming).await;
        assert_eq!(
            received.state,
            TransferState::Completed,
            "{:#?}",
            received.files
        );
    }

    assert_eq!(b.downloaded("big.bin"), big);
    assert_eq!(b.downloaded("big (1).bin"), big);
    assert_eq!(b.downloaded("folder/one.txt"), b"one");
    assert_eq!(b.downloaded("folder/sub/two.txt"), b"two");
    assert_eq!(b.downloaded("folder/sub/two (1).txt"), b"two");
    assert_eq!(b.snapshot().history.entries.len(), 6);
    let sent = a.snapshot().history.entries;
    assert_eq!(sent.len(), 6);
    assert!(sent.iter().all(|e| e.direction == HistoryDirection::Sent
        && e.peer_alias == "B"
        && !e.cancelled
        && e.error.is_none()
        && e.path.as_ref().is_some_and(|p| p.is_file())));
}

#[tokio::test(flavor = "multi_thread")]
async fn text_message() {
    let mut a = Node::start("A", |_| {}).await;
    let mut b = Node::start("B", |_| {}).await;
    let to = a.connect(&b).await;

    let text = "https://example.com/?q=1".to_string();
    send_items(&a, &to, vec![SendItem::Text(text.clone())], None).await;
    let request = b.request().await;
    assert_eq!(request.message.as_deref(), Some(text.as_str()));
    let waiting = b.snapshot().transfers.pop().unwrap();
    assert_eq!(waiting.message.as_deref(), Some(text.as_str()));
    assert_eq!(waiting.peer.map(|p| p.ip).as_deref(), Some("127.0.0.1"));
    b.send(Command::AcceptTransfer {
        session_id: request.session_id,
        file_ids: Vec::new(),
    })
    .await;

    assert_eq!(
        a.finished(Direction::Outgoing).await.state,
        TransferState::Completed
    );
    let history = b.snapshot().history;
    assert!(history.entries[0].is_message);
    assert_eq!(history.entries[0].file_name, text);
    let sent = &a.snapshot().history.entries[0];
    assert_eq!(sent.direction, HistoryDirection::Sent);
    assert!(sent.is_message && sent.path.is_none() && sent.error.is_none());
    assert_eq!(sent.file_name, text);
}

#[tokio::test(flavor = "multi_thread")]
async fn pin_then_accept_and_decline() {
    let mut a = Node::start("A", |_| {}).await;
    let mut b = Node::start("B", |s| s.receive_pin = Some("1234".to_string())).await;
    let to = a.connect(&b).await;
    let file = a.write("secret.txt", b"secret");

    send_items(&a, &to, vec![SendItem::Path(file.clone())], Some("0000")).await;
    let (id, invalid) = a
        .event(|e| match e {
            Event::PinRequired {
                session_id,
                invalid,
            } => Some((session_id, invalid)),
            _ => None,
        })
        .await;
    assert!(invalid);
    a.send(Command::SubmitPin {
        session_id: id,
        pin: "1234".to_string(),
    })
    .await;
    b.accept_all().await;
    assert_eq!(
        a.finished(Direction::Outgoing).await.state,
        TransferState::Completed
    );
    b.finished(Direction::Incoming).await;
    assert_eq!(b.downloaded("secret.txt"), b"secret");

    send_items(&a, &to, vec![SendItem::Path(file)], Some("1234")).await;
    let request = b.request().await;
    b.send(Command::DeclineTransfer {
        session_id: request.session_id,
    })
    .await;
    assert_eq!(
        a.finished(Direction::Outgoing).await.state,
        TransferState::Declined
    );
    let entries = a.snapshot().history.entries;
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].error.as_deref(), Some(HistoryEntry::DECLINED));
    assert_eq!(entries[1].error, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unreachable_receiver_is_recorded_as_failed() {
    let mut a = Node::start("A", |_| {}).await;
    let mut b = Node::start("B", |_| {}).await;
    let to = a.connect(&b).await;
    b.send(Command::Shutdown).await;
    (&mut b.task).await.unwrap();
    let file = a.write("lost.txt", b"lost");
    send_items(&a, &to, vec![SendItem::Path(file)], None).await;

    let sent = a.finished(Direction::Outgoing).await;
    assert!(matches!(sent.state, TransferState::Failed(_)));
    let entry = a.snapshot().history.entries.remove(0);
    assert_eq!(entry.direction, HistoryDirection::Sent);
    assert!(entry.error.is_some() && !entry.cancelled);
}

async fn cancel_mid_stream(by_sender: bool) {
    let mut a = Node::start("A", |_| {}).await;
    let mut b = Node::start("B", |_| {}).await;
    let to = a.connect(&b).await;

    // Sparse, so creating it is instant.
    let path = a.root.join("huge.bin");
    std::fs::File::create(&path)
        .unwrap()
        .set_len(512 * 1024 * 1024)
        .unwrap();
    send_items(&a, &to, vec![SendItem::Path(path)], None).await;
    b.accept_all().await;

    let node = if by_sender { &mut a } else { &mut b };
    let id = node
        .event(|e| match e {
            Event::TransferProgress(p) if p.bytes_done > 0 => Some(p.session_id),
            _ => None,
        })
        .await;
    node.send(Command::CancelSession { session_id: id }).await;

    let sent = a.finished(Direction::Outgoing).await;
    let received = b.finished(Direction::Incoming).await;
    assert_eq!(sent.state, TransferState::Cancelled);
    assert_eq!(received.state, TransferState::Cancelled);
    assert!(!matches!(sent.files[0].state, FileState::Done));
    for (node, direction) in [
        (&a, HistoryDirection::Sent),
        (&b, HistoryDirection::Received),
    ] {
        let entries = node.snapshot().history.entries;
        assert_eq!(entries.len(), 1, "{direction:?}");
        assert_eq!(entries[0].direction, direction);
        assert!(entries[0].cancelled && entries[0].error.is_none());
    }

    let partial = b.paths.download_dir.join("huge.bin");
    tokio::time::timeout(TIMEOUT, async {
        while partial.exists() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the partial file was not removed");
}

#[tokio::test(flavor = "multi_thread")]
async fn sender_cancels_mid_stream() {
    cancel_mid_stream(true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn receiver_cancels_mid_stream() {
    cancel_mid_stream(false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_taken_port_is_reported() {
    let listener = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let port = listener.local_addr().unwrap().port();

    let root = std::env::temp_dir().join(format!("ls-port-{}", uuid::Uuid::new_v4()));
    let paths = AppPaths::portable(&root);
    let settings = Settings {
        port,
        network_whitelist: Some(Vec::new()),
        ..Settings::default()
    };
    settings.save(&paths.data_dir).unwrap();
    let (engine, task) = Engine::start(paths).await.unwrap();
    assert!(matches!(
        &engine.state().borrow().server,
        ServerStatus::Failed(error) if error.contains("in use")
    ));
    engine.send(Command::Shutdown).await.unwrap();
    task.await.unwrap();
    std::fs::remove_dir_all(root).unwrap();
}
