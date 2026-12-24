use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug)]
pub struct JavaInfo {
    pub path: PathBuf,
    pub version: String,
    pub major: u32,
    pub vendor: String,
}

fn java_exe(dir: &Path) -> PathBuf {
    if cfg!(windows) {
        dir.join("bin").join("java.exe")
    } else {
        dir.join("bin").join("java")
    }
}

fn vendor_dirs() -> Vec<PathBuf> {
    #[cfg(windows)]
    let roots: Vec<PathBuf> = [
        r"C:\Program Files\Eclipse Adoptium",
        r"C:\Program Files\Java",
        r"C:\Program Files\Microsoft",
        r"C:\Program Files\Zulu",
        r"C:\Program Files\Amazon Corretto",
        r"C:\Program Files\BellSoft",
        r"C:\Program Files\Semeru",
        r"C:\Program Files\Temurin",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    #[cfg(target_os = "macos")]
    let roots: Vec<PathBuf> = vec![
        PathBuf::from("/Library/Java/JavaVirtualMachines"),
        PathBuf::from("/opt/homebrew/opt/openjdk@17/libexec"),
        PathBuf::from("/opt/homebrew/opt/openjdk@21/libexec"),
        PathBuf::from("/usr/local/opt/openjdk@17/libexec"),
        PathBuf::from("/usr/local/opt/openjdk@21/libexec"),
    ];
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let roots: Vec<PathBuf> = vec![
        PathBuf::from("/usr/lib/jvm"),
        PathBuf::from("/usr/java"),
        PathBuf::from("/opt/java"),
        PathBuf::from("/opt/jdk"),
    ];
    let mut found: Vec<(u8, String, PathBuf)> = Vec::new();
    // On macOS some roots above are JDK homes themselves (Homebrew), not folders of JDKs:
    // add their java binary directly as a candidate.
    #[cfg(target_os = "macos")]
    for root in &roots {
        let exe = java_exe(root);
        if exe.is_file() {
            found.push((1, root.to_string_lossy().to_lowercase(), exe));
        }
    }
    for root in roots {
        if let Ok(rd) = std::fs::read_dir(root) {
            for entry in rd.flatten() {
                let dir = entry.path();
                if !dir.is_dir() {
                    continue;
                }
                let exe = java_exe(&dir);
                if !exe.is_file() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_lowercase();
                // 17 first, then 21: the versions the client is built and tested on.
                let rank = if name.contains("17") {
                    0
                } else if name.contains("21") {
                    1
                } else {
                    2
                };
                found.push((rank, name, exe));
            }
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    found.into_iter().map(|(_, _, p)| p).collect()
}

/// Spawning `java -version` costs ~50-100 ms per candidate, and the pipeline
/// re-runs on every Verify files / settings save. Probe each path once per
/// launcher process.
fn probe_cached(java: &Path) -> Option<JavaInfo> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Option<JavaInfo>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = java.to_path_buf();
    if let Ok(map) = cache.lock() {
        if let Some(hit) = map.get(&key) {
            return hit.clone();
        }
    }
    let info = probe(java);
    if let Ok(mut map) = cache.lock() {
        map.insert(key, info.clone());
    }
    info
}

/// Finds a Java 17+ runtime: configured path, JAVA_HOME, vendor folders, PATH.
pub fn find_java(configured: &str) -> Option<JavaInfo> {
    let conf = configured.trim();
    let mut candidates: Vec<(u8, PathBuf)> = Vec::new(); // (priority, path)

    if !conf.is_empty() {
        let p = PathBuf::from(conf);
        if p.is_dir() {
            candidates.push((0, java_exe(&p)));
        } else {
            candidates.push((0, p));
        }
    }
    if let Ok(jh) = std::env::var("JAVA_HOME") {
        let jh = jh.trim();
        if !jh.is_empty() {
            candidates.push((1, java_exe(Path::new(jh))));
        }
    }
    for (i, exe) in vendor_dirs().into_iter().enumerate() {
        candidates.push((2, exe));
        let _ = i;
    }
    if let Ok(path) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path) {
            let exe = if cfg!(windows) {
                dir.join("java.exe")
            } else {
                dir.join("java")
            };
            if exe.is_file() {
                candidates.push((3, exe));
            }
        }
    }

    let mut seen = HashSet::new();
    let mut best: Option<(u8, JavaInfo)> = None;
    for (prio, exe) in candidates {
        let key = exe.to_string_lossy().to_lowercase();
        if !seen.insert(key) || !exe.is_file() {
            continue;
        }
        let info = match probe_cached(&exe) {
            Some(i) => i,
            None => continue,
        };
        if info.major < 17 {
            continue;
        }
        // configured path always wins, even when older than 21: the user chose it
        if prio == 0 {
            return Some(info);
        }
        // otherwise prefer 17/21 over anything newer
        let score = prio + if info.major > 21 { 4 } else { 0 };
        match &best {
            Some((b, _)) if *b <= score => {}
            _ => best = Some((score, info)),
        }
    }
    best.map(|(_, i)| i)
}

pub fn probe(java: &Path) -> Option<JavaInfo> {
    let mut cmd = Command::new(java);
    cmd.arg("-version");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().ok()?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    let first = text.lines().next().unwrap_or("").trim().to_string();
    let version = first.split('"').nth(1).unwrap_or("").to_string();
    if version.is_empty() {
        return None;
    }
    let major: u32 = {
        let mut it = version.split(|c| c == '.' || c == '-' || c == '+');
        let a = it.next().unwrap_or("");
        if a == "1" {
            it.next().unwrap_or("0").parse().unwrap_or(0)
        } else {
            a.parse().unwrap_or(0)
        }
    };
    if major < 8 {
        return None;
    }
    let vendor = detect_vendor(&text, &java.to_string_lossy());
    Some(JavaInfo {
        path: java.to_path_buf(),
        version,
        major,
        vendor,
    })
}

fn detect_vendor(text: &str, path: &str) -> String {
    let t = text.to_lowercase();
    let p = path.to_lowercase();
    if t.contains("temurin") || p.contains("adoptium") || p.contains("temurin") {
        "Temurin".to_string()
    } else if t.contains("microsoft") || p.contains("microsoft") {
        "Microsoft OpenJDK".to_string()
    } else if t.contains("corretto") || p.contains("corretto") {
        "Corretto".to_string()
    } else if t.contains("zulu") || p.contains("zulu") {
        "Zulu".to_string()
    } else if t.contains("semeru") || t.contains("ibm") {
        "Semeru".to_string()
    } else if t.contains("graal") {
        "GraalVM".to_string()
    } else {
        "OpenJDK".to_string()
    }
}
