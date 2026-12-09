//! Node system, Rust edition. A node is still "a top-level folder with a
//! node.json" - the folder keeps its README, data files, helper .ps1 scripts
//! and its browser-side `widget.js`. What used to be `collector.js` now lives
//! here as a Rust module with two entry points:
//!
//! * `collect()` - returns the `{name, state, metrics, lastUpdated}` payload
//! * `action(name, args)` - whatever `collector.<name>(...)` calls widget.js
//!   makes (start/stop/addTask/...), dispatched by name.
//!
//! Adding a node = new folder (node.json + widget.js) + a module listed in
//! the `nodes!` table below.
use anyhow::{anyhow, Result};
use once_cell::sync::{Lazy, OnceCell};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;
use tauri::{AppHandle, Emitter};

use crate::util::home;

pub mod clipboard_history;
pub mod desktop_links;
pub mod dev_workspace;
pub mod docker_images;
pub mod down_tracker;
pub mod example_node;
pub mod exchange_rate;
pub mod github_activity;
pub mod google_calendar;
pub mod network_speed;
pub mod oauth;
pub mod pc_stats;
pub mod pomodoro;
pub mod productivity;
pub mod quick_capture;
pub mod rgb_control;
pub mod router_network;
pub mod spotify;
pub mod streamlabs;
pub mod system_health;
pub mod tech_news;
pub mod todo;
pub mod twitch;
pub mod voice_control;
pub mod weather;
pub mod weather_alerts;
pub mod world_clock;

pub static APP: OnceCell<AppHandle> = OnceCell::new();

pub fn app() -> Option<&'static AppHandle> {
    APP.get()
}

/// Broadcast a toast to the Jarvis overlay (was window.jarvisToast).
pub fn toast(title: &str, body: &str) {
    if let Some(app) = app() {
        let _ = app.emit("toast", serde_json::json!({ "title": title, "body": body }));
    }
}

type BoxFut<T> = Pin<Box<dyn Future<Output = T> + Send>>;

macro_rules! nodes {
    ($($id:literal => $m:ident),* $(,)?) => {
        pub const IMPLEMENTED: &[&str] = &[$($id),*];

        fn collect_fut(id: &str) -> Option<BoxFut<Value>> {
            match id {
                $($id => Some(Box::pin($m::collect())),)*
                _ => None,
            }
        }

        fn action_fut(id: &str, name: String, args: Vec<Value>) -> Option<BoxFut<Result<Value>>> {
            match id {
                $($id => Some(Box::pin(async move { $m::action(&name, &args).await })),)*
                _ => None,
            }
        }
    };
}

nodes! {
    "clipboard-history" => clipboard_history,
    "desktop-links" => desktop_links,
    "dev-workspace" => dev_workspace,
    "docker-images" => docker_images,
    "down-tracker" => down_tracker,
    "example-node" => example_node,
    "exchange-rate" => exchange_rate,
    "github-activity" => github_activity,
    "google-calendar" => google_calendar,
    "network-speed" => network_speed,
    "pc-stats" => pc_stats,
    "pomodoro" => pomodoro,
    "productivity" => productivity,
    "quick-capture" => quick_capture,
    "rgb-control" => rgb_control,
    "router-network" => router_network,
    "spotify" => spotify,
    "streamlabs" => streamlabs,
    "system-health" => system_health,
    "tech-news" => tech_news,
    "todo" => todo,
    "twitch" => twitch,
    "voice-control" => voice_control,
    "weather" => weather,
    "weather-alerts" => weather_alerts,
    "world-clock" => world_clock,
}

// ---------------------------------------------------------------- manifests

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GridSize {
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub collector_fn: String,
    #[serde(default)]
    pub widget: Option<String>,
    #[serde(default)]
    pub refresh_ms: u64,
    #[serde(default = "default_size")]
    pub default_size: GridSize,
}

fn default_size() -> GridSize {
    GridSize { w: 4.0, h: 4.0 }
}

/// Every folder in the Jarvis home with a node.json that also has a Rust
/// implementation, sorted by label.
pub fn discover() -> Vec<Manifest> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(home()) {
        for e in entries.flatten() {
            let p = e.path().join("node.json");
            if !p.is_file() {
                continue;
            }
            match crate::util::read_json(&p).and_then(|v| Ok(serde_json::from_value::<Manifest>(v)?)) {
                Ok(m) if IMPLEMENTED.contains(&m.id.as_str()) => out.push(m),
                Ok(m) => log::warn!("node {} has no Rust implementation yet - skipped", m.id),
                Err(err) => log::warn!("bad node.json in {:?}: {err}", e.path()),
            }
        }
    }
    out.sort_by(|a, b| a.label.cmp(&b.label));
    out
}

pub fn manifest(id: &str) -> Option<Manifest> {
    discover().into_iter().find(|m| m.id == id)
}

// ---------------------------------------------------------------- collection

static LAST: Lazy<Mutex<HashMap<String, Value>>> = Lazy::new(|| Mutex::new(HashMap::new()));

/// Collect a node's payload. Never errors - failures become an error payload,
/// a slow collector times out rather than hanging its widget.
pub async fn collect(id: &str) -> Value {
    let Some(fut) = collect_fut(id) else {
        return crate::util::err_payload(id, format!("unknown node {id}"));
    };
    let v = match tokio::time::timeout(Duration::from_secs(45), fut).await {
        Ok(v) => v,
        Err(_) => crate::util::err_payload(id, "collector timed out"),
    };
    LAST.lock().insert(id.to_string(), v.clone());
    v
}

pub fn last(id: &str) -> Option<Value> {
    LAST.lock().get(id).cloned()
}

/// `collector.<name>(...args)` from widget.js. Calling the manifest's own
/// collectorFn name (e.g. `collector.getStatus()` after an action) is
/// treated as a fresh collect, so widget code works unchanged.
pub async fn action(id: &str, name: &str, args: Vec<Value>) -> Result<Value> {
    if name == "__refresh__" || manifest(id).map(|m| m.collector_fn == name).unwrap_or(false) {
        let v = collect(id).await;
        if let Some(app) = app() {
            let _ = app.emit("node-data", serde_json::json!({ "node": id, "data": v }));
        }
        return Ok(v);
    }
    let fut = action_fut(id, name.to_string(), args).ok_or_else(|| anyhow!("unknown node {id}"))?;
    let result = fut.await;
    // Push a fresh payload to the widget after any state-changing action so
    // every open view of it (tile + voice popup) stays in sync.
    let id2 = id.to_string();
    tauri::async_runtime::spawn(async move {
        let v = collect(&id2).await;
        if let Some(app) = app() {
            let _ = app.emit("node-data", serde_json::json!({ "node": id2, "data": v }));
        }
    });
    result
}

pub fn unknown_action(name: &str) -> Result<Value> {
    Err(anyhow!("unknown action {name}"))
}

// ---------------------------------------------------------------- polling

static POLLERS: Lazy<Mutex<HashMap<String, tauri::async_runtime::JoinHandle<()>>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

/// Start refreshing a node on its manifest interval while its widget window
/// is open. Only open widgets are polled - closed ones cost nothing.
pub fn start_polling(app: &AppHandle, id: &str) {
    let mut pollers = POLLERS.lock();
    if pollers.contains_key(id) {
        return;
    }
    let refresh = manifest(id).map(|m| m.refresh_ms).unwrap_or(0);
    let app = app.clone();
    let id_owned = id.to_string();
    let handle = tauri::async_runtime::spawn(async move {
        loop {
            let v = collect(&id_owned).await;
            let _ = app.emit("node-data", serde_json::json!({ "node": id_owned, "data": v }));
            if refresh == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(refresh.max(1000))).await;
        }
    });
    pollers.insert(id.to_string(), handle);
}

pub fn stop_polling(id: &str) {
    if let Some(h) = POLLERS.lock().remove(id) {
        h.abort();
    }
}
