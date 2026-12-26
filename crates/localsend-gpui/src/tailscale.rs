//! What Tailscale is doing on this computer, and how to start or install it.
//!
//! Everything that runs a program blocks, so [`detect`] is called on the
//! background executor, and [`launch`] and [`install`] use their own threads.

use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// The port peers listen on.
pub const PEER_PORT: u16 = 53317;
pub const DOWNLOAD_PAGE: &str = "https://tailscale.com/download";
const STATUS_TIMEOUT: Duration = Duration::from_secs(8);
const UP_TIMEOUT: Duration = Duration::from_secs(120);
const INSTALL_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// Lines of installer output kept on screen.
const LOG_LINES: usize = 6;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TailscaleState {
    #[default]
    Checking,
    NotInstalled,
    StoppedOrLoggedOut {
        cli_path: PathBuf,
        detail: String,
    },
    Running {
        self_ip: Option<String>,
        tailnet_name: Option<String>,
        peers: Vec<TailscalePeer>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TailscalePeer {
    pub name: String,
    pub ip: String,
    pub os: String,
    pub online: bool,
}

/// A running install or launch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job {
    Installing,
    Opening,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The package manager is not there.
    ToolMissing(&'static str),
    /// This platform installs by hand, with administrator rights.
    Manual,
    Failed(String),
}

#[derive(Debug)]
pub enum Progress {
    Line(String),
    Done(Result<(), Failure>),
}

/// A send that waits for the peer to answer, or why it did not.
pub enum PeerSend {
    Connecting {
        id: u64,
        items: Vec<localsend_core::engine::SendItem>,
    },
    Failed(String),
}

/// What the Tailscale screen remembers.
pub struct TailscaleUi {
    pub state: TailscaleState,
    /// Replaced by tests, which must not depend on this computer.
    pub detect: fn() -> TailscaleState,
    pub probing: bool,
    pub job: Option<Job>,
    pub failure: Option<Failure>,
    pub log: VecDeque<String>,
    /// By peer address.
    pub sends: BTreeMap<String, PeerSend>,
    pub next_send: u64,
}

impl Default for TailscaleUi {
    fn default() -> Self {
        Self {
            state: TailscaleState::default(),
            detect,
            probing: false,
            job: None,
            failure: None,
            log: VecDeque::new(),
            sends: BTreeMap::new(),
            next_send: 0,
        }
    }
}

impl TailscaleUi {
    pub fn push_log(&mut self, line: String) {
        self.log.push_back(line);
        while self.log.len() > LOG_LINES {
            self.log.pop_front();
        }
    }

    /// Takes the engine's error if it belongs to a waiting send.
    pub fn fail_send(&mut self, error: &str) -> bool {
        let found = self.sends.iter_mut().find(|(ip, send)| {
            matches!(send, PeerSend::Connecting { .. })
                && error.starts_with(&format!("{ip}:{PEER_PORT}:"))
        });
        match found {
            Some((_, send)) => {
                *send = PeerSend::Failed(error.to_string());
                true
            }
            None => false,
        }
    }
}

fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null());
    // Otherwise a console window flashes up on every call.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn on_path(name: &str) -> Option<PathBuf> {
    let name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(&name))
        .find(|path| path.is_file())
}

fn first_file(paths: &[&str]) -> Option<PathBuf> {
    paths.iter().map(PathBuf::from).find(|path| path.is_file())
}

fn find_cli() -> Option<PathBuf> {
    on_path("tailscale").or_else(|| {
        first_file(&[
            r"C:\Program Files\Tailscale\tailscale.exe",
            r"C:\Program Files (x86)\Tailscale\tailscale.exe",
            "/usr/bin/tailscale",
            "/usr/local/bin/tailscale",
            "/opt/homebrew/bin/tailscale",
            "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
        ])
    })
}

/// Waits for `child`, and kills it at the deadline.
fn wait(child: &mut std::process::Child, limit: Duration) -> Result<ExitStatus, String> {
    let end = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if Instant::now() < end => thread::sleep(Duration::from_millis(50)),
            result => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(result.map_or_else(|e| e.to_string(), |_| "timed out".to_string()));
            }
        }
    }
}

fn read_all(pipe: Option<impl Read + Send + 'static>) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            // What was read before an error is still worth parsing.
            let _ = pipe.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

/// Blocks for as long as `tailscale status` takes.
pub fn detect() -> TailscaleState {
    let Some(cli) = find_cli() else {
        return TailscaleState::NotInstalled;
    };
    let stopped = |detail: String| TailscaleState::StoppedOrLoggedOut {
        cli_path: cli.clone(),
        detail,
    };
    let child = command(&cli)
        .args(["status", "--json"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(error) => return stopped(error.to_string()),
    };
    let out = read_all(child.stdout.take());
    let err = read_all(child.stderr.take());
    let status = wait(&mut child, STATUS_TIMEOUT);
    let (out, err) = (
        out.join().unwrap_or_default(),
        err.join().unwrap_or_default(),
    );
    if let Err(error) = status {
        return stopped(error);
    }
    parse_status(&cli, &out)
        .unwrap_or_else(|| stopped(err.lines().next().unwrap_or_default().to_string()))
}

fn ipv4(node: &Value) -> Option<String> {
    node["TailscaleIPs"]
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .find(|ip| ip.parse::<std::net::Ipv4Addr>().is_ok())
        .map(str::to_string)
}

fn peer(node: &Value) -> Option<TailscalePeer> {
    let text = |key: &str| node[key].as_str().unwrap_or_default();
    // Exit nodes rented through Tailscale are not the user's devices.
    let rented = node["Tags"]
        .as_array()
        .is_some_and(|tags| tags.iter().any(|t| t == "tag:mullvad-exit-node"));
    // Phones often report "localhost" as their host name.
    let dns = text("DNSName").split('.').next().unwrap_or_default();
    let name = if dns.is_empty() {
        text("HostName")
    } else {
        dns
    };
    (!rented).then_some(TailscalePeer {
        name: name.to_string(),
        ip: ipv4(node)?,
        os: text("OS").to_string(),
        online: node["Online"].as_bool().unwrap_or(false),
    })
}

/// `None` if `json` is not a status report.
fn parse_status(cli: &Path, json: &str) -> Option<TailscaleState> {
    let status: Value = serde_json::from_str(json).ok()?;
    let backend = status["BackendState"].as_str()?;
    if backend != "Running" {
        return Some(TailscaleState::StoppedOrLoggedOut {
            cli_path: cli.to_path_buf(),
            detail: backend.to_string(),
        });
    }
    let mut peers: Vec<_> = status["Peer"]
        .as_object()
        .into_iter()
        .flat_map(|map| map.values())
        .filter_map(peer)
        .collect();
    peers.sort_by_cached_key(|p| (!p.online, p.name.to_lowercase(), p.ip.clone()));
    Some(TailscaleState::Running {
        self_ip: ipv4(&status["Self"]),
        tailnet_name: status["CurrentTailnet"]["Name"]
            .as_str()
            .map(str::to_string),
        peers,
    })
}

/// Sends each line, also the ones a progress display ends with `\r`.
fn forward(pipe: Option<impl Read + Send + 'static>, tx: UnboundedSender<Progress>) {
    let Some(mut pipe) = pipe else {
        return;
    };
    thread::spawn(move || {
        let mut line = Vec::new();
        let mut chunk = [0; 512];
        while let Ok(read @ 1..) = pipe.read(&mut chunk) {
            for &byte in &chunk[..read] {
                if byte != b'\n' && byte != b'\r' {
                    line.push(byte);
                    continue;
                }
                let text = String::from_utf8_lossy(&line).trim().to_string();
                line.clear();
                // Skips spinners and bars, which have no words.
                if text.chars().any(char::is_alphanumeric) {
                    let _ = tx.send(Progress::Line(text));
                }
            }
        }
    });
}

fn stream(mut command: Command, limit: Duration, tx: UnboundedSender<Progress>) {
    thread::spawn(move || {
        let child = command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let result = child.map_err(|e| e.to_string()).and_then(|mut child| {
            forward(child.stdout.take(), tx.clone());
            forward(child.stderr.take(), tx.clone());
            match wait(&mut child, limit)? {
                status if status.success() => Ok(()),
                status => Err(status.to_string()),
            }
        });
        let _ = tx.send(Progress::Done(result.map_err(Failure::Failed)));
    });
}

/// Opens Tailscale's own app, or on Linux connects with `tailscale up`.
pub fn launch(cli: &Path) -> UnboundedReceiver<Progress> {
    let (tx, rx) = unbounded_channel();
    if cfg!(target_os = "windows") {
        let beside = cli.with_file_name("tailscale-ipn.exe");
        let gui = if beside.is_file() {
            beside
        } else {
            PathBuf::from(r"C:\Program Files\Tailscale\tailscale-ipn.exe")
        };
        // It keeps running, so only the start is waited for.
        let started = command(&gui).spawn();
        let result = started
            .map(drop)
            .map_err(|e| Failure::Failed(e.to_string()));
        let _ = tx.send(Progress::Done(result));
    } else if cfg!(target_os = "macos") {
        let mut open = command(Path::new("open"));
        open.args(["-a", "Tailscale"]);
        stream(open, UP_TIMEOUT, tx);
    } else {
        let mut up = command(cli);
        up.arg("up");
        stream(up, UP_TIMEOUT, tx);
    }
    rx
}

/// Installs with the platform's package manager. Linux only gets the command.
pub fn install() -> UnboundedReceiver<Progress> {
    let (tx, rx) = unbounded_channel();
    let fail = |failure| {
        let _ = tx.send(Progress::Done(Err(failure)));
    };
    if cfg!(target_os = "windows") {
        match on_path("winget") {
            Some(winget) => {
                let mut run = command(&winget);
                run.args([
                    "install",
                    "--id",
                    "Tailscale.Tailscale",
                    "-e",
                    "--accept-package-agreements",
                    "--accept-source-agreements",
                ]);
                stream(run, INSTALL_TIMEOUT, tx);
            }
            None => fail(Failure::ToolMissing("winget")),
        }
    } else if cfg!(target_os = "macos") {
        let brew = on_path("brew")
            .or_else(|| first_file(&["/opt/homebrew/bin/brew", "/usr/local/bin/brew"]));
        match brew {
            Some(brew) => {
                let mut run = command(&brew);
                run.args(["install", "--cask", "tailscale"]);
                stream(run, INSTALL_TIMEOUT, tx);
            }
            None => fail(Failure::ToolMissing("Homebrew")),
        }
    } else {
        let hint = "curl -fsSL https://tailscale.com/install.sh | sh";
        let _ = tx.send(Progress::Line(hint.to_string()));
        fail(Failure::Manual);
    }
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_status_lists_peers_online_first() {
        let json = r#"{"BackendState":"Running","CurrentTailnet":{"Name":"me@example.com"},
            "Self":{"TailscaleIPs":["fd7a::1","100.64.0.1"]},
            "Peer":{
              "a":{"HostName":"nas","OS":"linux","TailscaleIPs":["100.64.0.3"],"Online":false},
              "b":{"HostName":"localhost","DNSName":"pixel.tail.ts.net.","OS":"android",
                   "TailscaleIPs":["100.64.0.2"],"Online":true},
              "c":{"HostName":"v6only","TailscaleIPs":["fd7a::9"],"Online":true}}}"#;
        let Some(TailscaleState::Running {
            self_ip,
            tailnet_name,
            peers,
        }) = parse_status(Path::new("tailscale"), json)
        else {
            panic!("not running");
        };
        assert_eq!(self_ip.as_deref(), Some("100.64.0.1"));
        assert_eq!(tailnet_name.as_deref(), Some("me@example.com"));
        let found: Vec<_> = peers.iter().map(|p| (p.name.as_str(), p.online)).collect();
        assert_eq!(found, [("pixel", true), ("nas", false)]);
    }

    #[test]
    fn other_backend_states_and_garbage_are_told_apart() {
        let cli = Path::new("tailscale");
        for state in ["Stopped", "NeedsLogin"] {
            let json = format!(r#"{{"BackendState":"{state}","Peer":null}}"#);
            assert_eq!(
                parse_status(cli, &json),
                Some(TailscaleState::StoppedOrLoggedOut {
                    cli_path: cli.into(),
                    detail: state.into()
                })
            );
        }
        assert_eq!(parse_status(cli, "failed to connect"), None);
    }

    #[test]
    fn only_the_matching_send_takes_an_error() {
        let mut ui = TailscaleUi::default();
        let send = PeerSend::Connecting {
            id: 1,
            items: Vec::new(),
        };
        ui.sends.insert("100.64.0.2".into(), send);
        assert!(!ui.fail_send("100.64.0.20:53317: refused"));
        assert!(ui.fail_send("100.64.0.2:53317: refused"));
    }
}
