//! Asks GitHub whether a newer release has been published.

use serde::Deserialize;
use std::time::Duration;
use tokio::sync::oneshot;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const LATEST_RELEASE: &str =
    "https://api.github.com/repos/RA-Network-Dev-Studio/R-A-Velocity-Send/releases/latest";
const USER_AGENT: &str = concat!("RA-Velocity-Send/", env!("CARGO_PKG_VERSION"));
const TIMEOUT: Duration = Duration::from_secs(10);
const SETUP_ASSET: &str = "ra-velocity-send-setup.exe";
const PORTABLE_ASSET: &str = "ra-velocity-send-portable.exe";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    /// The tag without its leading `v`.
    pub version: String,
    pub html_url: String,
    /// The release notes. Not shown yet.
    #[allow(dead_code)]
    pub body: String,
    pub setup_url: Option<String>,
    /// Not offered yet: the buttons download Setup.
    #[allow(dead_code)]
    pub portable_url: Option<String>,
}

impl ReleaseInfo {
    /// The installer, or else the release page.
    pub fn download_url(&self) -> &str {
        self.setup_url.as_deref().unwrap_or(&self.html_url)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(ReleaseInfo),
    Failed(String),
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    body: Option<String>,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

/// `2.2.1`, `v2.2` or `2.2.1-rc1` as numbers. A suffix is ignored.
pub fn parse_semver(text: &str) -> Option<(u64, u64, u64)> {
    let text = text.trim();
    let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
    let core = text.split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|part| part.parse::<u64>().ok());
    let major = parts.next()??;
    let minor = parts.next().unwrap_or(Some(0))?;
    let patch = parts.next().unwrap_or(Some(0))?;
    parts.next().is_none().then_some((major, minor, patch))
}

fn evaluate(release: Release, current: &str) -> Result<UpdateStatus, String> {
    let tag = release.tag_name.trim();
    let version = tag.strip_prefix(['v', 'V']).unwrap_or(tag).to_string();
    let latest = parse_semver(&version).ok_or_else(|| format!("unexpected tag \"{tag}\""))?;
    if Some(latest) <= parse_semver(current) {
        return Ok(UpdateStatus::UpToDate);
    }
    let asset = |wanted: &str| {
        release
            .assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(wanted))
            .map(|a| a.browser_download_url.clone())
    };
    Ok(UpdateStatus::Available(ReleaseInfo {
        setup_url: asset(SETUP_ASSET),
        portable_url: asset(PORTABLE_ASSET),
        version,
        html_url: release.html_url,
        body: release.body.unwrap_or_default(),
    }))
}

async fn fetch() -> Result<UpdateStatus, String> {
    // Fails only if a provider is already installed, which is just as good.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let describe = |error: reqwest::Error| error.without_url().to_string();
    let client = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(TIMEOUT)
        .https_only(true)
        .build()
        .map_err(describe)?;
    let release = client
        .get(LATEST_RELEASE)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(describe)?
        .json::<Release>()
        .await
        .map_err(describe)?;
    evaluate(release, CURRENT_VERSION)
}

/// Runs the request on its own thread and runtime, since `reqwest` needs tokio
/// and the caller is on GPUI's executor. The result is never `Idle` or
/// `Checking`.
pub fn check() -> oneshot::Receiver<Result<UpdateStatus, String>> {
    let (tx, rx) = oneshot::channel();
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())
            .and_then(|runtime| runtime.block_on(fetch()));
        // The receiver is gone only if the app is already closing.
        let _ = tx.send(result);
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert!(parse_semver("2.2.1") > parse_semver("2.2.0"));
        assert!(parse_semver("v2.10.0") > parse_semver("2.9.9"));
        assert_eq!(parse_semver("v2.2"), Some((2, 2, 0)));
        assert_eq!(parse_semver("latest"), None);
        assert_eq!(parse_semver("2.2.0.1"), None);
    }

    #[test]
    fn only_a_newer_release_is_offered() {
        let release = |tag: &str| Release {
            tag_name: tag.to_string(),
            html_url: "https://github.com/page".to_string(),
            body: None,
            assets: vec![],
        };
        assert_eq!(
            evaluate(release("v2.2.0"), "2.2.0"),
            Ok(UpdateStatus::UpToDate)
        );
        let Ok(UpdateStatus::Available(found)) = evaluate(release("v2.2.1"), "2.2.0") else {
            panic!("no update");
        };
        assert_eq!(found.version, "2.2.1");
        assert_eq!(found.download_url(), "https://github.com/page");
    }
}
