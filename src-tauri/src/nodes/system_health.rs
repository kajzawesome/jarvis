//! Polls every other node and rolls their states up into one tile.
use crate::util::payload;
use anyhow::Result;
use futures_util::future::join_all;
use once_cell::sync::Lazy;
use serde_json::{json, Value};
use std::time::Instant;

static STARTED: Lazy<Instant> = Lazy::new(Instant::now);

fn classify(state: &str) -> &'static str {
    match state {
        "ok" | "running" | "live" | "offline" | "stopped" | "playing" | "paused" | "idle" | "listening" => "ok",
        "partial" | "daemon_down" | "not_running" | "not_connected" => "warn",
        "not_configured" | "unavailable" => "unconfigured",
        _ => "error",
    }
}

pub async fn collect() -> Value {
    Lazy::force(&STARTED);
    // Skip on-demand/bandwidth-heavy nodes and ourselves.
    let skip = ["system-health", "network-speed"];
    let manifests: Vec<_> = super::discover().into_iter().filter(|m| !skip.contains(&m.id.as_str())).collect();
    let results = join_all(manifests.iter().map(|m| async move {
        let v = super::collect(&m.id).await;
        let state = v["state"].as_str().unwrap_or("error").to_string();
        json!({ "id": m.id, "label": m.label, "state": state, "level": classify(&state) })
    }))
    .await;
    let count = |lvl: &str| results.iter().filter(|r| r["level"] == lvl).count();
    payload(
        "system-health",
        "ok",
        json!({ "uptimeSec": STARTED.elapsed().as_secs(), "nodeCount": results.len(), "errorCount": count("error"), "warnCount": count("warn"), "nodes": results }),
    )
}

pub async fn action(name: &str, _args: &[Value]) -> Result<Value> {
    super::unknown_action(name)
}
