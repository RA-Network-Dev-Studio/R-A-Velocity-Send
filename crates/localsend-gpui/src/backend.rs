//! Runs `localsend-core` on its own tokio runtime, next to GPUI's executor.

use anyhow::Context as _;
use localsend_core::engine::{Engine, EngineHandle};
use localsend_core::paths::AppPaths;
use tokio::runtime::{Builder, Runtime};
use tokio::sync::oneshot;

pub struct Backend {
    runtime: Runtime,
}

impl Backend {
    pub fn new() -> anyhow::Result<Self> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("localsend-core")
            .enable_all()
            .build()
            .context("cannot start the async runtime")?;
        Ok(Self { runtime })
    }

    pub fn block_on<T>(&self, future: impl Future<Output = T>) -> T {
        self.runtime.block_on(future)
    }

    /// For services that must run on the same runtime, such as the Linux tray.
    pub fn runtime(&self) -> tokio::runtime::Handle {
        self.runtime.handle().clone()
    }

    /// Starts the engine in the background, so the window can open at once.
    pub fn start_engine(&self) -> oneshot::Receiver<anyhow::Result<EngineHandle>> {
        let (tx, rx) = oneshot::channel();
        self.runtime.spawn(async move {
            let started = async {
                let paths = AppPaths::system().context("no home directory")?;
                let (engine, _task) = Engine::start(paths).await?;
                anyhow::Ok(engine)
            };
            // The receiver is gone only if the app is already closing.
            let _ = tx.send(started.await);
        });
        rx
    }
}
