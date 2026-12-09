//! On-demand speed test against Cloudflare's public endpoints (never polls -
//! a test moves ~15 MB).
use crate::util::{payload, round1, HTTP};
use anyhow::Result;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::time::Instant;

const DOWN_BYTES: usize = 10_000_000;
const UP_BYTES: usize = 5_000_000;

static LAST: Lazy<Mutex<Option<Value>>> = Lazy::new(|| Mutex::new(None));

pub async fn run_test() -> Result<Value> {
    let down = async {
        let t = Instant::now();
        let bytes = HTTP.get(format!("https://speed.cloudflare.com/__down?bytes={DOWN_BYTES}")).send().await?.bytes().await?;
        anyhow::Ok((bytes.len() as f64 * 8.0) / 1e6 / t.elapsed().as_secs_f64())
    };
    let up = async {
        let t = Instant::now();
        HTTP.post("https://speed.cloudflare.com/__up").body(vec![b'a'; UP_BYTES]).send().await?;
        anyhow::Ok((UP_BYTES as f64 * 8.0) / 1e6 / t.elapsed().as_secs_f64())
    };
    let (d, u) = tokio::join!(down, up);
    let result = json!({ "downMbps": round1(d?), "upMbps": round1(u?), "testedAt": crate::util::now_iso() });
    *LAST.lock() = Some(result.clone());
    Ok(result)
}

pub async fn collect() -> Value {
    match LAST.lock().clone() {
        Some(m) => payload("network-speed", "ok", m),
        None => payload("network-speed", "idle", json!({})),
    }
}

pub async fn action(name: &str, _args: &[Value]) -> Result<Value> {
    match name {
        "runTest" => run_test().await,
        _ => super::unknown_action(name),
    }
}
