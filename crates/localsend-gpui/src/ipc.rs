//! One running app per user. A second copy hands its command line to the first
//! over loopback TCP and exits.
//!
//! A lock file decides which copy is first, so copies started together (Explorer
//! starts one per selected file) cannot all win. The port file also holds a
//! random token: without it, any local process, of any user, could make this
//! app send files.

use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::{sleep, timeout};

pub const PORT_FILE: &str = "ipc.port";
const LOCK_FILE: &str = "instance.lock";
const MAX_MESSAGE: u64 = 1 << 20;
const IO_LIMIT: Duration = Duration::from_secs(3);
/// Tries, 100 ms apart, to reach a first copy that is starting or quitting.
const ATTEMPTS: u32 = 100;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum IpcAction {
    Activate,
    QueuePaths { paths: Vec<PathBuf> },
    SendPathsToPeer { target: String, paths: Vec<PathBuf> },
}

#[derive(Serialize, Deserialize)]
struct Request {
    token: String,
    action: IpcAction,
}

/// Reads `--queue PATH…` or `--send-to TARGET PATH…`. Relative paths are
/// resolved here, as the running copy has another working directory.
pub fn parse_args(
    args: impl IntoIterator<Item = OsString>,
    cwd: &Path,
) -> Result<IpcAction, String> {
    let mut args = args.into_iter();
    let Some(flag) = args.next() else {
        return Ok(IpcAction::Activate);
    };
    let target = match flag.to_str() {
        Some("--queue") => None,
        Some("--send-to") => Some(
            args.next()
                .and_then(|t| t.into_string().ok())
                .filter(|t| !t.is_empty())
                .ok_or("--send-to needs a fingerprint or host")?,
        ),
        _ => return Err(format!("unknown argument {flag:?}")),
    };
    let paths: Vec<PathBuf> = args
        .filter(|a| !a.is_empty())
        .map(|a| cwd.join(a))
        .collect();
    if paths.is_empty() {
        return Err(format!("{flag:?} needs a path"));
    }
    Ok(match target {
        None => IpcAction::QueuePaths { paths },
        Some(target) => IpcAction::SendPathsToPeer { target, paths },
    })
}

/// Held by the first copy. Dropping it lets another take over.
pub struct Instance {
    port_file: PathBuf,
    server: tokio::task::JoinHandle<()>,
    _lock: File,
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.server.abort();
        // Runs before the lock is released, so this is still our file.
        let _ = std::fs::remove_file(&self.port_file);
    }
}

pub enum Claim {
    /// This is the first copy. `action` is already waiting in the receiver.
    Primary(Instance, UnboundedReceiver<IpcAction>),
    /// A running copy took `action`: exit now.
    Forwarded,
}

pub async fn claim(dir: &Path, action: IpcAction) -> io::Result<Claim> {
    std::fs::create_dir_all(dir)?;
    let port_file = dir.join(PORT_FILE);
    for _ in 0..ATTEMPTS {
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join(LOCK_FILE))?;
        match lock.try_lock() {
            Ok(()) => return serve(port_file, lock, action).await,
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(error)) => return Err(error),
        }
        if forward(&port_file, &action).await.is_ok() {
            return Ok(Claim::Forwarded);
        }
        sleep(Duration::from_millis(100)).await;
    }
    Err(io::Error::other("the running copy does not answer"))
}

async fn serve(port_file: PathBuf, lock: File, action: IpcAction) -> io::Result<Claim> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let token = uuid::Uuid::new_v4().simple().to_string();
    let contents = format!("{} {token}", listener.local_addr()?.port());
    // A new file, renamed into place: readers never see half of it.
    let part = port_file.with_extension("port.part");
    let _ = std::fs::remove_file(&part);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    io::Write::write_all(&mut options.open(&part)?, contents.as_bytes())?;
    std::fs::rename(&part, &port_file)?;

    let (sender, received) = unbounded_channel();
    // Cannot fail: the receiver is right here.
    let _ = sender.send(action);
    let server = tokio::spawn(async move {
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    let (sender, token) = (sender.clone(), token.clone());
                    tokio::spawn(async move {
                        if let Ok(Err(error)) = timeout(IO_LIMIT, take(stream, token, sender)).await
                        {
                            tracing::warn!("bad IPC request: {error}");
                        }
                    });
                }
                Err(error) => {
                    tracing::warn!("IPC accept failed: {error}");
                    sleep(Duration::from_millis(100)).await;
                }
            }
        }
    });
    let instance = Instance {
        port_file,
        server,
        _lock: lock,
    };
    Ok(Claim::Primary(instance, received))
}

/// Handles one request. "ok" means the app has it.
async fn take(
    stream: TcpStream,
    token: String,
    sender: UnboundedSender<IpcAction>,
) -> io::Result<()> {
    let mut stream = BufReader::new(stream);
    let mut line = String::new();
    (&mut stream).take(MAX_MESSAGE).read_line(&mut line).await?;
    let request: Request = serde_json::from_str(&line).map_err(io::Error::other)?;
    if request.token != token {
        return Err(io::Error::other("wrong token"));
    }
    sender
        .send(request.action)
        .map_err(|_| io::Error::other("closing"))?;
    stream.write_all(b"ok\n").await
}

async fn forward(port_file: &Path, action: &IpcAction) -> io::Result<()> {
    let contents = std::fs::read_to_string(port_file)?;
    let (port, token) = contents
        .split_once(' ')
        .and_then(|(port, token)| Some((port.parse::<u16>().ok()?, token)))
        .ok_or_else(|| io::Error::other("bad port file"))?;
    let request = Request {
        token: token.to_string(),
        action: action.clone(),
    };
    let mut message = serde_json::to_string(&request).map_err(io::Error::other)?;
    message.push('\n');
    timeout(IO_LIMIT, async {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await?;
        // Explorer gave this process the right to take the foreground.
        allow_foreground();
        stream.write_all(message.as_bytes()).await?;
        let mut reply = [0; 3];
        stream.read_exact(&mut reply).await?;
        if &reply == b"ok\n" {
            Ok(())
        } else {
            Err(io::Error::other("refused"))
        }
    })
    .await?
}

/// Lets the running copy raise its window.
fn allow_foreground() {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn AllowSetForegroundWindow(process: u32) -> i32;
        }
        // SAFETY: takes a plain number; `ASFW_ANY` is -1.
        unsafe { AllowSetForegroundWindow(u32::MAX) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<IpcAction, String> {
        parse_args(args.iter().map(OsString::from), Path::new("/here"))
    }

    #[test]
    fn command_lines_parse() {
        assert_eq!(parse(&[]), Ok(IpcAction::Activate));
        assert_eq!(
            parse(&["--queue", "a b.txt"]),
            Ok(IpcAction::QueuePaths {
                paths: vec![Path::new("/here").join("a b.txt")]
            })
        );
        assert_eq!(
            parse(&["--send-to", "AB12", "/x/y"]),
            Ok(IpcAction::SendPathsToPeer {
                target: "AB12".into(),
                paths: vec!["/x/y".into()]
            })
        );
        for bad in [
            &["--queue"][..],
            &["--send-to"],
            &["--send-to", "AB"],
            &["--nope"],
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn messages_survive_a_round_trip() {
        for action in [
            IpcAction::Activate,
            IpcAction::QueuePaths {
                paths: vec!["/a/שלום \"q\"\n.txt".into()],
            },
            IpcAction::SendPathsToPeer {
                target: "10.0.0.2".into(),
                paths: vec![r"C:\a & b".into()],
            },
        ] {
            let text = serde_json::to_string(&action).unwrap();
            assert!(!text.contains('\n'), "one message per line");
            assert_eq!(serde_json::from_str::<IpcAction>(&text).unwrap(), action);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn later_copies_forward_to_the_first_and_can_take_over() {
        let dir = std::env::temp_dir().join(format!("rav-ipc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let queue = |n: u32| IpcAction::QueuePaths {
            paths: vec![format!("/f{n}").into()],
        };
        // Started together, as by a multiple selection: exactly one wins.
        let started: Vec<_> = (0..5)
            .map(|n| {
                let (dir, action) = (dir.clone(), queue(n));
                tokio::spawn(async move { claim(&dir, action).await.unwrap() })
            })
            .collect();
        let mut first = Vec::new();
        for task in started {
            if let Claim::Primary(instance, received) = task.await.unwrap() {
                first.push((instance, received));
            }
        }
        assert_eq!(first.len(), 1);
        let (instance, mut received) = first.pop().unwrap();
        let mut seen = Vec::new();
        for _ in 0..5 {
            seen.push(received.recv().await.unwrap());
        }
        assert!((0..5).all(|n| seen.contains(&queue(n))));

        // A wrong token is refused.
        let port_file = dir.join(PORT_FILE);
        let real = std::fs::read_to_string(&port_file).unwrap();
        let port = real.split(' ').next().unwrap();
        std::fs::write(&port_file, format!("{port} guess")).unwrap();
        assert!(forward(&port_file, &IpcAction::Activate).await.is_err());
        assert!(received.try_recv().is_err());

        drop(instance);
        assert!(!port_file.exists());
        let next = claim(&dir, IpcAction::Activate).await.unwrap();
        assert!(matches!(next, Claim::Primary(..)));
        drop(next);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
