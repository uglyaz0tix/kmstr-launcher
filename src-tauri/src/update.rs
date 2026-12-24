//! Auto-update of the client patch from GitHub Releases.
//!
//! Every release of the update repository holds two assets produced by the
//! client build (`scripts/build-vendor.ps1` / `scripts/build.ps1 -Vendor`):
//!
//!   kmstr-payload.jar  - net/kmstr/** classes, CEF bridge and UI resources
//!   kmstr-patcher.jar  - single-pass ASM patcher (KmstrPatcher)
//!
//! `refresh()` asks GitHub for the latest release (`releases/latest`), compares
//! the asset ids with `<data>/tools/update.json` and, when they differ,
//! downloads the assets through the GitHub API (`Accept: application/octet-stream`,
//! works for public and private repos alike), validates that they are real jars
//! and stores them in `<data>/tools`. `patch::ensure_tools` then prefers those
//! downloaded files, and the existing pipeline sees a new payload SHA-1 and
//! re-patches the client jar automatically.
//!
//! Configuration (environment):
//!   KMSTR_UPDATE_REPO   owner/repo of the release repository (default below)
//!   KMSTR_UPDATE_TOKEN  optional GitHub token (private repos / rate limit)
//!   KMSTR_NO_UPDATE=1   disable the check (local development)

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Cursor, Read};
use std::path::Path;

/// Repository that publishes the `patch-*` releases.
pub const DEFAULT_REPO: &str = "uglyaz0tix/kmstr-launcher";
const PAYLOAD_ASSET: &str = "kmstr-payload.jar";
const PATCHER_ASSET: &str = "kmstr-patcher.jar";
const PAYLOAD_MARKER: &str = "net/kmstr/KmstrHook.class";
const PATCHER_MARKER: &str = "KmstrPatcher.class";
const API: &str = "https://api.github.com";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UpdateState {
    /// GitHub asset ids of the last applied release (0 = none).
    #[serde(default)]
    pub payload_asset: u64,
    #[serde(default)]
    pub patcher_asset: u64,
    #[serde(default)]
    pub tag: String,
}

pub fn repo() -> String {
    std::env::var("KMSTR_UPDATE_REPO")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_REPO.to_string())
}

pub fn token() -> Option<String> {
    std::env::var("KMSTR_UPDATE_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn enabled() -> bool {
    match std::env::var("KMSTR_NO_UPDATE") {
        Ok(v) => {
            let t = v.trim();
            !(t == "1" || t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("yes"))
        }
        Err(_) => true,
    }
}

/// State saved by the last successful `refresh()` (stored in `<tools>/update.json`).
pub fn read_state(tools: &Path) -> Option<UpdateState> {
    let text = fs::read_to_string(tools.join("update.json")).ok()?;
    serde_json::from_str::<UpdateState>(&text).ok()
}

fn is_jar_with(bytes: &[u8], marker: &str) -> bool {
    match zip::ZipArchive::new(Cursor::new(bytes)) {
        Ok(mut zip) => zip.by_name(marker).is_ok(),
        Err(_) => false,
    }
}

fn auth_header(token: &Option<String>) -> Option<String> {
    token.as_ref().map(|t| format!("Bearer {}", t))
}

fn api_get(agent: &ureq::Agent, url: &str, token: &Option<String>) -> Result<serde_json::Value, String> {
    let mut req = agent
        .get(url)
        .set("Accept", "application/vnd.github+json")
        .set("X-GitHub-Api-Version", "2022-11-28");
    if let Some(h) = auth_header(token) {
        req = req.set("Authorization", &h);
    }
    let resp = req.call().map_err(describe)?;
    let text = resp.into_string().map_err(|e| format!("GitHub reply: {}", e))?;
    serde_json::from_str::<serde_json::Value>(&text).map_err(|e| format!("Bad GitHub JSON: {}", e))
}

fn download(agent: &ureq::Agent, asset: &serde_json::Value, token: &Option<String>) -> Result<Vec<u8>, String> {
    let url = asset
        .get("url")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "release asset has no API url".to_string())?;
    let mut req = agent.get(url).set("Accept", "application/octet-stream");
    if let Some(h) = auth_header(token) {
        req = req.set("Authorization", &h);
    }
    let resp = req.call().map_err(describe)?;
    let mut buf = Vec::new();
    resp.into_reader()
        .take(32 * 1024 * 1024)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Download failed: {}", e))?;
    Ok(buf)
}

fn describe(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, _) => match code {
            401 | 403 => "GitHub: access denied (check KMSTR_UPDATE_TOKEN for a private repo)".to_string(),
            404 => "GitHub: repository or release not found".to_string(),
            0 => "GitHub: request failed".to_string(),
            c => format!("GitHub: HTTP {}", c),
        },
        ureq::Error::Transport(t) => format!("GitHub unreachable ({})", t.kind()),
    }
}

fn asset_id(asset: &serde_json::Value) -> u64 {
    asset.get("id").and_then(|v| v.as_u64()).unwrap_or(0)
}

fn find_asset<'a>(assets: &'a [serde_json::Value], name: &str) -> Option<&'a serde_json::Value> {
    assets
        .iter()
        .find(|a| a.get("name").and_then(|n| n.as_str()) == Some(name))
}

/// Checks the latest GitHub release and downloads `kmstr-payload.jar` /
/// `kmstr-patcher.jar` when their asset ids changed. Returns `Ok(Some(tag))`
/// when something was downloaded, `Ok(None)` when already up to date and
/// `Err(reason)` when GitHub could not be reached (callers fall back to the
/// existing tools / embedded copies).
pub fn refresh(tools: &Path, log: &dyn Fn(String)) -> Result<Option<String>, String> {
    let repo = repo();
    if repo.is_empty() {
        return Ok(None);
    }
    fs::create_dir_all(tools).map_err(|e| format!("{}: {}", tools.display(), e))?;
    let agent = crate::net::agent();
    let tok = token();
    let release = api_get(
        &agent,
        &format!("{}/repos/{}/releases/latest", API, repo),
        &tok,
    )?;
    let tag = release
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let assets: Vec<serde_json::Value> = release
        .get("assets")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut state = read_state(tools).unwrap_or_default();
    let mut changed = false;

    for (name, marker, label) in [
        (PAYLOAD_ASSET, PAYLOAD_MARKER, "payload"),
        (PATCHER_ASSET, PATCHER_MARKER, "patcher"),
    ] {
        let Some(asset) = find_asset(&assets, name) else {
            continue;
        };
        let id = asset_id(asset);
        let target = tools.join(name);
        let current = if label == "payload" {
            state.payload_asset
        } else {
            state.patcher_asset
        };
        let have = id != 0 && current == id && target.is_file()
            && fs::read(&target).map(|b| is_jar_with(&b, marker)).unwrap_or(false);
        if have {
            continue;
        }
        let bytes = download(&agent, asset, &tok)?;
        if !is_jar_with(&bytes, marker) {
            return Err(format!("release asset {} is not a valid jar", name));
        }
        let sha = crate::net::sha1_hex(&bytes);
        crate::config::write_atomic(&target, &bytes)
            .map_err(|e| format!("could not store {}: {}", name, e))?;
        if label == "payload" {
            state.payload_asset = id;
        } else {
            state.patcher_asset = id;
        }
        changed = true;
        log(format!(
            "update {}: {} {} ({} KB, sha1 {})",
            tag,
            label,
            name,
            bytes.len() / 1024,
            &sha[..8.min(sha.len())]
        ));
    }

    state.tag = tag.clone();
    let text = serde_json::to_string_pretty(&state).map_err(|e| e.to_string())?;
    crate::config::write_atomic(&tools.join("update.json"), text.as_bytes())?;
    Ok(if changed {
        Some(format!("client patch updated to {}", tag))
    } else {
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(id: u64, name: &str) -> serde_json::Value {
        serde_json::json!({"id": id, "name": name, "url": format!("https://api.github.com/x/{}", id)})
    }

    #[test]
    fn finds_assets_by_name() {
        let assets = vec![asset(1, "kmstr-payload.jar"), asset(2, "kmstr-patcher.jar")];
        assert_eq!(asset_id(find_asset(&assets, "kmstr-patcher.jar").unwrap()), 2);
        assert!(find_asset(&assets, "other.jar").is_none());
        assert_eq!(find_asset(&assets, "kmstr-payload.jar").map(asset_id), Some(1));
    }

    #[test]
    fn state_roundtrip_and_missing_file() {
        let dir = std::env::temp_dir().join(format!("kmstr-update-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert!(read_state(&dir).is_none());
        let st = UpdateState { payload_asset: 11, patcher_asset: 22, tag: "patch-1".into() };
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("update.json"), serde_json::to_string(&st).unwrap()).unwrap();
        let back = read_state(&dir).expect("state");
        assert_eq!(back.payload_asset, 11);
        assert_eq!(back.patcher_asset, 22);
        assert_eq!(back.tag, "patch-1");
        let _ = fs::remove_dir_all(&dir);
    }
}
