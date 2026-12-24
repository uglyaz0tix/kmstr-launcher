use sha1::{Digest, Sha1};
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub fn agent() -> ureq::Agent {
    // ureq 2 never picks native-tls up on its own: it has to be handed in.
    // On Windows this is schannel, so there is no OpenSSL to ship or build.
    let tls = native_tls::TlsConnector::new().expect("system TLS connector");
    ureq::AgentBuilder::new()
        .tls_connector(std::sync::Arc::new(tls))
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(60))
        .timeout_write(Duration::from_secs(30))
        .user_agent("kmstr-launcher/0.1")
        .build()
}

pub fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

pub fn sha1_hex(bytes: &[u8]) -> String {
    let mut h = Sha1::new();
    h.update(bytes);
    hex(&h.finalize())
}

pub fn sha1_file(path: &Path) -> Result<String, String> {
    let mut f = File::open(path).map_err(|e| format!("{}: {}", path.display(), e))?;
    let mut h = Sha1::new();
    let mut buf = vec![0u8; 128 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("{}: {}", path.display(), e))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

fn host_of(url: &str) -> String {
    url.split('/').nth(2).unwrap_or(url).to_string()
}

fn file_name(url: &str) -> String {
    url.rsplit('/').next().unwrap_or(url).to_string()
}

fn is_fatal_status(e: &ureq::Error) -> bool {
    matches!(e, ureq::Error::Status(code, _) if *code >= 400 && *code < 500)
}

fn describe(e: &ureq::Error, url: &str) -> String {
    match e {
        ureq::Error::Status(code, _) => format!("HTTP {} from {}", code, host_of(url)),
        ureq::Error::Transport(t) => format!("{} ({})", t.kind(), host_of(url)),
    }
}

/// Small text fetch (manifest, version json) with two retries.
pub fn get_text(agent: &ureq::Agent, url: &str) -> Result<String, String> {
    let mut last = String::new();
    for attempt in 0..3 {
        match agent.get(url).set("Accept-Encoding", "identity").call() {
            Ok(resp) => match resp.into_string() {
                Ok(s) => return Ok(s),
                Err(e) => last = format!("read failed ({})", e),
            },
            Err(e) => {
                let fatal = is_fatal_status(&e);
                last = describe(&e, url);
                if fatal {
                    break;
                }
            }
        }
        if attempt < 2 {
            std::thread::sleep(Duration::from_millis(450 * (attempt as u64 + 1)));
        }
    }
    Err(format!("Could not fetch {}: {}", host_of(url), last))
}

pub struct Fetched {
    pub bytes: u64,
    pub sha1: String,
}

fn part_path(dest: &Path) -> PathBuf {
    let name = dest
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "download".to_string());
    dest.with_file_name(format!("{}.part", name))
}

/// Streams a URL into `dest` (via a .part file), hashing while it writes.
/// Transient failures are retried twice; HTTP 4xx fails at once.
pub fn download<F: FnMut(u64, Option<u64>)>(
    agent: &ureq::Agent,
    url: &str,
    dest: &Path,
    on_progress: &mut F,
) -> Result<Fetched, String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {}", parent.display(), e))?;
    }
    let part = part_path(dest);
    let mut last_err = String::new();

    for attempt in 0..3 {
        let resp = match agent.get(url).set("Accept-Encoding", "identity").call() {
            Ok(r) => r,
            Err(e) => {
                let fatal = is_fatal_status(&e);
                last_err = describe(&e, url);
                if !fatal && attempt < 2 {
                    std::thread::sleep(Duration::from_millis(500 * (attempt as u64 + 1)));
                    continue;
                }
                break;
            }
        };

        let total = resp
            .header("Content-Length")
            .and_then(|s| s.parse::<u64>().ok());
        let mut reader = resp.into_reader();
        let file = match File::create(&part) {
            Ok(f) => f,
            Err(e) => {
                last_err = format!("{}: {}", part.display(), e);
                break;
            }
        };
        let mut writer = BufWriter::with_capacity(128 * 1024, file);
        let mut hasher = Sha1::new();
        let mut buf = vec![0u8; 64 * 1024];
        let mut done: u64 = 0;

        let body: Result<(), String> = (|| {
            loop {
                let n = reader
                    .read(&mut buf)
                    .map_err(|e| format!("connection lost at {} bytes ({})", done, e))?;
                if n == 0 {
                    break;
                }
                writer
                    .write_all(&buf[..n])
                    .map_err(|e| format!("{}: {}", part.display(), e))?;
                hasher.update(&buf[..n]);
                done += n as u64;
                on_progress(done, total);
            }
            writer
                .flush()
                .map_err(|e| format!("{}: {}", part.display(), e))?;
            Ok(())
        })();
        drop(writer);

        match body {
            Ok(()) => {
                if let Some(t) = total {
                    if t != done {
                        let _ = fs::remove_file(&part);
                        last_err = format!("incomplete transfer ({} of {} bytes)", done, t);
                        if attempt < 2 {
                            continue;
                        }
                        break;
                    }
                }
                if let Err(e) = fs::rename(&part, dest) {
                    let _ = fs::remove_file(&part);
                    last_err = format!("{}: {}", dest.display(), e);
                    break;
                }
                return Ok(Fetched {
                    bytes: done,
                    sha1: hex(&hasher.finalize()),
                });
            }
            Err(msg) => {
                let _ = fs::remove_file(&part);
                last_err = msg;
                if attempt < 2 {
                    std::thread::sleep(Duration::from_millis(500 * (attempt as u64 + 1)));
                    continue;
                }
                break;
            }
        }
    }

    let _ = fs::remove_file(&part);
    Err(format!(
        "Could not download {}: {}",
        file_name(url),
        last_err
    ))
}
