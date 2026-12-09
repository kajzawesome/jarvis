//! Reference node - copy this (plus example-node/) to start a new one.
use crate::util::payload;
use anyhow::Result;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

static CLICKS: AtomicU64 = AtomicU64::new(0);

pub async fn collect() -> Value {
    let now = chrono::Local::now().format("%-I:%M:%S %p").to_string();
    payload("example-node", "ok", json!({ "now": now, "clickCount": CLICKS.load(Ordering::Relaxed) }))
}

pub async fn action(name: &str, _args: &[Value]) -> Result<Value> {
    match name {
        "incrementCounter" => {
            CLICKS.fetch_add(1, Ordering::Relaxed);
            Ok(Value::Null)
        }
        _ => super::unknown_action(name),
    }
}
