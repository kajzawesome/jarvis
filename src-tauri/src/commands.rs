//! Commands invoked from the web views (window.__TAURI__.core.invoke).
use crate::{config, nodes, util, voice, windows};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};

type R<T> = Result<T, String>;

fn e(err: impl std::fmt::Display) -> String {
    err.to_string()
}

#[tauri::command]
pub fn widget_source(node: String) -> R<String> {
    let m = nodes::manifest(&node).ok_or("unknown node")?;
    let file = m.widget.clone().unwrap_or_else(|| "./widget.js".into());
    let path = util::node_dir(&node).join(file.trim_start_matches("./"));
    std::fs::read_to_string(path).map_err(e)
}

#[tauri::command]
pub fn node_manifest(node: String) -> R<nodes::Manifest> {
    nodes::manifest(&node).ok_or_else(|| "unknown node".into())
}

#[tauri::command]
pub async fn node_data(node: String) -> Value {
    match nodes::last(&node) {
        Some(v) => v,
        None => nodes::collect(&node).await,
    }
}

#[tauri::command]
pub async fn node_action(node: String, action: String, args: Vec<Value>) -> R<Value> {
    nodes::action(&node, &action, args).await.map_err(|err| format!("{err:#}"))
}

#[tauri::command]
pub fn open_external(target: String) -> R<()> {
    util::open_path(&target).map_err(e)
}

#[tauri::command]
pub async fn pick_path(app: AppHandle) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().pick_file(move |f| {
        let _ = tx.send(f.and_then(|p| p.into_path().ok()).map(|p| p.to_string_lossy().to_string()));
    });
    rx.await.ok().flatten()
}

#[tauri::command]
pub fn path_info(path: String) -> Value {
    let p = std::path::PathBuf::from(&path);
    json!({ "isDir": p.is_dir(), "isFile": p.is_file(), "basename": p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default() })
}

#[tauri::command]
pub fn toast(app: AppHandle, title: String, body: String) {
    let _ = app.emit("toast", json!({ "title": title, "body": body }));
    windows::show_overlay(&app, false);
}

/// .env keys the settings page may show (as set / not set) and write.
const ENV_KEYS: &[&str] = &[
    "ANTHROPIC_API_KEY", "ELEVENLABS_API_KEY", "ELEVENLABS_VOICE_ID", "GITHUB_USERNAME", "GITHUB_TOKEN", "TWITCH_CLIENT_ID",
    "SPOTIFY_CLIENT_ID", "GOOGLE_CLIENT_ID", "ROUTER_USER", "STREAMLABS_API_TOKEN", "OPENRGB_EXE_PATH",
];

#[tauri::command]
pub fn get_settings() -> Value {
    let cfg = config::get();
    let keys = ENV_KEYS;
    let env = util::env_all();
    json!({
        "config": cfg,
        "nodes": nodes::discover(),
        "env": keys.iter().map(|k| (k.to_string(), Value::Bool(env.get(*k).map(|v| !v.is_empty()).unwrap_or(false)))).collect::<serde_json::Map<_, _>>(),
        "home": util::home(),
        "mics": voice::listen::input_device_names(),
        "voice": voice::status(),
    })
}

/// Write one .env value. Values are never read back to the page.
#[tauri::command]
pub fn set_env_key(key: String, value: String) -> R<()> {
    if !ENV_KEYS.contains(&key.as_str()) {
        return Err("not a settable key".into());
    }
    util::env_update(&[(key.as_str(), value.trim())]).map_err(e)
}

#[tauri::command]
pub fn set_widget_enabled(app: AppHandle, node: String, enabled: bool) {
    windows::set_widget_enabled(&app, &node, enabled);
}

#[tauri::command]
pub fn set_theme(app: AppHandle, theme: String, mode: String) {
    config::update(|c| {
        c.theme = theme.clone();
        c.mode = mode.clone();
    });
    let _ = app.emit("theme-changed", json!({ "theme": theme, "mode": mode }));
}

#[tauri::command]
pub fn get_theme() -> Value {
    let c = config::get();
    json!({ "theme": c.theme, "mode": c.mode, "locked": c.locked })
}

#[tauri::command]
pub fn set_locked(app: AppHandle, locked: bool) {
    windows::set_locked(&app, locked);
}

#[tauri::command]
pub fn set_widgets_hidden(app: AppHandle, hidden: bool) {
    windows::set_widgets_hidden(&app, hidden);
}

/// Shallow-merge a JSON patch into the voice / ai sections. Changing the
/// mic, model or engine takes effect on next launch (said in the UI).
#[tauri::command]
pub fn update_config(section: String, patch: Value) -> R<Value> {
    let cfg = config::get();
    let mut current = serde_json::to_value(&cfg).map_err(e)?;
    let target = current.get_mut(&section).ok_or("unknown section")?;
    if let (Some(t), Some(p)) = (target.as_object_mut(), patch.as_object()) {
        for (k, v) in p {
            t.insert(k.clone(), v.clone());
        }
    } else {
        *target = patch;
    }
    let next: config::Config = serde_json::from_value(current).map_err(e)?;
    let muted_changed = next.voice.muted != cfg.voice.muted;
    let saved = config::update(|c| *c = next);
    if muted_changed {
        voice::set_muted(saved.voice.muted);
    }
    Ok(serde_json::to_value(saved).map_err(e)?)
}

#[tauri::command]
pub fn set_autostart(app: AppHandle, enabled: bool) -> R<()> {
    use tauri_plugin_autostart::ManagerExt;
    let al = app.autolaunch();
    if enabled { al.enable() } else { al.disable() }.map_err(e)?;
    config::update(|c| c.autostart = enabled);
    Ok(())
}

#[tauri::command]
pub fn voice_status() -> Value {
    voice::status()
}

#[tauri::command]
pub fn voice_submit(text: String) {
    voice::submit_text(text);
}

#[tauri::command]
pub fn voice_stop() {
    voice::stop_speaking();
}

#[tauri::command]
pub fn voice_set_muted(muted: bool) {
    voice::set_muted(muted);
}

#[tauri::command]
pub fn voice_test() {
    voice::announce("Good evening. All systems are online and I'm listening.");
}

#[tauri::command]
pub fn overlay_hide(app: AppHandle) {
    windows::hide_overlay(&app);
}

#[tauri::command]
pub fn open_settings(app: AppHandle) {
    windows::open_settings(&app);
}

#[tauri::command]
pub fn reset_conversation() {
    crate::ai::reset();
}
