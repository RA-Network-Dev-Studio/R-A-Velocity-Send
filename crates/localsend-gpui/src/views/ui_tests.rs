//! Drives the real window, headless, with two engines talking over loopback.

use super::{RootView, bind_keys};
use crate::app::{AppModel, Probe, Tab};
use gpui::{
    AppContext as _, Entity, ExternalPaths, FileDropEvent, Modifiers, TestAppContext,
    VisualTestContext, point, px,
};
use localsend_core::engine::{
    Command, Engine, EngineHandle, EngineOptions, ServerStatus, Snapshot, TransferState,
};
use localsend_core::paths::AppPaths;
use localsend_core::settings::{DeviceKind, QuickSave, Settings, ThemeMode};
use localsend_core::storage::Persisted;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::runtime::Runtime;
use tokio::sync::oneshot;

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn start(runtime: &Runtime, root: PathBuf, settings: Settings) -> EngineHandle {
    let paths = AppPaths::portable(&root);
    let settings = Settings {
        // Matches no interface: no multicast and no subnet scan.
        network_whitelist: Some(Vec::new()),
        destination: Some(root.join("downloads")),
        ..settings
    };
    settings.save(&paths.data_dir).unwrap();
    let options = EngineOptions {
        server_port: Some(0),
        ..EngineOptions::default()
    };
    runtime
        .block_on(Engine::start_with(paths, options))
        .unwrap()
        .0
}

fn snapshot(engine: &EngineHandle) -> Snapshot {
    engine.state().borrow().clone()
}

fn wait(
    cx: &mut VisualTestContext,
    what: &str,
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    cx.run_until_parked();
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not on screen"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

fn drop_files(cx: &mut VisualTestContext, paths: &[PathBuf]) {
    let position = point(px(400.), px(200.));
    let paths = ExternalPaths(paths.iter().cloned().collect());
    cx.simulate_event(FileDropEvent::Entered { position, paths });
    cx.simulate_event(FileDropEvent::Submit { position });
    cx.run_until_parked();
}

fn open(
    cx: &mut TestAppContext,
    engine: EngineHandle,
) -> (Entity<AppModel>, &mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(bind_keys);
    let (tx, rx) = oneshot::channel();
    tx.send(Ok(engine)).unwrap();
    let model = cx.new(|cx| AppModel::new(rx, cx));
    let (_, cx) = cx.add_window_view({
        let model = model.clone();
        |_, cx| RootView::new(model, cx)
    });
    wait(cx, "the engine", |cx| {
        model.read_with(cx, |m, _| m.snapshot().is_some())
    });
    (model, cx)
}

#[gpui::test]
fn settings_choices_reach_the_engine(cx: &mut TestAppContext) {
    let runtime = Runtime::new().unwrap();
    let temp = Temp(std::env::temp_dir().join(format!("ls-ui-settings-{}", std::process::id())));
    let engine = start(&runtime, temp.0.join("device"), Settings::default());
    let (_, cx) = open(cx, engine.clone());

    click(cx, "tab-settings");
    click(cx, "type-server");
    wait(cx, "the device type", |_| {
        snapshot(&engine).settings.device_type == DeviceKind::Server
    });
    click(cx, "theme-dark");
    wait(cx, "the theme", |_| {
        snapshot(&engine).settings.theme == ThemeMode::Dark
    });

    runtime.block_on(async {
        let _ = engine.send(Command::Shutdown).await;
    });
}

#[gpui::test]
fn drop_type_probe_favorite_and_send_with_a_pin(cx: &mut TestAppContext) {
    let runtime = Runtime::new().unwrap();
    let temp = Temp(std::env::temp_dir().join(format!("ls-ui-{}", std::process::id())));
    let files = temp.0.join("files");
    std::fs::create_dir_all(files.join("album")).unwrap();
    std::fs::write(files.join("album/one.bin"), vec![1; 300_000]).unwrap();
    std::fs::write(files.join("note.txt"), "hi").unwrap();

    let sender = start(&runtime, temp.0.join("sender"), Settings::default());
    let receiver = start(
        &runtime,
        temp.0.join("receiver"),
        Settings {
            alias: "Receiver".into(),
            quick_save: QuickSave::On,
            receive_pin: Some("2468".into()),
            ..Settings::default()
        },
    );
    let ServerStatus::Running { port } = snapshot(&receiver).server else {
        panic!("the receiver is not running");
    };
    let (model, cx) = open(cx, sender.clone());

    // Dropping on the Receive tab queues the items and switches to Send.
    drop_files(cx, &[files.join("album"), files.join("note.txt")]);
    wait(cx, "the sizes", |cx| {
        model.read_with(cx, |m, _| {
            let totals = m.ui.queue.totals();
            assert!(m.ui.tab == Tab::Send);
            !totals.measuring && totals.items == 2 && totals.bytes == 300_002
        })
    });

    // Typed text, with a new line, is added by Enter.
    click(cx, "composer");
    cx.simulate_input("héllo 🙂");
    cx.simulate_keystrokes("shift-enter");
    cx.simulate_input("wörld");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    model.read_with(cx, |m, _| {
        let items = m.ui.queue.send_items();
        assert_eq!(items.len(), 3);
        assert_eq!(
            items[2],
            localsend_core::engine::SendItem::Text("héllo 🙂\nwörld".into())
        );
    });
    click(cx, "remove-3");
    model.read_with(cx, |m, _| assert_eq!(m.ui.queue.items().len(), 2));

    // Manual connection by address.
    click(cx, "address");
    cx.simulate_input(&format!("127.0.0.1:{port}"));
    // The receiver has another port than the sender's own, so this is not
    // taken for this device.
    cx.simulate_keystrokes("enter");
    wait(cx, "the probe", |cx| {
        model.read_with(cx, |m, _| {
            if let Some(Probe::Failed(error)) = &m.ui.probe {
                panic!("probe failed: {error}");
            }
            matches!(m.ui.probe, Some(Probe::Connected(_)))
        })
    });

    // The star marks a favorite without sending.
    click(cx, "favorite-0");
    wait(cx, "the favorite", |_| {
        snapshot(&sender).favorites.devices.len() == 1
    });
    assert!(snapshot(&sender).transfers.is_empty());

    // Clicking the card sends, and the receiver asks for its PIN.
    click(cx, "device-0");
    click(cx, "send-selected");
    let pin_wanted = |_: &mut VisualTestContext| {
        snapshot(&sender)
            .transfers
            .iter()
            .any(|t| t.state == TransferState::PinRequired)
    };
    wait(cx, "the PIN request", pin_wanted);
    cx.run_until_parked();
    cx.simulate_input("1111");
    cx.simulate_keystrokes("enter");
    wait(cx, "the wrong PIN", |cx| {
        model.read_with(cx, |m, _| {
            m.snapshot().is_some_and(|s| {
                s.transfers.iter().any(|t| {
                    t.state == TransferState::PinRequired && m.ui.is_wrong_pin(&t.session_id)
                })
            })
        })
    });
    cx.run_until_parked();
    cx.simulate_input("2468");
    cx.simulate_keystrokes("enter");
    wait(cx, "the transfer", |_| {
        snapshot(&sender)
            .transfers
            .first()
            .is_some_and(|t| t.state == TransferState::Completed)
    });
    let downloads = temp.0.join("receiver/downloads");
    assert_eq!(std::fs::read(downloads.join("note.txt")).unwrap(), b"hi");
    assert_eq!(
        std::fs::metadata(downloads.join("album/one.bin"))
            .unwrap()
            .len(),
        300_000
    );
    // The queue stays for the next recipient.
    model.read_with(cx, |m, _| assert_eq!(m.ui.queue.items().len(), 2));

    runtime.block_on(async {
        let _ = sender.send(Command::Shutdown).await;
        let _ = receiver.send(Command::Shutdown).await;
    });
}

#[gpui::test]
fn cancel_a_send_that_waits_for_the_receiver(cx: &mut TestAppContext) {
    let runtime = Runtime::new().unwrap();
    let temp = Temp(std::env::temp_dir().join(format!("ls-ui-cancel-{}", std::process::id())));
    let sender = start(&runtime, temp.0.join("sender"), Settings::default());
    let receiver = start(&runtime, temp.0.join("receiver"), Settings::default());
    let ServerStatus::Running { port } = snapshot(&receiver).server else {
        panic!("the receiver is not running");
    };
    let (model, cx) = open(cx, sender.clone());
    model.update(cx, |m, cx| {
        m.show_tab(Tab::Send, cx);
        m.add_text("please wait", cx);
        m.probe(&format!("127.0.0.1:{port}"), cx);
    });
    wait(cx, "the device", |_| !snapshot(&sender).devices.is_empty());

    click(cx, "device-0");
    click(cx, "send-selected");
    wait(cx, "the request", |_| {
        !snapshot(&receiver).transfers.is_empty()
    });
    // A second press does not start the same send again.
    click(cx, "send-selected");
    assert_eq!(snapshot(&sender).transfers.len(), 1);

    click(cx, "cancel-send");
    wait(cx, "both sides to stop", |_| {
        let cancelled = |e: &EngineHandle| {
            snapshot(e)
                .transfers
                .iter()
                .all(|t| t.state == TransferState::Cancelled)
        };
        cancelled(&sender) && cancelled(&receiver)
    });

    runtime.block_on(async {
        let _ = sender.send(Command::Shutdown).await;
        let _ = receiver.send(Command::Shutdown).await;
    });
}

#[gpui::test]
fn history_lists_copies_deletes_and_clears_after_a_second_click(cx: &mut TestAppContext) {
    let runtime = Runtime::new().unwrap();
    let temp = Temp(std::env::temp_dir().join(format!("ls-ui-history-{}", std::process::id())));
    let sender = start(&runtime, temp.0.join("sender"), Settings::default());
    let receiver = start(
        &runtime,
        temp.0.join("receiver"),
        Settings {
            quick_save: QuickSave::On,
            ..Settings::default()
        },
    );
    let ServerStatus::Running { port } = snapshot(&receiver).server else {
        panic!("the receiver is not running");
    };
    let (model, cx) = open(cx, sender.clone());
    model.update(cx, |m, cx| {
        m.probe(&format!("127.0.0.1:{port}"), cx);
    });
    wait(cx, "the device", |_| !snapshot(&sender).devices.is_empty());
    let fingerprint = snapshot(&receiver).fingerprint;
    for (count, text) in ["first", "second"].into_iter().enumerate() {
        model.update(cx, |m, cx| {
            m.clear_queue(cx);
            m.add_text(text, cx);
            m.send_to(&fingerprint, cx);
        });
        wait(cx, "the history", |cx| {
            model.read_with(cx, |m, _| {
                m.snapshot()
                    .is_some_and(|s| s.history.entries.len() == count + 1)
            })
        });
    }

    click(cx, "tab-history");
    click(cx, "history-copy-0");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("second"));
    // A message has no file to open.
    assert!(cx.debug_bounds("history-open-0").is_none());

    click(cx, "history-delete-0");
    wait(cx, "the deletion", |_| {
        snapshot(&sender).history.entries.len() == 1
    });
    assert_eq!(snapshot(&sender).history.entries[0].file_name, "first");

    click(cx, "history-clear");
    assert_eq!(snapshot(&sender).history.entries.len(), 1);
    click(cx, "history-confirm");
    wait(cx, "the empty history", |_| {
        snapshot(&sender).history.entries.is_empty()
    });

    runtime.block_on(async {
        let _ = sender.send(Command::Shutdown).await;
        let _ = receiver.send(Command::Shutdown).await;
    });
}
