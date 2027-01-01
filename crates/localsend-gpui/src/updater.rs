//! Stable Windows packages from the official GitHub release feed.
use anyhow::{Context as _, ensure};
use localsend_core::install;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Duration};
use tokio::sync::{mpsc, oneshot};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const RELEASES: &str = "https://github.com/RA-Network-Dev-Studio/R-A-Velocity-Send/releases";
const LATEST_RELEASE: &str =
    "https://api.github.com/repos/RA-Network-Dev-Studio/R-A-Velocity-Send/releases/latest";
const USER_AGENT: &str = concat!("RA-Velocity-Send/", env!("CARGO_PKG_VERSION"));
const LIMIT: u64 = 128 * 1024 * 1024;
// Set only by reviewed source change after out-of-band approval by Adam or Roy.
const PUBLISHER: Option<&str> = None;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    pub html_url: String,
    pub package: Option<Package>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    name: String,
    url: String,
    digest: String,
    size: u64,
}

#[derive(Debug)]
pub struct Verified {
    pub folder: tempfile::TempDir,
    pub name: String,
    pub digest: String,
}
#[derive(Debug)]
pub enum Phase {
    Downloading(u64),
    Verifying,
    Ready(Arc<Verified>),
    Waiting(Arc<Verified>),
    Error(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(ReleaseInfo),
    Failed(String),
    Updated,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
    size: u64,
}

fn package_name(windows_x64: bool, installed: bool) -> Option<&'static str> {
    windows_x64.then_some(if installed {
        "ra-velocity-send-setup.exe"
    } else {
        "ra-velocity-send-portable.exe"
    })
}
fn select(release: &Release, name: &str) -> Option<Package> {
    let mut matches = release.assets.iter().filter(|a| a.name == name);
    let a = matches.next()?;
    let url = format!("{RELEASES}/download/{}/{name}", release.tag_name);
    let digest = a.digest.as_ref()?.strip_prefix("sha256:")?;
    if matches.next().is_some()
        || a.browser_download_url != url
        || !(1..=LIMIT).contains(&a.size)
        || decode_hex::<32>(digest).is_err()
    {
        return None;
    }
    Some(Package {
        name: name.into(),
        url,
        digest: digest.into(),
        size: a.size,
    })
}
fn evaluate(release: Release, current: &str) -> anyhow::Result<UpdateStatus> {
    let v = semver::Version::parse(
        release
            .tag_name
            .strip_prefix('v')
            .unwrap_or(&release.tag_name),
    )?;
    if release.draft
        || release.prerelease
        || !v.pre.is_empty()
        || !v.cmp_precedence(&semver::Version::parse(current)?).is_gt()
    {
        return Ok(UpdateStatus::UpToDate);
    }
    let exe = std::env::current_exe()?;
    let installed = exe.parent().is_some_and(install::is_installed);
    let package = package_name(cfg!(all(windows, target_arch = "x86_64")), installed)
        .and_then(|name| select(&release, name));
    Ok(UpdateStatus::Available(ReleaseInfo {
        version: v.to_string(),
        html_url: format!("{RELEASES}/tag/{}", release.tag_name),
        package,
    }))
}
fn client() -> reqwest::Result<reqwest::Client> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::Client::builder()
        .https_only(true)
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(20))
        .build()
}
async fn fetch() -> anyhow::Result<UpdateStatus> {
    let release = client()?
        .get(LATEST_RELEASE)
        .timeout(Duration::from_secs(12))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    evaluate(release, CURRENT_VERSION)
}

// Retain the temporary directory until the worker has taken ownership.
pub fn restart(verified: &Verified, version: &str) -> anyhow::Result<()> {
    ensure!(
        PUBLISHER.is_some() && cfg!(windows),
        "Installation disabled"
    );
    let exe = std::env::current_exe()?;
    let installed = install::is_installed(exe.parent().context("Missing install folder")?);
    ensure!(
        Some(verified.name.as_str()) == package_name(cfg!(target_arch = "x86_64"), installed),
        "Package mode changed"
    );
    worker()?
        .env("VELOCITY_RECOVER", "no")
        .env("VELOCITY_ACK", uuid::Uuid::new_v4().to_string())
        .env("VELOCITY_VERSION", version)
        .env(
            "VELOCITY_PACKAGE",
            verified.folder.path().join(&verified.name),
        )
        .env("VELOCITY_DIGEST", &verified.digest)
        .env("VELOCITY_TARGET", exe)
        .env("VELOCITY_INSTALLED", if installed { "yes" } else { "no" })
        .spawn()?;
    Ok(())
}

fn worker() -> anyhow::Result<std::process::Command> {
    let data = localsend_core::paths::AppPaths::system()
        .context("Missing app directory")?
        .data_dir;
    let mut worker = std::process::Command::new(
        std::path::PathBuf::from(
            std::env::var_os("SystemRoot").context("Missing Windows directory")?,
        )
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
    );
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        worker.creation_flags(0x08000000);
    }
    worker
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("update.ps1"),
        ])
        .env("VELOCITY_PARENT", std::process::id().to_string())
        .env("VELOCITY_DATA", data);
    Ok(worker)
}

// A crashed worker leaves an unlocked journal. Never replace an image
// while this instance is still mapped or a live worker owns the journal.
pub fn recover_interrupted() -> anyhow::Result<bool> {
    if !publisher_configured() || !cfg!(windows) {
        return Ok(false);
    }
    let exe = std::env::current_exe()?;
    let mut backup = exe.clone().into_os_string();
    backup.push(".velocity-rollback");
    let marker = std::path::PathBuf::from(backup).join("pending");
    if !marker.try_exists()? {
        return Ok(false);
    }
    match std::fs::File::open(marker) {
        Ok(_) => {}
        Err(e) if e.raw_os_error() == Some(32) => return Ok(false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    }
    worker()?
        .env("VELOCITY_TARGET", exe)
        .env("VELOCITY_RECOVER", "yes")
        .env_remove("VELOCITY_ACK")
        .spawn()?;
    Ok(true)
}

pub fn confirm_startup() -> bool {
    let Some(token) = std::env::var_os("VELOCITY_ACK") else {
        return false;
    };
    let Ok(id) = uuid::Uuid::parse_str(&token.to_string_lossy()) else {
        return false;
    };
    let Some(paths) = localsend_core::paths::AppPaths::system() else {
        return false;
    };
    use std::io::Write;
    std::fs::File::create_new(paths.data_dir.join(id.to_string()))
        .and_then(|mut f| f.write_all(CURRENT_VERSION.as_bytes()))
        .is_ok()
}

pub fn publisher_configured() -> bool {
    PUBLISHER.is_some()
}
pub fn check() -> oneshot::Receiver<Result<UpdateStatus, String>> {
    let (tx, rx) = oneshot::channel();
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())
            .and_then(|runtime| runtime.block_on(fetch()).map_err(|e| e.to_string()));
        let _ = tx.send(result);
    });
    rx
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut result = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(result, "{byte:02x}").unwrap();
    }
    result
}
fn decode_hex<const N: usize>(s: &str) -> anyhow::Result<[u8; N]> {
    ensure!(
        s.len() == 2 * N && s.is_ascii(),
        "Invalid verification data"
    );
    let mut bytes = [0; N];
    for (n, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&s[2 * n..2 * n + 2], 16)?;
    }
    Ok(bytes)
}
fn verify(
    package: &Package,
    version: &str,
    hash: &str,
    key: Option<&str>,
    sig: &[u8],
) -> anyhow::Result<()> {
    ensure!(hash == package.digest, "SHA-256 mismatch");
    let key = ed25519_dalek::VerifyingKey::from_bytes(&decode_hex(
        key.context("No approved publisher key in this build")?,
    )?)?;
    let message = format!(
        "R&A Velocity Send\nv{version}\nwindows-x86_64\n{}\n{}\n{hash}\n",
        package.name, package.size
    );
    let signature = ed25519_dalek::Signature::from_slice(sig)?;
    key.verify_strict(message.as_bytes(), &signature)
        .context("Invalid publisher signature")
}
async fn stream(info: ReleaseInfo, tx: &mpsc::UnboundedSender<Phase>) -> anyhow::Result<()> {
    use std::io::Write;
    let package = info.package.context("Unsupported package")?;
    let folder = tempfile::Builder::new().prefix("velocity-").tempdir()?;
    let mut out = std::fs::File::create_new(folder.path().join(&package.name))?;
    let http = client()?;
    let mut response = http.get(&package.url).send().await?.error_for_status()?;
    let mut hash = Sha256::new();
    let mut total = 0;
    let mut percent = 0;
    while let Some(chunk) = response.chunk().await? {
        total += chunk.len() as u64;
        ensure!(total <= package.size, "Oversized package");
        out.write_all(&chunk)?;
        hash.update(&chunk);
        let next = 100 * total / package.size;
        if next > percent {
            percent = next;
            let _ = tx.send(Phase::Downloading(percent));
        }
    }
    ensure!(total == package.size, "Incomplete download");
    out.sync_all()?;
    drop(out);
    let _ = tx.send(Phase::Verifying);
    let digest = hex(&hash.finalize());
    ensure!(digest == package.digest, "SHA-256 mismatch");
    ensure!(
        PUBLISHER.is_some(),
        "No approved publisher key in this build"
    );
    let mut signature = http
        .get(format!("{}.manifest.sig", package.url))
        .send()
        .await?
        .error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = signature.chunk().await? {
        ensure!(bytes.len() + chunk.len() <= 64, "Invalid signature size");
        bytes.extend_from_slice(&chunk);
    }
    verify(&package, &info.version, &digest, PUBLISHER, &bytes)?;
    let _ = tx.send(Phase::Ready(Arc::new(Verified {
        folder,
        name: package.name,
        digest,
    })));
    Ok(())
}
pub fn download(info: ReleaseInfo) -> (oneshot::Sender<()>, mpsc::UnboundedReceiver<Phase>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let (cancel, cancelled) = oneshot::channel();
    std::thread::spawn(move || {
        let run = || -> anyhow::Result<()> {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async {
    tokio::select! {
        _ = cancelled => Ok(()),
        result = tokio::time::timeout(Duration::from_secs(300), stream(info, &tx)) => result?,
    }
})
        };
        if let Err(error) = run() {
            let _ = tx.send(Phase::Error(error.to_string()));
        }
    });
    (cancel, rx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer as _, SigningKey};
    fn package() -> Package {
        Package {
            name: "ra-velocity-send-portable.exe".into(),
            url: String::new(),
            digest: hex(&Sha256::digest(b"abc")),
            size: 3,
        }
    }
    #[test]
    fn rejects_prereleases_and_ambiguous_or_foreign_assets() {
        let p = package();
        assert_eq!(package_name(false, true), None);
        assert_eq!(package_name(true, false), Some(p.name.as_str()));
        assert_eq!(package_name(true, true), Some("ra-velocity-send-setup.exe"));
        let asset = || Asset {
            name: p.name.clone(),
            browser_download_url: format!("{RELEASES}/download/v2.10.0/{}", p.name),
            size: 3,
            digest: Some(format!("sha256:{}", p.digest)),
        };
        let mut r = Release {
            tag_name: "v2.10.0".into(),
            draft: false,
            prerelease: false,
            assets: vec![asset()],
        };
        assert!(select(&r, &p.name).is_some());
        r.assets.push(asset());
        assert!(select(&r, &p.name).is_none());
        r.assets.pop();
        r.assets[0].browser_download_url = "https://example.org".into();
        assert!(select(&r, &p.name).is_none());
        r.tag_name = "v2.10.0-rc.1".into();
        assert_eq!(evaluate(r, "2.9.9").unwrap(), UpdateStatus::UpToDate);
    }
    #[test]
    fn requires_both_exact_digest_and_signed_manifest() {
        let p = package();
        let mut seed = [0; 32];
        for chunk in seed.as_chunks_mut::<16>().0 {
            chunk.copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        }
        let signer = SigningKey::from_bytes(&seed);
        let key = hex(&signer.verifying_key().to_bytes());
        let sig=signer.sign(format!("R&A Velocity Send\nv2.4.0\nwindows-x86_64\nra-velocity-send-portable.exe\n3\n{}\n",p.digest).as_bytes()).to_bytes();
        assert!(verify(&p, "2.4.0", &p.digest, Some(&key), &sig).is_ok());
        assert!(verify(&p, "2.4.0", &p.digest, None, &sig).is_err());
        assert!(verify(&p, "2.4.0", "wrong", Some(&key), &sig).is_err());
        assert!(verify(&p, "2.4.1", &p.digest, Some(&key), &sig).is_err());
        assert!(verify(&p, "2.4.0", &p.digest, Some(&key), &[0; 64]).is_err());
    }
}
