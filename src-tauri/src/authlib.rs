//! authlib-injector (the "Ely.by patch"): downloading and installing
//! `<clientDir>\libs\authlib-injector.jar`.
//!
//! The game needs it to talk to authserver.ely.by (login session, skins and
//! online servers). The launcher downloads it automatically when an ely.by
//! account is active (during setup and again before Play if it went missing),
//! and the "Download Ely.by patch" button in Settings calls `download` directly.

use crate::config::Paths;
use serde_json::Value;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

const API_LATEST: &str =
    "https://api.github.com/repos/yushijinhun/authlib-injector/releases/latest";
/// Used when the GitHub API is unreachable or rate-limited.
const FALLBACK_URL: &str =
    "https://github.com/yushijinhun/authlib-injector/releases/download/v1.2.8/authlib-injector-1.2.8.jar";
/// Class that every authlib-injector jar contains; used to reject HTML error pages etc.
const MARKER: &str = "moe/yushi/authlibinjector/AuthlibInjector.class";

/// `<clientDir>\libs\authlib-injector.jar`
pub fn agent_path(paths: &Paths) -> PathBuf {
    let libs = paths.cef_dir.parent().unwrap_or(&paths.cef_dir);
    libs.join("authlib-injector.jar")
}

fn is_jar_with(bytes: &[u8], marker: &str) -> bool {
    match zip::ZipArchive::new(Cursor::new(bytes)) {
        Ok(mut zip) => zip.by_name(marker).is_ok(),
        Err(_) => false,
    }
}

pub fn is_valid(path: &Path) -> bool {
    fs::read(path).map(|b| is_jar_with(&b, MARKER)).unwrap_or(false)
}

pub fn is_installed(paths: &Paths) -> bool {
    is_valid(&agent_path(paths))
}

fn fetch(agent: &ureq::Agent, url: &str, accept: &str) -> Result<Vec<u8>, String> {
    let resp = agent
        .get(url)
        .set("Accept", accept)
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(code, _) => format!("HTTP {}", code),
            ureq::Error::Transport(t) => format!("{}", t.kind()),
        })?;
    let mut buf = Vec::new();
    resp.into_reader()
        .take(8 * 1024 * 1024)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    Ok(buf)
}

/// API asset URL of the newest `authlib-injector-*.jar` release asset.
fn latest_asset_url(agent: &ureq::Agent) -> Option<(String, String)> {
    let text = fetch(agent, API_LATEST, "application/vnd.github+json").ok()?;
    let v: Value = serde_json::from_slice(&text).ok()?;
    let assets = v.get("assets")?.as_array()?;
    for a in assets {
        let name = a.get("name").and_then(|n| n.as_str()).unwrap_or("");
        if name.starts_with("authlib-injector") && name.ends_with(".jar") {
            // the API asset url + Accept: application/octet-stream downloads the file
            if let Some(url) = a.get("url").and_then(|u| u.as_str()) {
                return Some((name.to_string(), url.to_string()));
            }
        }
    }
    None
}

/// Downloads the newest authlib-injector into `<clientDir>\libs` and returns its size in bytes.
pub fn download(paths: &Paths, log: &dyn Fn(String)) -> Result<u64, String> {
    let dest = agent_path(paths);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {}", parent.display(), e))?;
    }
    let agent = crate::net::agent();
    let mut urls: Vec<(String, String)> = Vec::new();
    if let Some((name, url)) = latest_asset_url(&agent) {
        urls.push((name, url));
    }
    urls.push(("authlib-injector-1.2.8.jar (pinned)".to_string(), FALLBACK_URL.to_string()));
    let mut errors: Vec<String> = Vec::new();
    for (label, url) in &urls {
        match fetch(&agent, url, "application/octet-stream") {
            Ok(bytes) => {
                if !is_jar_with(&bytes, MARKER) {
                    errors.push(format!("{}: downloaded file is not authlib-injector", label));
                    continue;
                }
                let size = bytes.len() as u64;
                crate::config::write_atomic(&dest, &bytes)
                    .map_err(|e| format!("could not save authlib-injector.jar: {}", e))?;
                log(format!(
                    "authlib-injector {} downloaded ({} KB) -> {}",
                    label,
                    size / 1024,
                    dest.display()
                ));
                return Ok(size);
            }
            Err(e) => errors.push(format!("{}: {}", label, e)),
        }
    }
    Err(errors.join("; "))
}

/// Downloads only when the jar is missing or broken.
pub fn ensure(paths: &Paths, log: &dyn Fn(String)) -> Result<(), String> {
    if is_installed(paths) {
        return Ok(());
    }
    log("ely.by patch missing, downloading authlib-injector".to_string());
    download(paths, log).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Live check against GitHub: `cargo test live_download -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_download() {
        let dir = std::env::temp_dir().join("kmstr-authlib-test");
        let _ = fs::remove_dir_all(&dir);
        let cef = dir.join("libs").join("cef");
        fs::create_dir_all(&cef).unwrap();
        let paths = Paths {
            cef_dir: cef,
            ..crate::config::resolve(&crate::config::Config::default(), &dir)
        };
        let log = |line: String| println!("{}", line);
        let size = download(&paths, &log).unwrap();
        println!("downloaded {} bytes to {}", size, agent_path(&paths).display());
        assert!(is_installed(&paths));
        let _ = fs::remove_dir_all(&dir);
    }
}
