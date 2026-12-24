use crate::config::GAME_VERSION;
use crate::net;
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::Path;

pub const MANIFEST_URL: &str = "https://launchermeta.mojang.com/mc/game/version_manifest_v2.json";
pub const LIBRARIES_URL: &str = "https://libraries.minecraft.net/";
pub const RESOURCES_URL: &str = "https://resources.download.minecraft.net/";

#[derive(Clone, Debug)]
pub struct Artifact {
    pub id: String,
    pub url: String,
    /// Relative path with forward slashes (libraries layout).
    pub path: String,
    pub size: u64,
    pub sha1: String,
}

fn str_at<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("")
}

fn artifact_from(v: &Value) -> Option<Artifact> {
    let path = str_at(v, "path").to_string();
    if path.is_empty() {
        return None;
    }
    let mut url = str_at(v, "url").to_string();
    if url.is_empty() {
        url = format!("{}{}", LIBRARIES_URL, path);
    }
    Some(Artifact {
        id: String::new(),
        url,
        path,
        size: v.get("size").and_then(|x| x.as_u64()).unwrap_or(0),
        sha1: str_at(v, "sha1").to_string(),
    })
}

/// Fetches the 1.20.1 version json from Mojang. Falls back to the cached copy
/// when the network is down.
pub fn fetch_version_json(agent: &ureq::Agent, cache: &Path) -> Result<(Value, bool), String> {
    match fetch_online(agent) {
        Ok((v, raw)) => {
            // atomic replace so a crash mid-download cannot leave a truncated cache
            let _ = crate::config::write_atomic(cache, raw.as_bytes());
            Ok((v, false))
        }
        Err(e) => {
            if let Ok(raw) = fs::read_to_string(cache) {
                if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                    return Ok((v, true));
                }
            }
            Err(e)
        }
    }
}

fn fetch_online(agent: &ureq::Agent) -> Result<(Value, String), String> {
    let manifest_text = net::get_text(agent, MANIFEST_URL)?;
    let manifest: Value = serde_json::from_str(&manifest_text)
        .map_err(|e| format!("Bad version manifest: {}", e))?;
    let url = manifest
        .get("versions")
        .and_then(|v| v.as_array())
        .and_then(|a| {
            a.iter().find(|v| {
                v.get("id").and_then(|i| i.as_str()) == Some(GAME_VERSION)
            })
        })
        .and_then(|v| v.get("url"))
        .and_then(|u| u.as_str())
        .ok_or_else(|| format!("{} is missing from the version manifest", GAME_VERSION))?
        .to_string();
    let text = net::get_text(agent, &url)?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("Bad version json: {}", e))?;
    Ok((v, text))
}

pub fn client_artifact(vj: &Value) -> Result<Artifact, String> {
    let c = vj
        .get("downloads")
        .and_then(|d| d.get("client"))
        .ok_or("The version json has no client download")?;
    let url = str_at(c, "url").to_string();
    if url.is_empty() {
        return Err("The version json client download has no URL".to_string());
    }
    Ok(Artifact {
        id: GAME_VERSION.to_string(),
        url,
        path: String::new(),
        size: c.get("size").and_then(|x| x.as_u64()).unwrap_or(0),
        sha1: str_at(c, "sha1").to_string(),
    })
}

pub fn asset_index(vj: &Value) -> Result<Artifact, String> {
    let a = vj
        .get("assetIndex")
        .ok_or("The version json has no asset index")?;
    let url = str_at(a, "url").to_string();
    if url.is_empty() {
        return Err("The asset index has no URL".to_string());
    }
    Ok(Artifact {
        id: str_at(a, "id").to_string(),
        url,
        path: String::new(),
        size: a.get("size").and_then(|x| x.as_u64()).unwrap_or(0),
        sha1: str_at(a, "sha1").to_string(),
    })
}

pub fn main_class(vj: &Value) -> String {
    let s = str_at(vj, "mainClass");
    if s.is_empty() {
        "net.minecraft.client.main.Main".to_string()
    } else {
        s.to_string()
    }
}

/// Mojang `os.name` for the machine we are running on.
fn os_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else {
        "linux"
    }
}

/// Mojang `os.arch` rule matching (x86_64 / arm64).
fn os_arch_matches(want: &str) -> bool {
    match want {
        "x86_64" | "x64" | "amd64" => cfg!(target_arch = "x86_64"),
        "arm64" | "aarch64" => cfg!(target_arch = "aarch64"),
        "x86" | "i386" => cfg!(target_arch = "x86"),
        _ => false,
    }
}

/// Mojang rule evaluation for this machine (OS + arch, no demo features).
pub fn rules_allow(lib: &Value) -> bool {
    let rules = match lib.get("rules").and_then(|r| r.as_array()) {
        Some(r) => r,
        None => return true,
    };
    let mut allowed = false;
    for rule in rules {
        let mut applies = true;
        if let Some(os) = rule.get("os") {
            let name = str_at(os, "name");
            if !name.is_empty() && name != os_name() {
                applies = false;
            }
            let arch = str_at(os, "arch");
            if !arch.is_empty() && !os_arch_matches(arch) {
                applies = false;
            }
        }
        if rule.get("features").is_some() {
            applies = false;
        }
        if applies {
            allowed = str_at(rule, "action") == "allow";
        }
    }
    allowed
}

fn maven_path(name: &str) -> String {
    let parts: Vec<&str> = name.split(':').collect();
    if parts.len() < 3 {
        return String::new();
    }
    let group = parts[0].replace('.', "/");
    let artifact = parts[1];
    let version = parts[2];
    let classifier = if parts.len() > 3 {
        format!("-{}", parts[3])
    } else {
        String::new()
    };
    format!(
        "{}/{}/{}/{}-{}{}.jar",
        group, artifact, version, artifact, version, classifier
    )
}

pub struct LibSet {
    pub jars: Vec<Artifact>,
    pub natives: Vec<Artifact>,
}

/// Splits the version libraries into classpath jars and the windows native
/// jars, honouring the Mojang rules (same outcome as launch\prepare.ps1).
pub fn resolve_libraries(vj: &Value) -> LibSet {
    let mut jars = Vec::new();
    let mut natives = Vec::new();
    let mut seen = HashSet::new();
    let libs = match vj.get("libraries").and_then(|l| l.as_array()) {
        Some(l) => l,
        None => return LibSet { jars, natives },
    };
    for lib in libs {
        if !rules_allow(lib) {
            continue;
        }
        let name = str_at(lib, "name");
        // platform native bundles (:natives-windows / :natives-linux / :natives-macos...)
        // are already filtered to this OS + arch by rules_allow
        let native_entry = name.contains(":natives-");
        let downloads = lib.get("downloads");
        let from_downloads = downloads
            .and_then(|d| d.get("artifact"))
            .and_then(artifact_from);
        let rel = maven_path(name);
        let mut art = match from_downloads {
            Some(a) => a,
            None => {
                if rel.is_empty() {
                    continue;
                }
                Artifact {
                    id: String::new(),
                    url: format!("{}{}", LIBRARIES_URL, rel),
                    path: rel,
                    size: 0,
                    sha1: String::new(),
                }
            }
        };
        art.id = name.to_string();
        if !seen.insert(art.path.clone()) {
            continue;
        }
        if native_entry {
            natives.push(art);
        } else {
            jars.push(art);
        }
    }
    LibSet { jars, natives }
}

/// Unique asset objects (hash, size) from an asset index json.
pub fn asset_objects(index_text: &str) -> Result<Vec<(String, u64)>, String> {
    let v: Value = serde_json::from_str(index_text).map_err(|e| format!("Bad asset index: {}", e))?;
    let objects = v
        .get("objects")
        .and_then(|o| o.as_object())
        .ok_or("The asset index has no objects")?;
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(objects.len());
    for (_, obj) in objects {
        let hash = str_at(obj, "hash").to_string();
        if hash.len() < 3 || !seen.insert(hash.clone()) {
            continue;
        }
        let size = obj.get("size").and_then(|s| s.as_u64()).unwrap_or(0);
        out.push((hash, size));
    }
    Ok(out)
}

pub fn rel_path(rel: &str) -> std::path::PathBuf {
    rel.split('/').filter(|s| !s.is_empty()).collect()
}
