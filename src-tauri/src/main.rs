#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod authlib;
mod config;
mod java;
mod launch;
mod mojang;
mod net;
mod patch;
mod pipeline;
mod state;

use config::Config;
use state::{Shared, Snapshot};
use tauri::Manager;

#[tauri::command]
fn get_state(shared: tauri::State<'_, Shared>) -> Snapshot {
    let mut g = shared.lock();
    shared.snapshot(&mut g)
}

#[tauri::command]
fn save_config(shared: tauri::State<'_, Shared>, mut cfg: Config) -> Result<Config, String> {
    cfg.normalize()?;
    config::save(&shared.data_dir, &cfg)?;
    let busy = {
        let mut g = shared.lock();
        // While the game is starting or running the pipeline stays as it is:
        // the new paths and memory limits take effect on the next launch.
        let busy = g.launching || g.game_pid.is_some();
        let note = if busy { " (applied on next launch)" } else { "" };
        let line = format!(
            "settings saved: {} · {}..{} MB · {}x{}{}",
            cfg.username, cfg.xms_mb, cfg.xmx_mb, cfg.width, cfg.height, note
        );
        g.config = cfg.clone();
        g.log(line);
        shared.publish(&mut g, true);
        busy
    };
    if !busy {
        pipeline::start(&shared);
    }
    Ok(cfg)
}

#[tauri::command]
fn start_prepare(shared: tauri::State<'_, Shared>) -> Result<(), String> {
    pipeline::start(&shared);
    Ok(())
}

#[tauri::command]
fn play(shared: tauri::State<'_, Shared>) -> Result<(), String> {
    launch::play(&shared)
}

/// "Download Ely.by patch" in Settings: fetches authlib-injector.jar into
/// `<clientDir>\libs`. Safe to press again: it always grabs the newest release.
#[tauri::command]
fn download_ely_patch(shared: tauri::State<'_, Shared>) -> Result<String, String> {
    let paths = {
        let g = shared.lock();
        shared.paths(&g)
    };
    shared.update(true, |g| g.log("downloading authlib-injector (ely.by patch)".to_string()));
    let log = |line: String| {
        shared.update(true, |g| g.log(line));
    };
    match authlib::download(&paths, &log) {
        Ok(size) => {
            shared.update(true, |g| {
                g.log(format!("ely.by patch ready (authlib-injector, {} KB)", size / 1024));
                g.activity = "Ely.by patch ready".to_string();
            });
            Ok(format!("Ely.by patch downloaded ({} KB)", size / 1024))
        }
        Err(e) => {
            shared.update(true, |g| g.log(format!("ely.by patch download failed: {}", e)));
            Err(format!("Could not download the Ely.by patch: {}", e))
        }
    }
}

#[tauri::command]
fn open_game_folder(shared: tauri::State<'_, Shared>) -> Result<(), String> {
    let dir = {
        let g = shared.lock();
        shared.paths(&g).game
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {}", dir.display(), e))?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("explorer.exe")
            .arg(&dir)
            .creation_flags(0x0800_0000)
            .spawn()
            .map_err(|e| format!("Could not open Explorer: {}", e))?;
    }
    Ok(())
}

#[tauri::command]
fn window_minimize(window: tauri::WebviewWindow) -> Result<(), String> {
    window.minimize().map_err(|e| e.to_string())
}

#[tauri::command]
fn window_toggle_maximize(window: tauri::WebviewWindow) -> Result<(), String> {
    let maximized = window.is_maximized().map_err(|e| e.to_string())?;
    if maximized {
        window.unmaximize().map_err(|e| e.to_string())
    } else {
        window.maximize().map_err(|e| e.to_string())
    }
}

#[tauri::command]
fn window_close(app: tauri::AppHandle) {
    app.exit(0);
}

#[tauri::command]
fn window_drag(window: tauri::WebviewWindow) -> Result<(), String> {
    window.start_dragging().map_err(|e| e.to_string())
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let data = config::data_dir();
            let cfg = config::load(&data);
            let shared = Shared::new(app.handle().clone(), data, cfg);
            app.manage(shared.clone());
            pipeline::start(&shared);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            save_config,
            start_prepare,
            play,
            download_ely_patch,
            open_game_folder,
            window_minimize,
            window_toggle_maximize,
            window_close,
            window_drag
        ])
        .run(tauri::generate_context!())
        .expect("error while running kamasutra launcher");
}
