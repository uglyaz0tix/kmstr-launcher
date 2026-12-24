use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const GAME_VERSION: &str = "1.20.1";
/// Asset index id of 1.20.1 ("5").
pub const ASSET_INDEX_ID: &str = "5";

fn d_username() -> String {
    "Player".to_string()
}
fn d_xms() -> u32 {
    2048
}
fn d_xmx() -> u32 {
    6144
}
fn d_width() -> u32 {
    1280
}
fn d_height() -> u32 {
    720
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    #[serde(default = "d_username")]
    pub username: String,
    #[serde(default = "d_xms")]
    pub xms_mb: u32,
    #[serde(default = "d_xmx")]
    pub xmx_mb: u32,
    #[serde(default = "d_width")]
    pub width: u32,
    #[serde(default = "d_height")]
    pub height: u32,
    /// Empty = auto-detect.
    #[serde(default)]
    pub java_path: String,
    /// Empty = <data>/game.
    #[serde(default)]
    pub game_dir: String,
    /// Empty = reuse an existing Mojang asset store when one is present, else <data>/assets.
    #[serde(default)]
    pub assets_dir: String,
    /// Folder of the client sources; its libs\cef jars join the game classpath.
    #[serde(default)]
    pub client_dir: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            username: d_username(),
            xms_mb: d_xms(),
            xmx_mb: d_xmx(),
            width: d_width(),
            height: d_height(),
            java_path: String::new(),
            game_dir: String::new(),
            assets_dir: String::new(),
            client_dir: default_client_dir(),
        }
    }
}

impl Config {
    /// Clamps numbers and trims paths. The account is chosen inside the client
    /// (kmstr\accounts.txt); `username` is only the fallback profile name used
    /// before that file exists, so it is sanitized instead of rejected.
    pub fn normalize(&mut self) -> Result<(), String> {
        self.username = self.username.trim().to_string();
        if self.username.is_empty() {
            self.username = d_username();
        }
        self.xmx_mb = self.xmx_mb.clamp(1024, 32768);
        self.xms_mb = self.xms_mb.min(self.xmx_mb).max(512);
        self.width = self.width.clamp(640, 7680);
        self.height = self.height.clamp(480, 4320);
        self.java_path = self.java_path.trim().to_string();
        self.game_dir = self.game_dir.trim().to_string();
        self.assets_dir = self.assets_dir.trim().to_string();
        self.client_dir = self.client_dir.trim().to_string();
        Ok(())
    }
}

/// Writes a file through a sibling .tmp + rename so a crash or a full disk
/// never leaves a half-written config / stamp behind.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {}", parent.display(), e))?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes).map_err(|e| format!("{}: {}", tmp.display(), e))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("{}: {}", path.display(), e)
    })
}

pub fn data_dir() -> PathBuf {
    if let Ok(v) = std::env::var("KMSTR_DATA_DIR") {
        if !v.trim().is_empty() {
            return PathBuf::from(v);
        }
    }
    if let Ok(v) = std::env::var("APPDATA") {
        if !v.trim().is_empty() {
            return PathBuf::from(v).join("kmstr-launcher");
        }
    }
    // Linux / macOS: ~/.local/share/kmstr-launcher (XDG) or ~/Library/Application Support
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            #[cfg(target_os = "macos")]
            return PathBuf::from(&home)
                .join("Library")
                .join("Application Support")
                .join("kmstr-launcher");
            #[cfg(not(target_os = "macos"))]
            return PathBuf::from(&home).join(".local").join("share").join("kmstr-launcher");
        }
    }
    PathBuf::from(".kmstr-launcher")
}

/// Folder that holds the built client (libs\cef, work\kmstr-official.jar, launch\run.cfg).
pub fn default_client_dir() -> String {
    if let Ok(v) = std::env::var("KMSTR_CLIENT_DIR") {
        if Path::new(&v).is_dir() {
            return v;
        }
    }
    let homes = [
        std::env::var("USERPROFILE").ok(),
        std::env::var("HOME").ok(),
    ];
    for home in homes.into_iter().flatten() {
        if home.trim().is_empty() {
            continue;
        }
        let p = PathBuf::from(home).join("kmstr-client");
        if p.join("libs").join("cef").is_dir() {
            return p.to_string_lossy().into_owned();
        }
    }
    String::new()
}

fn config_path(data: &Path) -> PathBuf {
    data.join("config.json")
}

pub fn save(data: &Path, cfg: &Config) -> Result<(), String> {
    fs::create_dir_all(data).map_err(|e| format!("Could not create {}: {}", data.display(), e))?;
    let text = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    write_atomic(&config_path(data), text.as_bytes())
        .map_err(|e| format!("Could not write config.json: {}", e))
}

/// Loads config.json; on first run imports the old run.bat settings when a
/// client checkout with launch\run.cfg is around, otherwise uses defaults.
pub fn load(data: &Path) -> Config {
    let path = config_path(data);
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(mut cfg) = serde_json::from_str::<Config>(&raw) {
            let _ = cfg.normalize();
            return cfg;
        }
    }
    let mut cfg = legacy_import().unwrap_or_default();
    let _ = cfg.normalize();
    let _ = save(data, &cfg);
    cfg
}

fn parse_size(text: &str) -> Option<u32> {
    let t = text.trim().to_ascii_uppercase();
    if t.is_empty() {
        return None;
    }
    let (num, mult) = if let Some(v) = t.strip_suffix('G') {
        (v, 1024.0)
    } else if let Some(v) = t.strip_suffix('M') {
        (v, 1.0)
    } else {
        (t.as_str(), 1.0 / 1024.0)
    };
    num.trim().parse::<f64>().ok().map(|v| (v * mult).round() as u32)
}

fn legacy_import() -> Option<Config> {
    let client = PathBuf::from(default_client_dir());
    let cfg_file = client.join("launch").join("run.cfg");
    let raw = fs::read_to_string(&cfg_file).ok()?;
    let mut map: HashMap<String, String> = HashMap::new();
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            map.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    let get = |k: &str| map.get(k).cloned().unwrap_or_default();
    let mut cfg = Config::default();
    cfg.client_dir = default_client_dir();
    if !get("MCUSER").is_empty() {
        cfg.username = get("MCUSER");
    }
    if let Some(v) = parse_size(&get("XMS")) {
        cfg.xms_mb = v;
    }
    if let Some(v) = parse_size(&get("XMX")) {
        cfg.xmx_mb = v;
    }
    if let Ok(v) = get("WIDTH").parse::<u32>() {
        cfg.width = v;
    }
    if let Ok(v) = get("HEIGHT").parse::<u32>() {
        cfg.height = v;
    }
    let jdk = get("JDK");
    if !jdk.is_empty() && Path::new(&jdk).join("bin").join("java.exe").is_file() {
        cfg.java_path = jdk;
    }
    let gamedir = get("GAMEDIR");
    if !gamedir.is_empty() {
        cfg.game_dir = gamedir;
    }
    let assets = get("ASSETS");
    if !assets.is_empty() && Path::new(&assets).is_dir() {
        cfg.assets_dir = assets;
    }
    Some(cfg)
}

fn default_assets_dir(data: &Path) -> PathBuf {
    let mut cands: Vec<PathBuf> = Vec::new();
    if let Ok(appdata) = std::env::var("APPDATA") {
        cands.push(PathBuf::from(&appdata).join("ElyPrismLauncher").join("assets"));
        cands.push(PathBuf::from(&appdata).join(".minecraft").join("assets"));
    }
    if let Ok(home) = std::env::var("HOME") {
        let h = PathBuf::from(&home);
        cands.push(h.join(".local").join("share").join("PrismLauncher").join("assets"));
        cands.push(h.join(".local").join("share").join("ElyPrismLauncher").join("assets"));
        cands.push(h.join(".minecraft").join("assets"));
        cands.push(h.join("Library").join("Application Support").join("PrismLauncher").join("assets"));
        cands.push(h.join("Library").join("Application Support").join("minecraft").join("assets"));
    }
    for cand in cands {
        if cand
            .join("indexes")
            .join(format!("{}.json", ASSET_INDEX_ID))
            .is_file()
        {
            return cand;
        }
    }
    data.join("assets")
}

/// Every path the pipeline touches, resolved from the config.
#[derive(Clone, Debug)]
pub struct Paths {
    pub data: PathBuf,
    pub version_dir: PathBuf,
    pub version_json: PathBuf,
    pub vanilla_jar: PathBuf,
    pub patched_jar: PathBuf,
    pub stamp: PathBuf,
    pub libraries: PathBuf,
    pub natives: PathBuf,
    pub assets: PathBuf,
    pub game: PathBuf,
    pub tools: PathBuf,
    /// Client source checkout: its libs\cef jars join the classpath and its
    /// work\kmstr-official.jar is the freshest payload for the patcher.
    pub client: PathBuf,
    pub cef_dir: PathBuf,
}

pub fn resolve(cfg: &Config, data: &Path) -> Paths {
    let version_dir = data.join("versions").join(GAME_VERSION);
    let assets = if cfg.assets_dir.trim().is_empty() {
        default_assets_dir(data)
    } else {
        PathBuf::from(cfg.assets_dir.trim())
    };
    let game = if cfg.game_dir.trim().is_empty() {
        data.join("game")
    } else {
        PathBuf::from(cfg.game_dir.trim())
    };
    let client = if cfg.client_dir.trim().is_empty() {
        PathBuf::from(default_client_dir())
    } else {
        PathBuf::from(cfg.client_dir.trim())
    };
    let cef_dir = client.join("libs").join("cef");
    Paths {
        version_json: version_dir.join("version.json"),
        vanilla_jar: version_dir.join("client.jar"),
        patched_jar: version_dir.join("client.kmstr.jar"),
        stamp: version_dir.join("patch.stamp.json"),
        tools: data.join("tools"),
        libraries: data.join("libraries"),
        natives: data.join("natives"),
        assets,
        game,
        version_dir,
        data: data.to_path_buf(),
        client,
        cef_dir,
    }
}
