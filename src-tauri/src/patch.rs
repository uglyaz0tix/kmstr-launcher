use crate::config::write_atomic;
use crate::net;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Embedded at compile time as a FALLBACK: the patcher (ASM + KmstrPatcher)
/// and the compiled client payload (net/kmstr/**, org/cef/**, net/kmstr/ui/**).
///
/// The payload is picked up from the client checkout at runtime whenever
/// `<clientDir>\work\kmstr-official.jar` exists, so rebuilding the client
/// (patch.ps1 / build.ps1) is enough: the launcher re-patches with the new
/// classes on its next setup run without rebuilding the launcher exe. The
/// embedded copy is only used when the client checkout has no build yet.
const PATCHER_JAR: &[u8] = include_bytes!("../vendor/kmstr-patcher.jar");
const PAYLOAD_JAR: &[u8] = include_bytes!("../vendor/kmstr-payload.jar");

pub const HOOK_MARKER: &str = "net/kmstr/KmstrHook.class";
/// Path of the fresh client build produced by the client's patch.ps1.
const CLIENT_PAYLOAD_REL: [&str; 2] = ["work", "kmstr-official.jar"];

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Stamp {
    pub vanilla_sha1: String,
    pub payload_sha1: String,
    /// SHA-1 of the patcher jar, so a changed rule set (or patcher
    /// build) invalidates a jar patched with the previous one.
    #[serde(default)]
    pub patcher_sha1: String,
    pub hooks: u32,
    pub entries: u32,
}

fn is_valid_jar_with(bytes: &[u8], marker: &str) -> bool {
    match zip::ZipArchive::new(Cursor::new(bytes)) {
        Ok(mut zip) => zip.by_name(marker).is_ok(),
        Err(_) => false,
    }
}

fn client_payload_path(client_dir: &Path) -> PathBuf {
    let mut p = client_dir.to_path_buf();
    for part in CLIENT_PAYLOAD_REL {
        p.push(part);
    }
    p
}

fn write_if_changed(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Ok(existing) = fs::read(path) {
        if existing == bytes {
            return Ok(());
        }
    }
    write_atomic(path, bytes)
}

/// Runtime-selected patcher + payload jars, unpacked under `<data>/tools`.
pub struct Tools {
    pub patcher: PathBuf,
    pub payload: PathBuf,
    /// True when the payload came from the client checkout instead of the embedded copy.
    pub payload_from_client: bool,
    /// True when the payload was downloaded from the GitHub update release.
    pub payload_from_github: bool,
}

const PATCHER_MARKER: &str = "KmstrPatcher.class";

fn github_payload(tools: &Path) -> Option<Vec<u8>> {
    let st = crate::update::read_state(tools)?;
    if st.payload_asset == 0 {
        return None;
    }
    let bytes = fs::read(tools.join("kmstr-payload.jar")).ok()?;
    if is_valid_jar_with(&bytes, HOOK_MARKER) {
        Some(bytes)
    } else {
        None
    }
}

fn github_patcher(tools: &Path) -> Option<Vec<u8>> {
    let st = crate::update::read_state(tools)?;
    if st.patcher_asset == 0 {
        return None;
    }
    let bytes = fs::read(tools.join("kmstr-patcher.jar")).ok()?;
    if is_valid_jar_with(&bytes, PATCHER_MARKER) {
        Some(bytes)
    } else {
        None
    }
}

/// Unpacks the patcher and payload jars into <data>/tools.
///
/// Priority for the payload: (1) the jar downloaded from the GitHub update
/// release by `update::refresh` (recorded in `update.json`), (2) the client
/// checkout's `work/kmstr-official.jar` (local development), (3) the embedded
/// vendor copy. The patcher uses the GitHub-downloaded one when present,
/// otherwise the embedded copy.
pub fn ensure_tools(tools: &Path, client_dir: &Path) -> Result<Tools, String> {
    fs::create_dir_all(tools).map_err(|e| format!("{}: {}", tools.display(), e))?;
    let patcher = tools.join("kmstr-patcher.jar");
    match github_patcher(tools) {
        Some(_) => {}
        None => write_if_changed(&patcher, PATCHER_JAR)?,
    }

    let payload = tools.join("kmstr-payload.jar");
    let mut from_client = false;
    let mut from_github = false;
    if github_payload(tools).is_some() {
        from_github = true;
    } else {
        let candidate = client_payload_path(client_dir);
        match fs::read(&candidate) {
            Ok(bytes) if is_valid_jar_with(&bytes, HOOK_MARKER) => {
                write_if_changed(&payload, &bytes)?;
                from_client = true;
            }
            _ => {
                write_if_changed(&payload, PAYLOAD_JAR)?;
            }
        }
    }
    Ok(Tools {
        patcher,
        payload,
        payload_from_client: from_client,
        payload_from_github: from_github,
    })
}

/// SHA-1 pair (payload, patcher) of the jars `ensure_tools` would select right
/// now, without touching the disk. Used by `play()` to notice that a newer
/// payload (client rebuild or GitHub update) has not been patched in yet.
pub fn effective_tool_sha1(tools: &Path, client_dir: &Path) -> (String, String) {
    let payload_sha = match github_payload(tools) {
        Some(bytes) => net::sha1_hex(&bytes),
        None => match fs::read(client_payload_path(client_dir)) {
            Ok(bytes) if is_valid_jar_with(&bytes, HOOK_MARKER) => net::sha1_hex(&bytes),
            _ => net::sha1_hex(PAYLOAD_JAR),
        },
    };
    let patcher_sha = match github_patcher(tools) {
        Some(bytes) => net::sha1_hex(&bytes),
        None => net::sha1_hex(PATCHER_JAR),
    };
    (payload_sha, patcher_sha)
}



pub fn read_stamp(path: &Path) -> Option<Stamp> {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Stamp>(&s).ok())
}

pub fn write_stamp(path: &Path, stamp: &Stamp) -> Result<(), String> {
    let text = serde_json::to_string_pretty(stamp).map_err(|e| e.to_string())?;
    write_atomic(path, text.as_bytes())
}

/// The patched jar is reused only when it was built from this exact vanilla
/// jar by this exact patcher and payload, and still carries the client entry
/// class.
pub fn is_patched_valid(
    patched: &Path,
    stamp_path: &Path,
    vanilla_sha1: &str,
    payload_sha1: &str,
    patcher_sha1: &str,
) -> bool {
    let stamp = match read_stamp(stamp_path) {
        Some(s) => s,
        None => return false,
    };
    if stamp.vanilla_sha1 != vanilla_sha1
        || stamp.payload_sha1 != payload_sha1
        || stamp.patcher_sha1 != patcher_sha1
    {
        return false;
    }
    let file = match File::open(patched) {
        Ok(f) => f,
        Err(_) => return false,
    };
    match zip::ZipArchive::new(file) {
        Ok(mut zip) => zip.by_name(HOOK_MARKER).is_ok(),
        Err(_) => false,
    }
}

/// Runs KmstrPatcher against the vanilla jar. Patcher lines:
/// `BEGIN <hooks>`, `STEP <i> <hooks> <owner>.<method> <label>`, `DONE entries=<n>`.
/// `on_step(done, total, label)` fires for every applied hook; returns
/// (hooks, entries written).
pub fn run_patcher(
    java: &Path,
    patcher_jar: &Path,
    payload_jar: &Path,
    vanilla: &Path,
    out_tmp: &Path,
    on_step: &mut dyn FnMut(u32, u32, &str),
) -> Result<(u32, u32), String> {
    let _ = fs::remove_file(out_tmp);
    let mut cmd = Command::new(java);
    cmd.arg("-XX:TieredStopAtLevel=1")
        .arg("-Xshare:auto")
        .arg("-cp")
        .arg(patcher_jar)
        .arg("KmstrPatcher")
        .arg(vanilla)
        .arg(out_tmp)
        .arg(payload_jar);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Could not start the patcher: {}", e))?;

    let mut stderr_pipe = child.stderr.take().ok_or("patcher stderr unavailable")?;
    let err_thread = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr_pipe.read_to_string(&mut s);
        s
    });

    let stdout = child.stdout.take().ok_or("patcher stdout unavailable")?;
    let mut hooks: Option<u32> = None;
    let mut entries: Option<u32> = None;
    let mut fatal: Option<String> = None;
    for line in BufReader::new(stdout).lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("BEGIN ") {
            hooks = rest.trim().parse::<u32>().ok();
        } else if let Some(rest) = line.strip_prefix("STEP ") {
            // STEP <i> <hooks> <owner>.<method> <label...>
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() >= 4 {
                if let (Ok(i), Ok(n)) = (parts[0].parse::<u32>(), parts[1].parse::<u32>()) {
                    on_step(i, n, &parts[3..].join(" "));
                }
            }
        } else if let Some(rest) = line.strip_prefix("DONE entries=") {
            entries = rest.trim().parse::<u32>().ok();
        } else if let Some(rest) = line.strip_prefix("FATAL ") {
            fatal = Some(rest.trim().to_string());
        }
    }

    let status = child
        .wait()
        .map_err(|e| format!("Patcher wait failed: {}", e))?;
    let err_text = err_thread.join().unwrap_or_default();

    if !status.success() {
        let _ = fs::remove_file(out_tmp);
        let msg = fatal
            .or_else(|| {
                err_text
                    .lines()
                    .map(|l| l.trim())
                    .find(|l| !l.is_empty())
                    .map(|l| l.trim_start_matches("Exception in thread \"main\" ").to_string())
            })
            .unwrap_or_else(|| format!("Patcher exited with {}", status));
        return Err(msg);
    }
    if !out_tmp.is_file() {
        return Err("Patcher finished without writing a jar".to_string());
    }
    Ok((hooks.unwrap_or(0), entries.unwrap_or(0)))
}
