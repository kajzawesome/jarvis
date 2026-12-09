//! Small shared helpers: Jarvis home folder, .env access, hidden process
//! spawning, and the standard `{name, state, metrics, lastUpdated}` node
//! payload every widget already understands.
use anyhow::{anyhow, Result};
use once_cell::sync::Lazy;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The Jarvis folder: the one holding `.env` and the node folders
/// (`pc-stats/`, `weather/`, ...). `JARVIS_HOME` wins; otherwise walk up from
/// the executable (covers `src-tauri/target/{debug,release}/jarvis.exe`), and
/// finally fall back to the source checkout this binary was built from.
pub static HOME: Lazy<PathBuf> = Lazy::new(|| {
    if let Ok(h) = std::env::var("JARVIS_HOME") {
        return PathBuf::from(h);
    }
    let is_home = |p: &Path| p.join("src-tauri").is_dir() || p.join("pc-stats").join("node.json").is_file();
    if let Ok(exe) = std::env::current_exe() {
        let mut dir = exe.parent().map(Path::to_path_buf);
        while let Some(d) = dir {
            if is_home(&d) {
                return d;
            }
            dir = d.parent().map(Path::to_path_buf);
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
});

pub fn home() -> &'static Path {
    HOME.as_path()
}

pub fn node_dir(id: &str) -> PathBuf {
    home().join(id)
}

// ---------------------------------------------------------------- .env

fn env_path() -> PathBuf {
    home().join(".env")
}

/// Re-read on every call (cheap, tiny file) so editing .env takes effect
/// without restarting - same behaviour the JS collectors had.
pub fn env_all() -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Ok(text) = std::fs::read_to_string(env_path()) {
        for line in text.lines() {
            let line = line.trim_start_matches('\u{feff}');
            if let Some((k, v)) = line.split_once('=') {
                let k = k.trim();
                if !k.is_empty() && k.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') {
                    out.insert(k.to_string(), v.trim().to_string());
                }
            }
        }
    }
    out
}

pub fn env(key: &str) -> Option<String> {
    env_all().remove(key).filter(|v| !v.is_empty())
}

/// Update keys in place, preserving comments/order; append missing keys.
pub fn env_update(updates: &[(&str, &str)]) -> Result<()> {
    let raw = std::fs::read_to_string(env_path()).unwrap_or_default();
    let mut remaining: Vec<(&str, &str)> = updates.to_vec();
    let mut lines: Vec<String> = raw
        .lines()
        .map(|line| {
            if let Some((k, _)) = line.split_once('=') {
                if let Some(pos) = remaining.iter().position(|(rk, _)| *rk == k.trim()) {
                    let (rk, rv) = remaining.remove(pos);
                    return format!("{rk}={rv}");
                }
            }
            line.to_string()
        })
        .collect();
    for (k, v) in remaining {
        lines.push(format!("{k}={v}"));
    }
    let mut text = lines.join("\n");
    while text.ends_with('\n') {
        text.pop();
    }
    text.push('\n');
    std::fs::write(env_path(), text)?;
    Ok(())
}

// ---------------------------------------------------------------- processes

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Run a program without flashing a console window; returns stdout on exit
/// code 0, otherwise an error carrying stderr.
pub async fn run(program: &str, args: &[&str], cwd: Option<&Path>, timeout_ms: u64) -> Result<String> {
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args).kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let out = tokio::time::timeout(Duration::from_millis(timeout_ms), cmd.output())
        .await
        .map_err(|_| anyhow!("{program} timed out"))??;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(anyhow!(if err.is_empty() { format!("{program} exited with {}", out.status) } else { err }))
    }
}

/// Same as [`run`] but returns stdout+stderr together regardless of status.
pub async fn run_combined(program: &str, args: &[&str], timeout_ms: u64) -> Result<String> {
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args).kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = tokio::time::timeout(Duration::from_millis(timeout_ms), cmd.output())
        .await
        .map_err(|_| anyhow!("{program} timed out"))??;
    Ok(format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

pub async fn powershell(script: &str, timeout_ms: u64) -> Result<String> {
    run("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", script], None, timeout_ms).await
}

pub async fn powershell_file(file: &Path, extra: &[&str], timeout_ms: u64) -> Result<String> {
    let f = file.to_string_lossy().to_string();
    let mut args = vec!["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", f.as_str()];
    args.extend_from_slice(extra);
    run("powershell.exe", &args, None, timeout_ms).await
}

/// Fire-and-forget launch of a program with arguments (detached).
pub fn spawn_detached(program: &str, args: &[String]) -> Result<()> {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(DETACHED_PROCESS);
    }
    cmd.spawn()?;
    Ok(())
}

/// Open a file/folder/URL with its default handler (Explorer's behaviour).
pub fn open_path(target: &str) -> Result<()> {
    let mut cmd = std::process::Command::new("cmd");
    cmd.args(["/C", "start", "", target]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.spawn()?;
    Ok(())
}

// ---------------------------------------------------------------- payloads

pub fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// The node payload shape every widget.js `render()` already expects.
pub fn payload(name: &str, state: &str, metrics: Value) -> Value {
    json!({ "name": name, "state": state, "metrics": metrics, "lastUpdated": now_iso() })
}

pub fn err_payload(name: &str, err: impl std::fmt::Display) -> Value {
    payload(name, "error", json!({ "error": err.to_string() }))
}

pub fn read_json(path: &Path) -> Result<Value> {
    let text = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(text.trim_start_matches('\u{feff}'))?)
}

pub fn write_json(path: &Path, v: &Value) -> Result<()> {
    std::fs::write(path, serde_json::to_string_pretty(v)?)?;
    Ok(())
}

pub fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

pub static HTTP: Lazy<reqwest::Client> = Lazy::new(|| {
    reqwest::Client::builder()
        .user_agent("jarvis-dashboard (personal use)")
        .timeout(Duration::from_secs(20))
        .build()
        .expect("http client")
});

/// Arg helpers for actions invoked from widget.js (`collector.foo(a, b)`).
pub fn arg<'a>(args: &'a [Value], i: usize) -> &'a Value {
    args.get(i).unwrap_or(&Value::Null)
}

pub fn arg_str(args: &[Value], i: usize) -> String {
    match arg(args, i) {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    }
}

pub fn arg_i64(args: &[Value], i: usize) -> i64 {
    match arg(args, i) {
        Value::Number(n) => n.as_i64().unwrap_or_else(|| n.as_f64().unwrap_or(0.0) as i64),
        Value::String(s) => s.parse().unwrap_or(0),
        _ => 0,
    }
}

pub fn obj_str(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").trim().to_string()
}

pub fn unix_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}
