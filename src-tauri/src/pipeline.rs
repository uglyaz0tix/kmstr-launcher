//! The autopatch pipeline: runtime -> manifest -> client jar -> patch ->
//! libraries -> natives -> assets. The patcher is kicked off from inside the
//! client-jar step the moment the download lands, with nothing in between.

use crate::config::Config;
use crate::mojang::{self, Artifact};
use crate::net;
use crate::patch::{self, Stamp};
use crate::state::{
    set_activity, set_step, Shared, STEP_ASSETS, STEP_CLIENT, STEP_LIBRARIES, STEP_MANIFEST,
    STEP_NATIVES, STEP_PATCH, STEP_RUNTIME,
};
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

/// Kicks off a pipeline run on a worker thread. When a run is already going
/// it is flagged to start over with the new settings once it settles.
pub fn start(shared: &Shared) {
    let mut g = shared.lock();
    if g.pipeline_running {
        g.restart_requested = true;
        return;
    }
    g.pipeline_running = true;
    g.error = None;
    g.reset_steps();
    g.activity = "Checking Java runtime".to_string();
    g.log("setup started");
    shared.publish(&mut g, true);
    drop(g);
    let sh = shared.clone();
    std::thread::spawn(move || worker(sh));
}

fn worker(shared: Shared) {
    loop {
        let result = run(&shared);
        let mut g = shared.lock();
        if let Err(e) = result {
            for s in g.steps.iter_mut() {
                if s.status == "active" {
                    s.status = "error";
                }
            }
            g.log(format!("error: {}", e));
            g.error = Some(e);
            g.activity = "Setup stopped".to_string();
        } else {
            g.error = None;
            g.activity = "Ready when you are".to_string();
            g.log("setup complete");
        }
        if g.restart_requested {
            g.restart_requested = false;
            g.error = None;
            g.reset_steps();
            g.activity = "Checking Java runtime".to_string();
            g.log("setup restarted with new settings");
            shared.publish(&mut g, true);
            continue;
        }
        g.pipeline_running = false;
        shared.publish(&mut g, true);
        break;
    }
}

fn mb(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / (1024.0 * 1024.0))
}

fn file_matches(path: &Path, sha1: &str, size: u64) -> bool {
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(_) => return false,
    };
    if !meta.is_file() {
        return false;
    }
    if size > 0 && meta.len() != size {
        return false;
    }
    if sha1.is_empty() {
        return true;
    }
    net::sha1_file(path)
        .map(|h| h.eq_ignore_ascii_case(sha1))
        .unwrap_or(false)
}

fn run(shared: &Shared) -> Result<(), String> {
    let started = Instant::now();
    let cfg: Config = shared.lock().config.clone();
    let paths = {
        let g = shared.lock();
        shared.paths(&g)
    };

    // ------------------------------------------------------------- runtime
    set_step(shared, STEP_RUNTIME, "active", "searching", None, true);
    let java = crate::java::find_java(&cfg.java_path).ok_or(
        "No Java 17+ runtime found. Install a JDK 17 or set the Java path in Settings.",
    )?;
    let jv = crate::state::JavaView::from(&java);
    set_step(shared, STEP_RUNTIME, "done", format!("{} {}", jv.vendor, jv.version), None, true);
    shared.update(true, |g| {
        g.java = Some(jv.clone());
        g.log(format!("java: {} ({})", jv.version, jv.path));
    });
    set_activity(shared, "Reading version manifest", true);

    // ------------------------------------------------------------ manifest
    set_step(shared, STEP_MANIFEST, "active", "Mojang", None, true);
    let agent = net::agent();
    let (vj, from_cache) = mojang::fetch_version_json(&agent, &paths.version_json)?;
    let client = mojang::client_artifact(&vj)?;
    let index = mojang::asset_index(&vj)?;
    let libs = mojang::resolve_libraries(&vj);
    set_step(
        shared,
        STEP_MANIFEST,
        "done",
        if from_cache { "1.20.1 · cached".to_string() } else { "1.20.1".to_string() },
        None,
        true,
    );
    if from_cache {
        shared.update(true, |g| g.log("manifest offline, using cached version json"));
    }
    fs::create_dir_all(&paths.version_dir).map_err(|e| format!("{}: {}", paths.version_dir.display(), e))?;

    // ---------------------------------------------------------- client jar
    let client_url = client.url.clone();
    let client_sha = client.sha1.clone();
    let client_size = client.size;
    set_step(shared, STEP_CLIENT, "active", "checking", None, true);
    shared.update(true, |g| g.log(format!("client jar: {}", client.url)));
    if file_matches(&paths.vanilla_jar, &client_sha, client_size) {
        let size = fs::metadata(&paths.vanilla_jar).map(|m| m.len()).unwrap_or(client_size);
        set_step(shared, STEP_CLIENT, "done", format!("{} MB · cached", mb(size)), None, true);
        set_activity(shared, "Vanilla jar ready, starting autopatch", true);
    } else {
        let _ = fs::remove_file(&paths.vanilla_jar);
        set_activity(shared, "Downloading vanilla 1.20.1 jar", true);
        let dest = paths.vanilla_jar.clone();
        let fetched = net::download(&agent, &client_url, &dest, &mut |done, total| {
            let p = total.filter(|t| *t > 0).map(|t| done as f64 / t as f64);
            let detail = match total {
                Some(t) if t > 0 => format!("{} / {} MB", mb(done), mb(t)),
                _ => format!("{} MB", mb(done)),
            };
            set_step(shared, STEP_CLIENT, "active", detail, p, false);
        })?;
        if !client_sha.is_empty() && !fetched.sha1.eq_ignore_ascii_case(&client_sha) {
            let _ = fs::remove_file(&paths.vanilla_jar);
            return Err("Client jar failed SHA-1 verification. It will be downloaded again.".to_string());
        }
        set_step(shared, STEP_CLIENT, "done", format!("{} MB · verified", mb(fetched.bytes)), None, true);
        set_activity(shared, "Vanilla jar ready, starting autopatch", true);
    }

    // ---------------------------------------------------------- autopatch
    // Runs right here, immediately after the jar exists on disk.
    set_step(shared, STEP_PATCH, "active", "checking", None, true);
    // Auto-update: pull the newest patcher/payload from the latest GitHub
    // release. Failures (offline, 404, rate limit) never stop setup: the
    // previously downloaded, client-checkout or embedded copies are used.
    if crate::update::enabled() {
        set_activity(shared, "Checking for client updates", true);
        let log = |line: String| {
            shared.update(true, |g| g.log(line));
        };
        match crate::update::refresh(&paths.tools, &log) {
            Ok(Some(msg)) => log(msg),
            Ok(None) => {}
            Err(e) => log(format!("update check skipped: {}", e)),
        }
    }
    // Payload priority: GitHub update > client checkout work\kmstr-official.jar
    // > embedded vendor copy; see patch::ensure_tools.
    let tools = patch::ensure_tools(&paths.tools, &paths.client)?;
    let patcher = tools.patcher;
    let payload = tools.payload;
    let payload_sha = net::sha1_file(&payload).map_err(|e| format!("payload: {}", e))?;
    let patcher_sha = net::sha1_file(&patcher).map_err(|e| format!("patcher: {}", e))?;
    let short_sha = &payload_sha[..12.min(payload_sha.len())];
    let payload_note = if tools.payload_from_github {
        let tag = crate::update::read_state(&paths.tools)
            .map(|s| s.tag)
            .unwrap_or_default();
        format!("payload: GitHub update {} ({})", tag, short_sha)
    } else if tools.payload_from_client {
        format!(
            "payload: client build {} ({})",
            paths.client.join("work").join("kmstr-official.jar").display(),
            short_sha
        )
    } else {
        format!(
            "payload: embedded vendor copy ({}) - no client build found in {}",
            short_sha,
            paths.client.display()
        )
    };
    shared.update(true, |g| g.log(payload_note));
    if patch::is_patched_valid(&paths.patched_jar, &paths.stamp, &client_sha, &payload_sha, &patcher_sha) {
        let stamp = patch::read_stamp(&paths.stamp).unwrap_or_default();
        shared.update(true, |g| {
            g.hooks = crate::state::HookView {
                done: stamp.hooks,
                total: stamp.hooks,
                label: String::new(),
            };
            g.log(format!("patched jar up to date: {} hooks", stamp.hooks));
        });
        set_step(shared, STEP_PATCH, "done", format!("{} hooks · up to date", stamp.hooks), None, true);
    } else {
        shared.update(true, |g| {
            g.hooks = crate::state::HookView {
                done: 0,
                total: 0,
                label: "starting".to_string(),
            };
        });
        set_step(shared, STEP_PATCH, "active", "starting", Some(0.0), true);
        set_activity(shared, "Autopatch: starting", true);
        let out_tmp = paths.version_dir.join("client.kmstr.jar.tmp");
        let started_ts = Instant::now();
        let (hooks, entries) = patch::run_patcher(
            &java.path,
            &patcher,
            &payload,
            &paths.vanilla_jar,
            &out_tmp,
            &mut |i, n, label| {
                shared.update(true, |g| {
                    g.hooks = crate::state::HookView {
                        done: i,
                        total: n,
                        label: label.to_string(),
                    };
                    g.activity = format!("Autopatch: {}", label);
                    if i == 1 || i == n {
                        g.log(format!("autopatch {}/{} {}", i, n, label));
                    }
                });
                set_step(shared, STEP_PATCH, "active", format!("{} / {}", i, n), Some(i as f64 / n.max(1) as f64), true);
            },
        )?;
        if paths.patched_jar.exists() {
            fs::remove_file(&paths.patched_jar)
                .map_err(|e| format!("{}: {}", paths.patched_jar.display(), e))?;
        }
        fs::rename(&out_tmp, &paths.patched_jar).map_err(|e| {
            let _ = fs::remove_file(&out_tmp);
            format!("Could not move the patched jar into place: {}", e)
        })?;
        patch::write_stamp(
            &paths.stamp,
            &Stamp {
                vanilla_sha1: client_sha.clone(),
                payload_sha1: payload_sha.clone(),
                patcher_sha1: patcher_sha.clone(),
                hooks,
                entries,
            },
        )?;
        let secs = started_ts.elapsed().as_secs_f64();
        shared.update(true, |g| {
            g.log(format!("autopatch finished: {} hooks, {} entries in {:.1}s", hooks, entries, secs));
        });
        set_step(shared, STEP_PATCH, "done", format!("{} hooks · {:.1}s", hooks, secs), None, true);
    }

    // ---------------------------------------------------------- libraries
    set_step(shared, STEP_LIBRARIES, "active", "checking", None, true);
    set_activity(shared, "Checking libraries", true);
    ensure_artifacts(shared, STEP_LIBRARIES, &paths.libraries, &libs.jars, "jars")?;
    set_step(shared, STEP_LIBRARIES, "done", format!("{} jars", libs.jars.len()), None, true);

    // ------------------------------------------------------------ natives
    set_step(shared, STEP_NATIVES, "active", "checking", None, true);
    set_activity(shared, "Checking natives", true);
    ensure_artifacts(shared, STEP_NATIVES, &paths.libraries, &libs.natives, "natives")?;
    set_step(shared, STEP_NATIVES, "active", "extracting", None, true);
    fs::create_dir_all(&paths.natives).map_err(|e| format!("{}: {}", paths.natives.display(), e))?;
    let mut dlls = 0usize;
    for art in &libs.natives {
        let jar_path = paths.libraries.join(mojang::rel_path(&art.path));
        let file = File::open(&jar_path).map_err(|e| format!("{}: {}", jar_path.display(), e))?;
        let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("{}: {}", jar_path.display(), e))?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| format!("{}: {}", jar_path.display(), e))?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().to_string();
            let lower = name.to_ascii_lowercase();
            // .dll on Windows, .so on Linux, .dylib on macOS
            if !(lower.ends_with(".dll") || lower.ends_with(".so") || lower.ends_with(".dylib")) {
                continue;
            }
            let base = name.rsplit('/').next().unwrap_or("").to_string();
            if base.is_empty() {
                continue;
            }
            let mut buf = Vec::with_capacity(entry.size() as usize);
            entry.read_to_end(&mut buf).map_err(|e| format!("{}: {}", jar_path.display(), e))?;
            let target = paths.natives.join(&base);
            if fs::read(&target).map(|old| old == buf).unwrap_or(false) {
                continue;
            }
            let tmp = paths.natives.join(format!("{}.tmp", base));
            fs::write(&tmp, &buf).map_err(|e| format!("{}: {}", tmp.display(), e))?;
            fs::rename(&tmp, &target).map_err(|e| format!("{}: {}", target.display(), e))?;
            dlls += 1;
        }
    }
    let is_native = |p: &std::path::Path| {
        p.extension()
            .map(|x| {
                let x = x.to_string_lossy().to_ascii_lowercase();
                x == "dll" || x == "so" || x == "dylib"
            })
            .unwrap_or(false)
    };
    let dll_total = fs::read_dir(&paths.natives)
        .map(|rd| rd.flatten().filter(|e| is_native(&e.path())).count())
        .unwrap_or(dlls);
    shared.update(true, |g| g.log(format!("natives ready: {} native files ({} refreshed)", dll_total, dlls)));
    set_step(shared, STEP_NATIVES, "done", format!("{} natives", dll_total), None, true);

    // ------------------------------------------------------------- assets
    set_step(shared, STEP_ASSETS, "active", "index", None, true);
    set_activity(shared, "Checking assets", true);
    let index_path = paths.assets.join("indexes").join(format!("{}.json", index.id));
    if !file_matches(&index_path, &index.sha1, 0) {
        let _ = fs::remove_file(&index_path);
        let fetched = net::download(&agent, &index.url, &index_path, &mut |_, _| {})?;
        if !index.sha1.is_empty() && !fetched.sha1.eq_ignore_ascii_case(&index.sha1) {
            let _ = fs::remove_file(&index_path);
            return Err("Asset index failed SHA-1 verification.".to_string());
        }
    }
    let index_text = fs::read_to_string(&index_path).map_err(|e| format!("{}: {}", index_path.display(), e))?;
    let objects = mojang::asset_objects(&index_text)?;
    let total = objects.len();
    let mut missing: Vec<(String, u64)> = Vec::new();
    for (hash, size) in objects {
        let obj = paths.assets.join("objects").join(&hash[..2]).join(&hash);
        if fs::metadata(&obj).map(|m| m.len() == size).unwrap_or(false) {
            continue;
        }
        missing.push((hash, size));
    }
    if missing.is_empty() {
        set_step(shared, STEP_ASSETS, "done", format!("{} files · cached", total), None, true);
        shared.update(true, |g| g.log(format!("assets: {} objects already present", total)));
    } else {
        let total_bytes: u64 = missing.iter().map(|(_, s)| *s).sum();
        shared.update(true, |g| {
            g.log(format!(
                "assets: {} of {} objects missing ({} MB) - downloading",
                missing.len(),
                total,
                mb(total_bytes)
            ))
        });
        set_activity(shared, "Downloading assets", true);
        download_assets(shared, &paths.assets, &missing, total_bytes)?;
        set_step(shared, STEP_ASSETS, "done", format!("{} files", total), None, true);
    }

    let secs = started.elapsed().as_secs_f64();
    shared.update(true, |g| {
        g.log(format!("pipeline finished in {:.1}s", secs));
    });
    Ok(())
}

/// Makes sure every artifact jar exists under `lib_dir`, verified against its
/// SHA-1 when the manifest provides one. Emits progress for the given step.
/// Missing files are fetched by up to four workers at once (each with its own
/// HTTP agent), so a first-time setup does not walk 40 jars one by one.
fn ensure_artifacts(
    shared: &Shared,
    step_id: &str,
    lib_dir: &Path,
    arts: &[Artifact],
    noun: &str,
) -> Result<(), String> {
    let total = arts.len();
    let mut to_fetch: Vec<&Artifact> = Vec::new();
    for art in arts.iter() {
        let dest = lib_dir.join(mojang::rel_path(&art.path));
        let present = if art.sha1.is_empty() {
            fs::metadata(&dest).map(|m| m.is_file()).unwrap_or(false)
        } else {
            file_matches(&dest, &art.sha1, art.size)
        };
        if !present {
            let _ = fs::remove_file(&dest);
            to_fetch.push(art);
        }
    }
    if to_fetch.is_empty() {
        return Ok(());
    }
    let fetch_count = to_fetch.len();
    shared.update(true, |g| {
        g.log(format!("{}: fetching {} of {} {}", step_id, fetch_count, total, noun));
    });
    let next = AtomicUsize::new(0);
    let failed = Mutex::new(None::<String>);
    let stop = AtomicBool::new(false);
    let workers = fetch_count.min(4).max(1);
    let to_fetch = &to_fetch;
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                let agent = net::agent();
                loop {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let k = next.fetch_add(1, Ordering::Relaxed);
                    if k >= fetch_count {
                        break;
                    }
                    let art = to_fetch[k];
                    let dest = lib_dir.join(mojang::rel_path(&art.path));
                    let detail = format!("{} / {} {}", k + 1, fetch_count, noun);
                    set_step(shared, step_id, "active", detail.clone(), Some((k as f64) / fetch_count as f64), false);
                    let fetched = net::download(&agent, &art.url, &dest, &mut |done, tot| {
                        let p = if tot.filter(|t| *t > 0).is_some() {
                            (k as f64 + (done as f64 / tot.unwrap_or(1) as f64).min(1.0)) / fetch_count as f64
                        } else {
                            (k as f64 + 0.5) / fetch_count as f64
                        };
                        set_step(shared, step_id, "active", detail.clone(), Some(p), false);
                    });
                    match fetched {
                        Ok(f) => {
                            if !art.sha1.is_empty() && !f.sha1.eq_ignore_ascii_case(&art.sha1) {
                                let _ = fs::remove_file(&dest);
                                *failed.lock().unwrap() = Some(format!(
                                    "{} failed SHA-1 verification ({}).",
                                    art.id, art.path
                                ));
                                stop.store(true, Ordering::Relaxed);
                                break;
                            }
                            set_step(shared, step_id, "active", detail, Some((k as f64 + 1.0) / fetch_count as f64), false);
                        }
                        Err(e) => {
                            *failed.lock().unwrap() = Some(e);
                            stop.store(true, Ordering::Relaxed);
                            break;
                        }
                    }
                }
            });
        }
    });
    if let Some(e) = failed.lock().unwrap().take() {
        return Err(e);
    }
    set_activity(shared, "Verifying files", false);
    Ok(())
}

/// Parallel asset download: the objects are content addressed, so the SHA-1
/// computed while streaming doubles as the integrity check.
fn download_assets(
    shared: &Shared,
    assets_dir: &Path,
    missing: &[(String, u64)],
    total_bytes: u64,
) -> Result<(), String> {
    let objects_root = assets_dir.join("objects");
    let next = AtomicUsize::new(0);
    let bytes = AtomicU64::new(0);
    let failed = Mutex::new(None::<String>);
    let stop = AtomicBool::new(false);
    let workers = missing.len().min(6).max(1);
    let started = Instant::now();
    let last_pub_ms = AtomicU64::new(0);

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                let agent = net::agent();
                loop {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= missing.len() {
                        break;
                    }
                    let (hash, _size) = &missing[i];
                    let url = format!("{}{}/{}", mojang::RESOURCES_URL, &hash[..2], hash);
                    let dest = objects_root.join(&hash[..2]).join(hash);
                    let mut prev = 0u64;
                    let res = net::download(&agent, &url, &dest, &mut |done, _| {
                        let delta = if done >= prev { done - prev } else { done };
                        prev = done;
                        bytes.fetch_add(delta, Ordering::Relaxed);
                        let ms = started.elapsed().as_millis() as u64;
                        let last = last_pub_ms.load(Ordering::Relaxed);
                        if ms >= last + 110
                            && last_pub_ms
                                .compare_exchange(last, ms, Ordering::Relaxed, Ordering::Relaxed)
                                .is_ok()
                        {
                            let got = bytes.load(Ordering::Relaxed).min(total_bytes) as f64;
                            let p = if total_bytes > 0 { got / total_bytes as f64 } else { 0.0 };
                            let detail = format!("{} / {} MB", mb(got as u64), mb(total_bytes));
                            set_step(shared, STEP_ASSETS, "active", detail, Some(p), false);
                        }
                    });
                    match res {
                        Ok(f) => {
                            if !f.sha1.eq_ignore_ascii_case(hash) {
                                let _ = fs::remove_file(&dest);
                                *failed.lock().unwrap() = Some(format!(
                                    "Asset {} failed verification. Check your connection and re-run setup.",
                                    hash
                                ));
                                stop.store(true, Ordering::Relaxed);
                                break;
                            }
                        }
                        Err(e) => {
                            *failed.lock().unwrap() = Some(e);
                            stop.store(true, Ordering::Relaxed);
                            break;
                        }
                    }
                }
            });
        }
    });

    if let Some(e) = failed.lock().unwrap().take() {
        return Err(e);
    }
    shared.update(true, |g| g.log(format!("assets: downloaded {} objects", missing.len())));
    Ok(())
}
