//! Drives the real window, headless, with two engines talking over loopback.

use super::{RootView, TrayMenu, bind_keys};
use crate::app::{AppModel, Probe, Tab};
use crate::ipc::IpcAction;
use crate::tailscale::{TailscalePeer, TailscaleState};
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
    click(cx, "category-1");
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
    // The live PIN exchange must keep the updater from taking the lock.
    use crate::updater::{Phase, ReleaseInfo, UpdateStatus, Verified};
    model.update(cx, |m, cx| {
        m.ui.update = UpdateStatus::Available(ReleaseInfo {
            version: "99.0.0".into(),
            html_url: String::new(),
            package: None,
        });
        m.ui.phase = Some(Phase::Ready(std::sync::Arc::new(Verified {
            folder: tempfile::tempdir().unwrap(),
            name: "inert".into(),
            digest: String::new(),
        })));
        m.install_update(cx);
        assert!(matches!(m.ui.phase, Some(Phase::Waiting(_))));
    });
    cx.simulate_input("2468");
    cx.simulate_keystrokes("enter");
    wait(cx, "the transfer", |_| {
        snapshot(&sender)
            .transfers
            .first()
            .is_some_and(|t| t.state == TransferState::Completed)
    });
    wait(cx, "handoff to the disabled installer", |cx| {
        model.read_with(
            cx,
            |m, _| matches!(&m.ui.phase,Some(Phase::Error(e)) if e=="Installation disabled"),
        )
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

#[gpui::test]
fn hebrew_mirrors_the_window_and_the_text_fields(cx: &mut TestAppContext) {
    let runtime = Runtime::new().unwrap();
    let temp = Temp(std::env::temp_dir().join(format!("ls-ui-rtl-{}", std::process::id())));
    let settings = Settings {
        locale: Some("he".into()),
        ..Settings::default()
    };
    let engine = start(&runtime, temp.0.join("device"), settings);
    let (model, cx) = open(cx, engine.clone());
    cx.run_until_parked();

    let left = |cx: &mut VisualTestContext, id| cx.debug_bounds(id).unwrap().left();
    assert!(left(cx, "tab-receive") > left(cx, "tab-settings"));
    assert!(left(cx, "quick-off") > left(cx, "quick-on"));

    // Clicks land on the right-aligned text: its end is at the right edge.
    click(cx, "tab-send");
    click(cx, "composer");
    cx.simulate_input("abc");
    cx.run_until_parked();
    let field = cx.debug_bounds("composer").unwrap();
    let y = field.center().y;
    cx.simulate_click(point(field.left() + px(20.), y), Modifiers::none());
    cx.simulate_input("<");
    cx.run_until_parked();
    cx.simulate_click(point(field.right() - px(14.), y), Modifiers::none());
    cx.simulate_input(">");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    model.read_with(cx, |m, _| {
        assert_eq!(
            m.ui.queue.send_items(),
            [localsend_core::engine::SendItem::Text("<abc>".into())]
        );
    });

    // Back to left-to-right without reopening the window.
    model.update(cx, |m, cx| {
        m.change_settings(|s| s.locale = Some("en".into()), cx)
    });
    wait(cx, "English", |cx| {
        model.read_with(cx, |m, _| !m.lang().is_rtl())
    });
    cx.run_until_parked();
    assert!(left(cx, "tab-receive") < left(cx, "tab-settings"));

    runtime.block_on(async {
        let _ = engine.send(Command::Shutdown).await;
    });
}

#[gpui::test]
fn the_tray_menu_fits_its_popup_in_both_directions(cx: &mut TestAppContext) {
    let runtime = Runtime::new().unwrap();
    let temp = Temp(std::env::temp_dir().join(format!("ls-ui-tray-{}", std::process::id())));
    for locale in ["en", "he"] {
        let settings = Settings {
            locale: Some(locale.into()),
            ..Settings::default()
        };
        let engine = start(&runtime, temp.0.join(locale), settings);
        cx.executor().allow_parking();
        let (tx, rx) = oneshot::channel();
        tx.send(Ok(engine.clone())).unwrap();
        let model = cx.new(|cx| AppModel::new(rx, cx));
        let popup = gpui::size(px(268.), px(355.));
        let window = cx.open_window(popup, |window, cx| {
            TrayMenu::new(model.clone(), std::rc::Rc::new(|_, _| {}), window, cx)
        });
        let cx = &mut VisualTestContext::from_window(window.into(), cx);
        wait(cx, "the engine", |cx| {
            model.read_with(cx, |m, _| m.snapshot().is_some())
        });
        cx.run_until_parked();

        for id in [
            "tray-receive",
            "tray-tailscale",
            "tray-settings",
            "tray-open",
            "tray-quit",
        ] {
            let bounds = cx.debug_bounds(id).unwrap();
            assert!(bounds.right() <= popup.width, "{locale} {id}: {bounds:?}");
            assert!(bounds.bottom() <= popup.height, "{locale} {id}: {bounds:?}");
        }
        let open = cx.debug_bounds("tray-open").unwrap().left();
        let quit = cx.debug_bounds("tray-quit").unwrap().left();
        assert_eq!(open > quit, locale == "he");

        runtime.block_on(async {
            let _ = engine.send(Command::Shutdown).await;
        });
    }
}

/// Tests must not depend on what this computer has installed.
fn fake_tailscale() -> TailscaleState {
    TailscaleState::NotInstalled
}

#[gpui::test]
fn the_tailscale_tab_follows_the_state_and_sends_to_a_peer(cx: &mut TestAppContext) {
    let runtime = Runtime::new().unwrap();
    let temp = Temp(std::env::temp_dir().join(format!("ls-ui-ts-{}", std::process::id())));
    let sender = start(&runtime, temp.0.join("sender"), Settings::default());
    let (model, cx) = open(cx, sender.clone());
    model.update(cx, |m, _| m.ui.tailscale.detect = fake_tailscale);

    click(cx, "tab-tailscale");
    assert!(cx.debug_bounds("tailscale-install").is_some());

    model.update(cx, |m, cx| {
        m.ui.tailscale.state = TailscaleState::StoppedOrLoggedOut {
            cli_path: "tailscale".into(),
            detail: "NeedsLogin".into(),
        };
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("tailscale-open").is_some());
    assert!(cx.debug_bounds("tailscale-refresh").is_some());

    // Nothing listens here, so the send waits and then reports the refusal.
    let peer = |name: &str, ip: &str, online| TailscalePeer {
        name: name.into(),
        ip: ip.into(),
        os: "linux".into(),
        online,
    };
    model.update(cx, |m, cx| {
        m.ui.tailscale.state = TailscaleState::Running {
            self_ip: Some("100.64.0.1".into()),
            tailnet_name: Some("example.ts.net".into()),
            peers: vec![
                peer("nas", "127.0.0.2", true),
                peer("phone", "100.64.0.3", false),
            ],
        };
        cx.notify();
    });
    cx.run_until_parked();
    // An empty queue connects to nobody.
    click(cx, "peer-0");
    model.read_with(cx, |m, _| {
        assert_eq!(m.ui.hint, Some("app.hintEmpty"));
        assert!(m.ui.tailscale.sends.is_empty());
    });
    drop_files(cx, &[]);
    model.read_with(cx, |m, _| assert!(m.ui.tab == Tab::Tailscale));
    model.update(cx, |m, cx| m.add_text("over the mesh", cx));
    click(cx, "peer-send-0");
    model.read_with(cx, |m, _| {
        assert!(m.ui.tailscale.sends.contains_key("127.0.0.2"));
    });
    // An offline peer cannot be clicked.
    click(cx, "peer-1");
    model.read_with(cx, |m, _| assert_eq!(m.ui.tailscale.sends.len(), 1));

    runtime.block_on(async {
        let _ = sender.send(Command::Shutdown).await;
    });
}

#[gpui::test]
fn send_to_batches_a_selection_and_leaves_the_rest_of_the_queue(cx: &mut TestAppContext) {
    let runtime = Runtime::new().unwrap();
    let temp = Temp(std::env::temp_dir().join(format!("ls-ui-ipc-{}", std::process::id())));
    let sender = start(&runtime, temp.0.join("sender"), Settings::default());
    let receiver = start(
        &runtime,
        temp.0.join("receiver"),
        Settings {
            quick_save: QuickSave::On,
            ..Settings::default()
        },
    );
    let files: Vec<PathBuf> = ["old.txt", "one.txt", "two.txt"]
        .iter()
        .map(|name| {
            let path = temp.0.join(name);
            std::fs::write(&path, name).unwrap();
            path
        })
        .collect();
    let ServerStatus::Running { port } = snapshot(&receiver).server else {
        panic!("the receiver has no server");
    };
    let target = format!("127.0.0.1:{port}");
    let (model, cx) = open(cx, sender.clone());
    model.update(cx, |m, cx| m.add_paths(vec![files[0].clone()], cx));

    // Two processes, one per selected file. The peer is not known yet.
    for path in &files[1..] {
        let action = IpcAction::SendPathsToPeer {
            target: target.clone(),
            paths: vec![path.clone()],
        };
        model.update(cx, |m, cx| m.handle_ipc(action, cx));
    }
    model.read_with(cx, |m, _| {
        assert!(m.ui.tab == Tab::Send);
        assert_eq!(m.ui.pending.len(), 1);
    });
    cx.executor().advance_clock(Duration::from_secs(2));
    wait(cx, "the files", |_| {
        snapshot(&receiver)
            .transfers
            .iter()
            .any(|t| t.state.is_finished())
    });
    let received = snapshot(&receiver);
    assert_eq!(received.transfers.len(), 1, "one session for both files");
    assert_eq!(received.transfers[0].files.len(), 2);
    model.read_with(cx, |m, _| assert!(m.ui.pending.is_empty()));

    runtime.block_on(async {
        let _ = sender.send(Command::Shutdown).await;
        let _ = receiver.send(Command::Shutdown).await;
    });
}

#[gpui::test]
fn privacy_and_language_controls(cx: &mut TestAppContext) {
    let runtime = Runtime::new().unwrap();
    let temp = Temp(std::env::temp_dir().join(format!("velocity-privacy-{}", std::process::id())));
    let engine = start(
        &runtime,
        temp.0.join("device"),
        Settings {
            locale: Some("en".into()),
            ..Settings::default()
        },
    );
    let (model, cx) = open(cx, engine.clone());
    model.update(cx, |m, cx| {
        let crate::app::Connection::Ready(snapshot) = &mut m.connection else {
            panic!()
        };
        snapshot.local_ips = vec![
            "192.0.2.10".parse().unwrap(),
            "2001:db8::42".parse().unwrap(),
        ];
        cx.notify();
    });
    click(cx, "copy-address");
    assert_eq!(
        cx.read_from_clipboard().and_then(|i| i.text()).as_deref(),
        Some("192.0.2.10, 2001:db8::42")
    );
    click(cx, "tab-settings");
    click(cx, "category-4");
    click(cx, "record-history");
    wait(cx, "history preference", |_| {
        !snapshot(&engine).settings.save_to_history
    });
    click(cx, "tab-receive");
    click(cx, "tab-settings");
    assert!(cx.debug_bounds("mask-ip").is_some());
    click(cx, "category-1");
    click(cx, "languages");
    cx.simulate_input("עברית");
    cx.simulate_keystrokes("enter");
    wait(cx, "Hebrew selection", |_| {
        snapshot(&engine).settings.locale.as_deref() == Some("he")
    });
    click(cx, "languages");
    cx.simulate_keystrokes("down escape");
    assert!(cx.debug_bounds("language-search").is_none());
    assert_eq!(snapshot(&engine).settings.locale.as_deref(), Some("he"));
    runtime.block_on(async {
        let _ = engine.send(Command::Shutdown).await;
    });
}
