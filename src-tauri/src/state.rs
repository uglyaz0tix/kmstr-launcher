use crate::config::{self, Config, Paths};
use crate::java::JavaInfo;
use serde::Serialize;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

/// Step ids and their share of the overall progress bar. Keep the weights
/// summing to 1.0.
pub const STEP_RUNTIME: &str = "runtime";
pub const STEP_MANIFEST: &str = "manifest";
pub const STEP_CLIENT: &str = "client";
pub const STEP_PATCH: &str = "patch";
pub const STEP_LIBRARIES: &str = "libraries";
pub const STEP_NATIVES: &str = "natives";
pub const STEP_ASSETS: &str = "assets";

const STEPS: [(&str, &str, f64); 7] = [
    (STEP_RUNTIME, "Java runtime", 0.02),
    (STEP_MANIFEST, "Version manifest", 0.03),
    (STEP_CLIENT, "Client jar", 0.19),
    (STEP_PATCH, "Autopatch", 0.13),
    (STEP_LIBRARIES, "Libraries", 0.16),
    (STEP_NATIVES, "Natives", 0.03),
    (STEP_ASSETS, "Assets", 0.44),
];

const MAX_LOGS: usize = 400;
const EMIT_GAP: Duration = Duration::from_millis(70);

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepView {
    pub id: &'static str,
    pub title: &'static str,
    /// pending | active | done | error | skipped
    pub status: &'static str,
    pub detail: String,
    pub progress: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JavaView {
    pub path: String,
    pub version: String,
    pub major: u32,
    pub vendor: String,
}

impl From<&JavaInfo> for JavaView {
    fn from(j: &JavaInfo) -> Self {
        JavaView {
            path: j.path.to_string_lossy().into_owned(),
            version: j.version.clone(),
            major: j.major,
            vendor: j.vendor.clone(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PathsView {
    pub data: String,
    pub game: String,
    pub assets: String,
    pub client: String,
    pub cef: String,
    pub natives: String,
    pub libraries: String,
    pub versions: String,
}

impl From<&Paths> for PathsView {
    fn from(p: &Paths) -> Self {
        let s = |x: &Path| x.to_string_lossy().into_owned();
        PathsView {
            data: s(&p.data),
            game: s(&p.game),
            assets: s(&p.assets),
            client: s(&p.cef_dir.parent().and_then(|c| c.parent()).unwrap_or(&p.cef_dir)),
            cef: s(&p.cef_dir),
            natives: s(&p.natives),
            libraries: s(&p.libraries),
            versions: s(&p.version_dir),
        }
    }
}

#[derive(Clone, Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct HookView {
    pub done: u32,
    pub total: u32,
    pub label: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub seq: u64,
    /// preparing | ready | launching | running | error
    pub phase: &'static str,
    pub steps: Vec<StepView>,
    pub percent: f64,
    pub activity: String,
    pub error: Option<String>,
    pub exit_code: Option<i32>,
    pub config: Config,
    /// Account the client will play as: the active entry of
    /// `<gameDir>\kmstr\accounts.txt`, or the fallback before that file exists.
    pub profile: String,
    /// Total time played in Minecraft across all launches, in seconds.
    pub playtime_seconds: u64,
    /// True when `<clientDir>\libs\authlib-injector.jar` (ely.by patch) is present and valid.
    pub ely_patch: bool,
    pub java: Option<JavaView>,
    pub paths: PathsView,
    pub hooks: HookView,
    pub logs: Vec<String>,
}

pub struct Inner {
    pub config: Config,
    pub steps: Vec<StepView>,
    pub activity: String,
    pub error: Option<String>,
    pub logs: VecDeque<String>,
    pub hooks: HookView,
    pub pipeline_running: bool,
    pub restart_requested: bool,
    pub launching: bool,
    pub game_pid: Option<u32>,
    pub exit_code: Option<i32>,
    pub java: Option<JavaView>,
    pub playtime_secs: u64,
    pub seq: u64,
    pub last_emit: Instant,
}

/// Reads persisted total play time (plain decimal seconds); 0 on first run.
pub fn load_playtime(data_dir: &Path) -> u64 {
    std::fs::read_to_string(data_dir.join("playtime.txt"))
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0)
}

/// Persists total play time atomically.
pub fn save_playtime(data_dir: &Path, secs: u64) {
    let _ = config::write_atomic(&data_dir.join("playtime.txt"), format!("{}\n", secs).as_bytes());
}

impl Inner {
    fn new(config: Config, playtime_secs: u64) -> Self {
        let steps = STEPS
            .iter()
            .map(|(id, title, _)| StepView {
                id,
                title,
                status: "pending",
                detail: String::new(),
                progress: None,
            })
            .collect();
        Inner {
            config,
            steps,
            activity: String::new(),
            error: None,
            logs: VecDeque::new(),
            hooks: HookView::default(),
            pipeline_running: false,
            restart_requested: false,
            launching: false,
            game_pid: None,
            exit_code: None,
            java: None,
            playtime_secs,
            seq: 0,
            last_emit: Instant::now() - Duration::from_secs(1),
        }
    }

    pub fn reset_steps(&mut self) {
        for s in self.steps.iter_mut() {
            s.status = "pending";
            s.detail.clear();
            s.progress = None;
        }
        self.hooks = HookView {
            done: 0,
            total: 0,
            label: String::new(),
        };
        self.exit_code = None;
    }

    pub fn step_mut(&mut self, id: &str) -> Option<&mut StepView> {
        self.steps.iter_mut().find(|s| s.id == id)
    }

    pub fn log(&mut self, line: impl Into<String>) {
        if self.logs.len() >= MAX_LOGS {
            self.logs.pop_front();
        }
        let stamp = chrono_stamp();
        self.logs.push_back(format!("{}  {}", stamp, line.into()));
    }

    pub fn phase(&self) -> &'static str {
        if self.launching {
            "launching"
        } else if self.game_pid.is_some() {
            "running"
        } else if self.pipeline_running {
            "preparing"
        } else if self.error.is_some() {
            "error"
        } else {
            "ready"
        }
    }

    fn percent(&self) -> f64 {
        if self.error.is_none() && !self.pipeline_running && self.steps.iter().all(|s| s.status == "done" || s.status == "skipped") {
            return 1.0;
        }
        let mut sum = 0.0;
        for (id, _, weight) in STEPS.iter() {
            let step = self.steps.iter().find(|s| s.id == *id);
            let p = match step {
                Some(s) => match s.status {
                    "done" | "skipped" => 1.0,
                    "active" => s.progress.unwrap_or(0.12).clamp(0.0, 1.0),
                    _ => 0.0,
                },
                None => 0.0,
            };
            sum += weight * p;
        }
        sum.clamp(0.0, 1.0)
    }
}

/// Wall clock for log lines, HH:MM:SS in the user's local time zone.
#[cfg(windows)]
fn chrono_stamp() -> String {
    #[repr(C)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(out: *mut SystemTime);
    }
    let mut t = SystemTime {
        year: 0,
        month: 0,
        day_of_week: 0,
        day: 0,
        hour: 0,
        minute: 0,
        second: 0,
        milliseconds: 0,
    };
    // SAFETY: GetLocalTime only writes the eight u16 fields of SYSTEMTIME.
    unsafe { GetLocalTime(&mut t) };
    format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second)
}

#[cfg(not(windows))]
fn chrono_stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let s = secs % 86_400;
    format!("{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
}

#[derive(Clone)]
pub struct Shared {
    pub app: AppHandle,
    pub data_dir: PathBuf,
    pub inner: Arc<Mutex<Inner>>,
}

impl Shared {
    pub fn new(app: AppHandle, data_dir: PathBuf, config: Config) -> Self {
        let playtime = load_playtime(&data_dir);
        Shared {
            app,
            data_dir,
            inner: Arc::new(Mutex::new(Inner::new(config, playtime))),
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, Inner> {
        match self.inner.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    pub fn paths(&self, g: &Inner) -> Paths {
        config::resolve(&g.config, &self.data_dir)
    }

    pub fn snapshot(&self, g: &mut Inner) -> Snapshot {
        let now = Instant::now();
        if now.duration_since(g.last_emit) >= EMIT_GAP {
            g.seq += 1;
            g.last_emit = now;
        }
        let paths = config::resolve(&g.config, &self.data_dir);
        Snapshot {
            seq: g.seq,
            phase: g.phase(),
            steps: g.steps.clone(),
            percent: g.percent(),
            activity: g.activity.clone(),
            error: g.error.clone(),
            exit_code: g.exit_code,
            profile: crate::launch::profile_name(&g.config.username, &paths.game),
            playtime_seconds: g.playtime_secs,
            ely_patch: crate::authlib::is_installed(&paths),
            config: g.config.clone(),
            java: g.java.clone(),
            paths: PathsView::from(&paths),
            hooks: g.hooks.clone(),
            logs: g.logs.iter().cloned().collect(),
        }
    }

    /// Applies `f` to the state and pushes a snapshot to the UI. Progress
    /// ticks pass `force = false` and are coalesced; step changes and
    /// terminal states pass `true`.
    pub fn update<F: FnOnce(&mut Inner)>(&self, force: bool, f: F) {
        let mut g = self.lock();
        f(&mut g);
        self.publish(&mut g, force);
    }

    pub fn publish(&self, g: &mut Inner, force: bool) {
        let now = Instant::now();
        if !force && now.duration_since(g.last_emit) < EMIT_GAP {
            return;
        }
        g.seq += 1;
        g.last_emit = now;
        let paths = config::resolve(&g.config, &self.data_dir);
        let snap = Snapshot {
            seq: g.seq,
            phase: g.phase(),
            steps: g.steps.clone(),
            percent: g.percent(),
            activity: g.activity.clone(),
            error: g.error.clone(),
            exit_code: g.exit_code,
            profile: crate::launch::profile_name(&g.config.username, &paths.game),
            playtime_seconds: g.playtime_secs,
            ely_patch: crate::authlib::is_installed(&paths),
            config: g.config.clone(),
            java: g.java.clone(),
            paths: PathsView::from(&paths),
            hooks: g.hooks.clone(),
            logs: g.logs.iter().cloned().collect(),
        };
        let _ = self.app.emit("state", snap);
    }
}

/// Sets one step's status/detail/progress and publishes.
pub fn set_step(shared: &Shared, id: &str, status: &'static str, detail: impl Into<String>, progress: Option<f64>, force: bool) {
    shared.update(force, |g| {
        if let Some(s) = g.step_mut(id) {
            s.status = status;
            s.detail = detail.into();
            s.progress = progress;
        }
    });
}

/// Sets the footer activity line; logs the line when it is a step-level event.
pub fn set_activity(shared: &Shared, text: impl Into<String>, log: bool) {
    shared.update(true, |g| {
        let t = text.into();
        if log {
            g.log(t.clone());
        }
        g.activity = t;
    });
}
