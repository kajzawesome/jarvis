//! Uptime checks for HTTP/TCP targets in down-tracker/targets.json; toasts
//! when one flips up<->down.
use crate::util::{arg, arg_i64, node_dir, obj_str, payload, read_json, write_json, err_payload};
use anyhow::Result;
use futures_util::future::join_all;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(6);
static LAST_UP: Lazy<Mutex<HashMap<String, bool>>> = Lazy::new(|| Mutex::new(HashMap::new()));

fn path() -> std::path::PathBuf {
    node_dir("down-tracker").join("targets.json")
}

fn read() -> Result<Value> {
    let mut d = read_json(&path()).unwrap_or_else(|_| json!({ "targets": [] }));
    if !d["targets"].is_array() {
        d["targets"] = json!([]);
    }
    Ok(d)
}

pub async fn check_tcp(host: &str, port: u16) -> (bool, u128, String) {
    let t = Instant::now();
    match tokio::time::timeout(TIMEOUT, tokio::net::TcpStream::connect((host, port))).await {
        Ok(Ok(_)) => (true, t.elapsed().as_millis(), format!("{host}:{port} open")),
        Ok(Err(e)) => (false, t.elapsed().as_millis(), e.to_string()),
        Err(_) => (false, t.elapsed().as_millis(), "timeout".into()),
    }
}

async fn check_http(url: &str) -> (bool, u128, String) {
    let t = Instant::now();
    match crate::util::HTTP.get(url).timeout(TIMEOUT).send().await {
        // Any response means reachable; only 5xx counts as down.
        Ok(r) => (r.status().as_u16() < 500, t.elapsed().as_millis(), format!("HTTP {}", r.status().as_u16())),
        Err(e) => (false, t.elapsed().as_millis(), if e.is_timeout() { "timeout".into() } else { e.to_string() }),
    }
}

pub async fn collect() -> Value {
    let d = match read() {
        Ok(d) => d,
        Err(e) => return err_payload("down-tracker", e),
    };
    let targets = d["targets"].as_array().cloned().unwrap_or_default();
    let results = join_all(targets.iter().enumerate().map(|(i, t)| async move {
        let name = obj_str(t, "name");
        let target = obj_str(t, "target");
        let (ok, ms, detail) = if t["type"] == "tcp" {
            check_tcp(&target, t["port"].as_u64().unwrap_or(80) as u16).await
        } else {
            check_http(&target).await
        };
        let changed = {
            let mut last = LAST_UP.lock();
            let prev = last.insert(name.clone(), ok);
            prev.is_some() && prev != Some(ok)
        };
        if changed {
            super::toast(&format!("{name} is {}", if ok { "BACK UP" } else { "DOWN" }), &detail);
        }
        json!({ "index": i, "name": name, "type": t["type"], "target": target, "ok": ok, "responseMs": ms, "detail": detail, "changed": changed })
    }))
    .await;
    payload("down-tracker", "ok", json!({ "targets": results }))
}

pub async fn action(name: &str, args: &[Value]) -> Result<Value> {
    let mut d = read()?;
    match name {
        "addTarget" => {
            let a = arg(args, 0);
            let (n, target) = (obj_str(a, "name"), obj_str(a, "target"));
            if !n.is_empty() && !target.is_empty() {
                let port = match &a["port"] {
                    Value::Number(p) => json!(p),
                    Value::String(s) if !s.is_empty() => json!(s.parse::<u64>().unwrap_or(80)),
                    _ => Value::Null,
                };
                let ty = if a["type"] == "tcp" { "tcp" } else { "http" };
                d["targets"].as_array_mut().unwrap().push(json!({ "name": n, "type": ty, "target": target, "port": port }));
            }
        }
        "removeTarget" => {
            let i = arg_i64(args, 0) as usize;
            let arr = d["targets"].as_array_mut().unwrap();
            if i < arr.len() {
                arr.remove(i);
            }
        }
        _ => return super::unknown_action(name),
    }
    write_json(&path(), &d)?;
    Ok(Value::Null)
}
