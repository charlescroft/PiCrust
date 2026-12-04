use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

pub struct SidecarProcess {
    child: Option<Child>,
    pub port: u16,
    pub token: String,
    pub instance_id: String,
}

impl SidecarProcess {
    pub fn spawn_if_available(port: u16, token: String, instance_id: String) -> Option<Self> {
        let (sidecar_script, bundle_path, repo_root) = locate_sidecar()?;
        if !bundle_path.exists() {
            return None;
        }

        let active_port = find_available_port(port);
        let node_bin = resolve_node_binary();
        let mut cmd = Command::new(&node_bin);
        cmd.arg(&sidecar_script)
            .current_dir(&repo_root)
            .env("PI_SIDECAR_HOST", "127.0.0.1")
            .env("PI_SIDECAR_PORT", active_port.to_string())
            .env("PI_DESKTOP_API_TOKEN", &token)
            .env("PI_DESKTOP_INSTANCE_ID", &instance_id)
            .env("PI_PARENT_PID", std::process::id().to_string())
            .env("PI_SIDECAR_BUNDLE", &bundle_path)
            .env("PI_WEB_IDLE_TIMEOUT_MS", "0")
            .env("NO_PROXY", "localhost,127.0.0.1,::1")
            .env("no_proxy", "localhost,127.0.0.1,::1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null());

        if let Some(enriched_path) = build_enriched_path(&node_bin) {
            cmd.env("PATH", enriched_path);
        }

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        // The sidecar reports why it failed on stderr (e.g. the Pi core could not
        // be resolved -> ERR_MODULE_NOT_FOUND). Discarding it left the UI with a
        // bare "Disconnected" and no way to tell what went wrong, so keep the last
        // run's output on disk instead.
        cmd.stderr(sidecar_stderr());

        match cmd.spawn() {
            Ok(child) => Some(Self {
                child: Some(child),
                port: active_port,
                token,
                instance_id,
            }),
            Err(err) => {
                write_spawn_error_log(&node_bin, &sidecar_script, &err);
                None
            }
        }
    }

    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn is_alive(&mut self) -> bool {
        if let Some(ref mut child) = self.child {
            matches!(child.try_wait(), Ok(None))
        } else {
            false
        }
    }

    pub fn kill(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for SidecarProcess {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub fn sidecar_log_path() -> PathBuf {
    crate::client::native_index::user_home()
        .join(".pi")
        .join("agent")
        .join("picrust")
        .join("logs")
        .join("sidecar.log")
}

/// Returns the most actionable error line from the last sidecar startup log, if any.
/// Cached by file `(modified, len)` so UI renders never re-read disk on every frame.
pub fn read_last_sidecar_error() -> Option<String> {
    use std::sync::{Mutex, OnceLock};
    type CacheEntry = (Option<(std::time::SystemTime, u64)>, Option<String>);
    static CACHE: OnceLock<Mutex<CacheEntry>> = OnceLock::new();

    let path = sidecar_log_path();
    let meta_key = std::fs::metadata(&path)
        .ok()
        .and_then(|m| Some((m.modified().ok()?, m.len())));
    let lock = CACHE.get_or_init(|| Mutex::new((None, None)));
    if let Ok(guard) = lock.lock() {
        if guard.0 == meta_key && meta_key.is_some() {
            return guard.1.clone();
        }
    }
    let content = std::fs::read_to_string(&path).ok()?;
    let lines: Vec<&str> = content
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let result = if lines.is_empty() {
        None
    } else {
        let picked = lines
            .iter()
            .rev()
            .find(|l| {
                l.contains("Pi core was not found")
                    || l.contains("Failed to spawn sidecar")
                    || l.contains("Node.js")
                    || l.contains("ERR_MODULE_NOT_FOUND")
                    || l.contains("Cannot find package")
                    || l.contains("Startup failed")
            })
            .or_else(|| lines.last())
            .copied()?;
        let trimmed = picked.trim();
        if trimmed.chars().count() > 180 {
            let short: String = trimmed.chars().take(177).collect();
            Some(format!("{short}..."))
        } else {
            Some(trimmed.to_string())
        }
    };
    if let Ok(mut guard) = lock.lock() {
        *guard = (meta_key, result.clone());
    }
    result
}

/// Where the sidecar's stderr goes: the last startup log, or a null sink when
/// no writable location exists. Truncated on every spawn so it cannot grow
/// without bound.
fn sidecar_stderr() -> Stdio {
    let path = sidecar_log_path();
    if let Some(dir) = path.parent() {
        if std::fs::create_dir_all(dir).is_ok() {
            if let Ok(file) = std::fs::File::create(&path) {
                return Stdio::from(file);
            }
        }
    }
    Stdio::null()
}

fn write_spawn_error_log(node_bin: &Path, script: &Path, err: &std::io::Error) {
    let path = sidecar_log_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let msg = format!(
        "[picrust] Failed to spawn sidecar (node={}, script={}): {}\n",
        node_bin.display(),
        script.display(),
        err
    );
    let _ = std::fs::write(path, msg);
}

fn build_enriched_path(node_bin: &Path) -> Option<std::ffi::OsString> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if !p.as_os_str().is_empty() && !dirs.contains(&p) {
            dirs.push(p);
        }
    };

    if let Some(parent) = node_bin.parent() {
        if !parent.as_os_str().is_empty() {
            push_unique(parent.to_path_buf());
        }
    }

    if let Ok(existing) = std::env::var("PATH") {
        for p in std::env::split_paths(&existing) {
            push_unique(p);
        }
    }

    let home = crate::client::native_index::user_home();
    #[cfg(not(target_os = "windows"))]
    {
        let data_home = std::env::var("XDG_DATA_HOME")
            .ok()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local").join("share"));
        for p in [
            data_home.join("pi-node").join("current").join("bin"),
            home.join(".pi").join("agent").join("bin"),
            home.join(".local").join("bin"),
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
            PathBuf::from("/usr/bin"),
            PathBuf::from("/bin"),
        ] {
            if p.is_dir() {
                push_unique(p);
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let p = PathBuf::from(&local).join("pi-node").join("current");
            if p.is_dir() {
                push_unique(p);
            }
        }
        if let Ok(appdata) = std::env::var("APPDATA") {
            let p = PathBuf::from(&appdata).join("npm");
            if p.is_dir() {
                push_unique(p);
            }
        }
    }

    std::env::join_paths(dirs).ok()
}

fn parse_node_version_key(name: &str) -> Vec<u64> {
    name.trim_start_matches('v')
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<u64>().ok())
        .collect()
}

fn find_available_port(preferred: u16) -> u16 {
    if std::net::TcpListener::bind(("127.0.0.1", preferred)).is_ok() {
        return preferred;
    }
    for offset in 1..=30 {
        if std::net::TcpListener::bind(("127.0.0.1", preferred + offset)).is_ok() {
            return preferred + offset;
        }
    }
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| l.local_addr())
        .map(|addr| addr.port())
        .unwrap_or(preferred)
}

fn resolve_node_binary() -> PathBuf {
    let bin_name = if cfg!(windows) { "node.exe" } else { "node" };

    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let p = dir.join(bin_name);
            if p.is_file() {
                return p;
            }
        }
    }

    let home = crate::client::native_index::user_home();
    let mut candidates = vec![
        home.join(".volta").join("bin").join(bin_name),
        home.join(".local")
            .join("share")
            .join("fnm")
            .join("aliases")
            .join("default")
            .join("bin")
            .join(bin_name),
        home.join(".local")
            .join("share")
            .join("mise")
            .join("shims")
            .join(bin_name),
        home.join(".asdf").join("shims").join(bin_name),
    ];

    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            candidates.push(PathBuf::from(&local).join("pi-node").join("current").join("node.exe"));
            candidates.push(PathBuf::from(&local).join("Programs").join("nodejs").join("node.exe"));
            candidates.push(PathBuf::from(&local).join("fnm_multishells").join("node.exe"));
        }
        if let Ok(pf) = std::env::var("ProgramFiles") {
            candidates.push(PathBuf::from(pf).join("nodejs").join("node.exe"));
        }
        if let Ok(pf86) = std::env::var("ProgramFiles(x86)") {
            candidates.push(PathBuf::from(pf86).join("nodejs").join("node.exe"));
        }
        if let Ok(appdata) = std::env::var("APPDATA") {
            candidates.push(PathBuf::from(appdata).join("nvm").join("node.exe"));
        }
        candidates.push(PathBuf::from(r"C:\Program Files\nodejs\node.exe"));
    }

    #[cfg(not(target_os = "windows"))]
    {
        let data_home = std::env::var("XDG_DATA_HOME")
            .ok()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local").join("share"));
        // Pi managed installer's bundled Node distribution
        candidates.insert(0, data_home.join("pi-node").join("current").join("bin").join("node"));
        // macOS fnm default location
        candidates.push(
            home.join("Library")
                .join("Application Support")
                .join("fnm")
                .join("aliases")
                .join("default")
                .join("bin")
                .join("node"),
        );
        candidates.extend([
            PathBuf::from("/opt/homebrew/bin/node"),
            PathBuf::from("/usr/local/bin/node"),
            PathBuf::from("/usr/bin/node"),
            PathBuf::from(
                "/Applications/Pi Agent.app/Contents/Resources/resources/Pi Agent Server.app/Contents/MacOS/node",
            ),
        ]);
        // Check ~/.nvm/versions/node/*/bin/node newest-first by numeric semver
        let nvm_dir = home.join(".nvm").join("versions").join("node");
        if let Ok(entries) = std::fs::read_dir(nvm_dir) {
            let mut versions: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
            versions.sort_by(|a, b| {
                let ka = parse_node_version_key(
                    a.file_name().and_then(|n| n.to_str()).unwrap_or_default(),
                );
                let kb = parse_node_version_key(
                    b.file_name().and_then(|n| n.to_str()).unwrap_or_default(),
                );
                kb.cmp(&ka)
            });
            for ver in versions {
                candidates.push(ver.join("bin").join("node"));
            }
        }
    }

    for p in candidates {
        if p.is_file() {
            return p;
        }
    }
    PathBuf::from(bin_name)
}

fn check_sidecar_dir(res_dir: &Path) -> Option<(PathBuf, PathBuf, PathBuf)> {
    let script = res_dir.join("api-sidecar.mjs");
    let mjs = res_dir.join("server.mjs");
    let cjs = res_dir.join("server.cjs");
    let bundle = if mjs.exists() { mjs } else { cjs };
    if script.exists() && bundle.exists() {
        return Some((script, bundle, res_dir.to_path_buf()));
    }
    None
}

fn locate_sidecar() -> Option<(PathBuf, PathBuf, PathBuf)> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            // 1. Windows / portable layout: <exe_dir>/resources/sidecar or <exe_dir>/sidecar
            for sub in [
                exe_dir.join("resources").join("sidecar"),
                exe_dir.join("Resources").join("sidecar"),
                exe_dir.join("sidecar"),
            ] {
                if let Some(found) = check_sidecar_dir(&sub) {
                    return Some(found);
                }
            }
            // 2. macOS .app (<exe_dir>/../Resources/sidecar) & Linux AppImage (<exe_dir>/../resources/sidecar)
            if let Some(parent) = exe_dir.parent() {
                for sub in [
                    parent.join("Resources").join("sidecar"),
                    parent.join("resources").join("sidecar"),
                ] {
                    if let Some(found) = check_sidecar_dir(&sub) {
                        return Some(found);
                    }
                }
            }
        }
    }

    let mut roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd.clone());
        roots.push(cwd.join("pi-gpui"));
    }
    roots.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")));

    for dir in roots {
        let script = dir.join("sidecar").join("api-sidecar.mjs");
        let mjs = dir.join("dist-sidecar").join("server.mjs");
        let cjs = dir.join("dist-sidecar").join("server.cjs");
        let bundle = if mjs.exists() { mjs } else { cjs };
        if script.exists() && bundle.exists() {
            let repo_root = if dir.join("node_modules").exists() || dir.join("Cargo.toml").exists()
            {
                dir.clone()
            } else {
                dir.parent().map(Path::to_path_buf).unwrap_or(dir.clone())
            };
            return Some((script, bundle, repo_root));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_version_keys_sort_numerically() {
        let mut names = ["v9.11.2", "v18.20.4", "v22.15.0", "v20.11.0"];
        names.sort_by(|a, b| parse_node_version_key(b).cmp(&parse_node_version_key(a)));
        assert_eq!(names, ["v22.15.0", "v20.11.0", "v18.20.4", "v9.11.2"]);
    }

    #[test]
    fn enriched_path_prepends_node_dir() {
        let fake_node = PathBuf::from("/custom/pi-node/bin/node");
        let joined = build_enriched_path(&fake_node).expect("enriched PATH");
        let first = std::env::split_paths(&joined).next();
        assert_eq!(first, Some(PathBuf::from("/custom/pi-node/bin")));
    }
}
