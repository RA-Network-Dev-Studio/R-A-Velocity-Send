use localsend_core::engine::{Command, CommandError, Engine, Event};
use localsend_core::paths::AppPaths;

#[tokio::test]
async fn settings_and_identity_survive_a_restart() {
    let root = std::env::temp_dir().join(format!("ls-engine-{}", uuid::Uuid::new_v4()));

    let (engine, task) = Engine::start(AppPaths::portable(&root)).await.unwrap();
    let mut state = engine.state();
    let fingerprint = state.borrow().fingerprint.clone();
    let mut settings = state.borrow().settings.clone();
    settings.alias = "Renamed".to_string();
    engine
        .send(Command::UpdateSettings(Box::new(settings)))
        .await
        .unwrap();
    state.changed().await.unwrap();
    engine.send(Command::Shutdown).await.unwrap();
    task.await.unwrap();

    let (engine, _task) = Engine::start(AppPaths::portable(&root)).await.unwrap();
    assert_eq!(engine.state().borrow().settings.alias, "Renamed");
    assert_eq!(engine.state().borrow().fingerprint, fingerprint);

    let mut events = engine.events();
    engine
        .send(Command::RemoveFavorite {
            fingerprint: "unknown".to_string(),
        })
        .await
        .unwrap();
    // Server and discovery events may come first.
    loop {
        if let Event::CommandFailed(error) = events.recv().await.unwrap() {
            assert!(matches!(error, CommandError::NotFound(_)));
            break;
        }
    }

    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn scanning_is_reported_until_discovery_ends() {
    let root = std::env::temp_dir().join(format!("ls-scan-{}", uuid::Uuid::new_v4()));
    let (engine, _task) = Engine::start(AppPaths::portable(&root)).await.unwrap();
    let mut state = engine.state();
    // The refresh at startup waits for answers before it ends.
    assert!(state.borrow_and_update().scanning);
    let ended = state.wait_for(|snapshot| !snapshot.scanning);
    tokio::time::timeout(std::time::Duration::from_secs(60), ended)
        .await
        .unwrap()
        .unwrap();

    engine.send(Command::RefreshDevices).await.unwrap();
    state.wait_for(|snapshot| snapshot.scanning).await.unwrap();
    state.wait_for(|snapshot| !snapshot.scanning).await.unwrap();
    std::fs::remove_dir_all(root).unwrap();
}
