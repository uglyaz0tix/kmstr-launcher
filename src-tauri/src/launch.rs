//! Launching the patched client: classpath, JVM flags and the offline profile.

use crate::config::{GAME_VERSION, Paths};
use crate::mojang;
use crate::patch;
use crate::state::{set_activity, Shared};
use md5::{Digest, Md5};
use serde_json::Value;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// Offline-mode UUID: version 3 (MD5) UUID of "OfflinePlayer:<name>".
pub fn offline_uuid(name: &str) -> String {
    let mut h = Md5::new();
    h.update(format!("OfflinePlayer:{}", name).as_bytes());
    let mut b = h.finalize();
    b[6] = (b[6] & 0x0f) | 0x30;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex = crate::net::hex(&b);
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// CEF runtime jars, in lookup order: CEF ships newer gson/commons than the
/// launcher does, so its jars must come first on the classpath.
const CEF_JARS: [&str; 6] = [
    "jcef-api.jar",
    "jcefmaven-132.jar",
    "commons-compress-1.27.1.jar",
    "commons-io-2.18.0.jar",
    "gson-2.11.0.jar",
    "jcef-natives-windows-amd64.jar",
];

fn jvm_flags(xms_mb: u32, xmx_mb: u32) -> Vec<String> {
    let mut f: Vec<String> = Vec::with_capacity(28);
    for s in [
        format!("-Xms{}m", xms_mb),
        format!("-Xmx{}m", xmx_mb),
    ] {
        f.push(s);
    }
    for s in [
        "-XX:+UseG1GC",
        "-XX:+ParallelRefProcEnabled",
        "-XX:MaxGCPauseMillis=50",
        "-XX:+UnlockExperimentalVMOptions",
        "-XX:G1NewSizePercent=20",
        "-XX:G1MaxNewSizePercent=40",
        "-XX:G1HeapRegionSize=8M",
        "-XX:G1ReservePercent=20",
        "-XX:G1HeapWastePercent=5",
        "-XX:G1MixedGCCountTarget=4",
        "-XX:InitiatingHeapOccupancyPercent=15",
        "-XX:G1MixedGCLiveThresholdPercent=90",
        "-XX:G1RSetUpdatingPauseTimePercent=5",
        "-XX:SurvivorRatio=32",
        "-XX:MaxTenuringThreshold=1",
        "-XX:+PerfDisableSharedMem",
        "-XX:+DisableExplicitGC",
        "-Dfile.encoding=UTF-8",
        "-Dminecraft.launcher.brand=kamasutra",
        "-Dminecraft.launcher.version=0.1",
        "-Dlog4j2.formatMsgNoLookups=true",
    ] {
        f.push(s.to_string());
    }
    f
}

struct LaunchPlan {
    java: PathBuf,
    classpath: Vec<PathBuf>,
    main_class: String,
    asset_index: String,
}

fn plan(cfg: &crate::config::Config, paths: &Paths, java_path: &str) -> Result<LaunchPlan, String> {
    let java = PathBuf::from(java_path);
    if !java.is_file() {
        return Err("Java runtime not found. Run setup again from Settings.".to_string());
    }
    let raw = fs::read_to_string(&paths.version_json)
        .map_err(|_| "Version manifest is missing. Run Verify files first.".to_string())?;
    let vj: Value = serde_json::from_str(&raw).map_err(|e| format!("Bad version json: {}", e))?;
    let main_class = mojang::main_class(&vj);
    let index = mojang::asset_index(&vj)?;
    let libs = mojang::resolve_libraries(&vj);

    if !paths.patched_jar.is_file() {
        return Err("Patched client jar is missing. Run Verify files first.".to_string());
    }
    let mut classpath: Vec<PathBuf> = Vec::with_capacity(CEF_JARS.len() + libs.jars.len() + 1);
    for name in CEF_JARS {
        let p = paths.cef_dir.join(name);
        if !p.is_file() {
            return Err(format!(
                "CEF runtime jar is missing: {}. Check the client folder in Settings.",
                name
            ));
        }
        classpath.push(p);
    }
    classpath.push(paths.patched_jar.clone());
    for art in libs.jars.iter() {
        let p = paths.libraries.join(mojang::rel_path(&art.path));
        if !p.is_file() {
            return Err(format!(
                "Library {} is missing. Run Verify files first.",
                art.path
            ));
        }
        classpath.push(p);
    }
    if !paths.natives.join("lwjgl.dll").is_file() {
        return Err("Natives are missing. Run Verify files first.".to_string());
    }
    let _ = cfg;
    Ok(LaunchPlan {
        java,
        classpath,
        main_class,
        asset_index: index.id,
    })
}

fn spawn_game(shared: &Shared) -> Result<Child, String> {
    let (cfg, java_path, paths) = {
        let g = shared.lock();
        let p = shared.paths(&g);
        let j = g.java.as_ref().map(|j| j.path.clone()).unwrap_or_default();
        (g.config.clone(), j, p)
    };
    let plan = plan(&cfg, &paths, &java_path)?;
    fs::create_dir_all(&paths.game).map_err(|e| format!("{}: {}", paths.game.display(), e))?;
    // The account is chosen inside the client (its main menu writes the active
    // account to kmstr\accounts.txt). The launcher seeds the session with that
    // active account: name, UUID and, for ely.by, the refreshed access token +
    // the authlib-injector javaagent that points authlib at ely.by.
    let mut account = active_account(&paths.game);
    let profile = match &account {
        Some(a) => a.name.clone(),
        None => fallback_profile(&cfg.username),
    };
    let mut token = "0".to_string();
    let uuid = match account.as_mut() {
        Some(a) if a.kind == "ely" => {
            if !a.token.is_empty() {
                token = a.token.clone();
            }
            if is_uuid(&a.uuid) {
                a.uuid.clone()
            } else {
                offline_uuid(&profile)
            }
        }
        Some(a) if is_uuid(&a.uuid) => a.uuid.clone(),
        _ => offline_uuid(&profile),
    };
    let cp = std::env::join_paths(&plan.classpath)
        .map_err(|e| format!("Invalid classpath entry: {}", e))?;

    let mut cmd = Command::new(&plan.java);
    cmd.args(jvm_flags(cfg.xms_mb, cfg.xmx_mb));
    if let Some(a) = &account {
        if a.kind == "ely" {
            let agent = crate::authlib::agent_path(&paths);
            if !crate::authlib::is_valid(&agent) {
                // missing or broken: grab the newest authlib-injector right now
                let log = |line: String| {
                    shared.update(true, |g| g.log(line));
                };
                crate::authlib::ensure(&paths, &log).map_err(|e| {
                    format!("Could not download the ely.by patch (authlib-injector): {}", e)
                })?;
            }
            // authlib-injector maps authlib's Mojang endpoints to ely.by
            cmd.arg(format!("-javaagent:{}={}", agent.display(), "ely.by"));
        }
    }
    cmd.arg("-cp").arg(cp);
    cmd.arg(format!("-Djava.library.path={}", paths.natives.display()));
    cmd.arg(format!("-Dorg.lwjgl.librarypath={}", paths.natives.display()));
    cmd.arg(&plan.main_class);
    cmd.arg("--username").arg(&profile);
    cmd.arg("--version").arg(GAME_VERSION);
    cmd.arg("--gameDir").arg(&paths.game);
    cmd.arg("--assetsDir").arg(&paths.assets);
    cmd.arg("--assetIndex").arg(&plan.asset_index);
    cmd.arg("--uuid").arg(&uuid);
    cmd.arg("--accessToken").arg(&token);
    cmd.arg("--userType").arg("legacy");
    cmd.arg("--versionType").arg("release");
    cmd.arg("--width").arg(cfg.width.to_string());
    cmd.arg("--height").arg(cfg.height.to_string());
    cmd.current_dir(&paths.game);
    cmd.stdin(Stdio::null());
    // The game's own stdout/stderr goes to <gameDir>\logs\launcher-game.log so
    // a crash before the game logger starts still leaves a trace.
    let log_file = paths
        .game
        .join("logs")
        .join("launcher-game.log");
    let out = fs::create_dir_all(paths.game.join("logs"))
        .ok()
        .and_then(|_| File::create(&log_file).ok());
    match out {
        Some(f) => {
            let f2 = f.try_clone().ok();
            cmd.stdout(Stdio::from(f));
            match f2 {
                Some(f2) => cmd.stderr(Stdio::from(f2)),
                None => cmd.stderr(Stdio::null()),
            };
        }
        None => {
            cmd.stdout(Stdio::null()).stderr(Stdio::null());
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.spawn().map_err(|e| format!("Could not start Java: {}", e))
}

/// Active account from `<gameDir>/kmstr/accounts.txt`.
///
/// Format: `active=<id>` and
/// `account=<id>\t<name>\t<type>\t<uuid>[\t<accessToken>\t<clientToken>]`
/// (`type` is `offline`, `microsoft`, `mojang` or `ely`; the last two columns
/// exist only for ely.by accounts).
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveAccount {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub uuid: String,
    pub token: String,
    pub client_token: String,
}

pub fn parse_accounts(text: &str) -> Option<ActiveAccount> {
    let mut active: Option<&str> = None;
    for line in text.lines() {
        if let Some(v) = line.trim().strip_prefix("active=") {
            active = Some(v.trim());
        }
    }
    let active = active?;
    if active.is_empty() {
        return None;
    }
    for line in text.lines() {
        if let Some(rest) = line.trim().strip_prefix("account=") {
            let cols: Vec<&str> = rest.split('\t').map(|c| c.trim()).collect();
            if cols.len() < 4 || cols[0] != active || cols[1].is_empty() {
                continue;
            }
            return Some(ActiveAccount {
                id: cols[0].to_string(),
                name: cols[1].to_string(),
                kind: cols[2].to_string(),
                uuid: cols[3].to_string(),
                token: cols.get(4).copied().unwrap_or("").to_string(),
                client_token: cols.get(5).copied().unwrap_or("").to_string(),
            });
        }
    }
    None
}

fn active_account(game_dir: &Path) -> Option<ActiveAccount> {
    let text = fs::read_to_string(game_dir.join("kmstr").join("accounts.txt")).ok()?;
    parse_accounts(&text)
}

/// Type of the active account in `accounts.txt` (`offline`, `ely`, ...), if any.
pub fn active_kind(game_dir: &Path) -> Option<String> {
    active_account(game_dir).map(|a| a.kind)
}

fn fallback_profile(username: &str) -> String {
    let name = username.trim();
    if name.is_empty() {
        "Player".to_string()
    } else {
        name.to_string()
    }
}

fn is_uuid(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 36 {
        return false;
    }
    b.iter().enumerate().all(|(i, c)| match i {
        8 | 13 | 18 | 23 => *c == b'-',
        _ => c.is_ascii_hexdigit(),
    })
}

/// Profile the client will actually play as: the active account from
/// `<gameDir>/kmstr/accounts.txt`, or the legacy fallback name when the
/// client has not created its account store yet.
pub fn profile_name(fallback_username: &str, game_dir: &Path) -> String {
    active_account(game_dir)
        .map(|a| a.name)
        .unwrap_or_else(|| fallback_profile(fallback_username))
}

/// Starts the game and tracks its process. Only valid when the pipeline is
/// idle, successful and no game is running. If the client checkout was rebuilt
/// since the last patch, the setup pipeline is started instead and the new
/// payload is applied automatically (the patched jar signature is checked
/// against the current work\kmstr-official.jar).
pub fn play(shared: &Shared) -> Result<(), String> {
    let stale = {
        let g = shared.lock();
        if g.pipeline_running || g.launching || g.game_pid.is_some() || g.error.is_some() {
            return Err("Setup is not finished yet.".to_string());
        }
        let paths = shared.paths(&g);
        match (patch::client_payload_sha1(&paths.client), patch::read_stamp(&paths.stamp)) {
            (Some(sha), Some(stamp)) => !sha.eq_ignore_ascii_case(&stamp.payload_sha1),
            (Some(_), None) => true,
            _ => false,
        }
    };
    if stale {
        crate::pipeline::start(shared);
        return Err("Client build changed: applying the update, press Play again when it is ready.".to_string());
    }
    let shown_name;
    {
        let mut g = shared.lock();
        if g.pipeline_running || g.launching || g.game_pid.is_some() || g.error.is_some() {
            return Err("Setup is not finished yet.".to_string());
        }
        g.launching = true;
        let game_dir = shared.paths(&g).game;
        shown_name = profile_name(&g.config.username, &game_dir);
        let line = format!("launching {} as {}", GAME_VERSION, shown_name);
        g.log(line);
        shared.publish(&mut g, true);
    }

    match spawn_game(shared) {
        Ok(mut child) => {
            let pid = child.id();
            let shown = shown_name.clone();
            shared.update(true, |g| {
                g.launching = false;
                g.game_pid = Some(pid);
                g.exit_code = None;
                g.activity = format!("Playing as {}", shown);
                g.log(format!("game started (pid {})", pid));
            });
            let sh = shared.clone();
            std::thread::spawn(move || {
                // Poll instead of a blocking wait so the total play-time counter
                // ticks live in the UI and is persisted while the game runs.
                let mut last = std::time::Instant::now();
                let mut unsaved: u64 = 0;
                let status = loop {
                    match child.try_wait() {
                        Ok(Some(s)) => break Some(s),
                        Ok(None) => {
                            let elapsed = last.elapsed().as_secs();
                            if elapsed > 0 {
                                last += std::time::Duration::from_secs(elapsed);
                                unsaved += elapsed;
                                let mut g = sh.lock();
                                g.playtime_secs += elapsed;
                                if unsaved >= 10 {
                                    crate::state::save_playtime(&sh.data_dir, g.playtime_secs);
                                    unsaved = 0;
                                }
                                sh.publish(&mut g, false);
                            }
                            std::thread::sleep(std::time::Duration::from_millis(500));
                        }
                        Err(_) => break None,
                    }
                };
                let code = status.and_then(|s| s.code());
                let mut g = sh.lock();
                let tail = last.elapsed().as_secs();
                if tail > 0 {
                    g.playtime_secs += tail;
                }
                crate::state::save_playtime(&sh.data_dir, g.playtime_secs);
                g.game_pid = None;
                g.exit_code = code;
                g.activity = match code {
                    Some(0) => "Game closed".to_string(),
                    Some(c) => format!("Game closed · exit code {}", c),
                    None => "Game closed".to_string(),
                };
                g.log(format!(
                    "game exited ({})",
                    code.map(|c| c.to_string()).unwrap_or_else(|| "terminated".to_string())
                ));
                sh.publish(&mut g, true);
            });
            Ok(())
        }
        Err(e) => {
            set_activity(shared, "Launch failed", false);
            shared.update(true, |g| {
                g.launching = false;
                g.log(format!("launch failed: {}", e));
            });
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{is_uuid, offline_uuid, parse_accounts};

    #[test]
    fn offline_uuid_matches_known_profile() {
        assert_eq!(
            offline_uuid("egop"),
            "540370ff-2b14-3d71-8db3-6c27a3750f48"
        );
    }

    #[test]
    fn parses_offline_active_account() {
        let text = "active=offline-egop\naccount=offline-egop\tegop\toffline\t540370ff-2b14-3d71-8db3-6c27a3750f48\n";
        let a = parse_accounts(text).expect("account");
        assert_eq!(a.name, "egop");
        assert_eq!(a.kind, "offline");
        assert_eq!(a.token, "");
        assert!(is_uuid(&a.uuid));
    }

    #[test]
    fn parses_ely_account_with_tokens() {
        let text = "active=ely-steve\naccount=ely-steve\tSteve\tely\t069a79f4-44e9-4726-a5be-fca90e38aaf5\tTOKEN123\tCLIENT456\naccount=offline-x\tX\toffline\t00000000-0000-0000-0000-000000000000\n";
        let a = parse_accounts(text).expect("account");
        assert_eq!(a.id, "ely-steve");
        assert_eq!(a.name, "Steve");
        assert_eq!(a.kind, "ely");
        assert_eq!(a.token, "TOKEN123");
        assert_eq!(a.client_token, "CLIENT456");
    }

    #[test]
    fn ignores_missing_active() {
        assert!(parse_accounts("active=nope\naccount=offline-x\tX\toffline\t00000000-0000-0000-0000-000000000000\n").is_none());
        assert!(parse_accounts("").is_none());
    }


}
