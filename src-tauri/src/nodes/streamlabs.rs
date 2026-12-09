//! Streamlabs Desktop Remote Control API (JSON-RPC over a local websocket).
use crate::util::{env, payload};
use anyhow::{anyhow, Result};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;

const WS_URL: &str = "ws://127.0.0.1:59650/api/websocket";
const EXE: &str = r"C:\Program Files\Streamlabs OBS\Streamlabs OBS.exe";

async fn call(token: &str, method: &str, resource: &str) -> Result<Value> {
    let fut = async {
        let (mut ws, _) = tokio_tungstenite::connect_async(WS_URL)
            .await
            .map_err(|_| anyhow!("websocket error - is Streamlabs Desktop running with Remote Control enabled?"))?;
        ws.send(Message::Text(json!({ "jsonrpc": "2.0", "id": 1, "method": "auth", "params": { "resource": "TcpServerService", "args": [token] } }).to_string().into())).await?;
        let mut sent = false;
        while let Some(msg) = ws.next().await {
            let Message::Text(t) = msg? else { continue };
            let v: Value = serde_json::from_str(&t).unwrap_or_default();
            if !sent {
                sent = true;
                ws.send(Message::Text(json!({ "jsonrpc": "2.0", "id": 2, "method": method, "params": { "resource": resource, "args": [] } }).to_string().into())).await?;
                continue;
            }
            if v["id"] == 2 {
                let _ = ws.close(None).await;
                return Ok(v["result"].clone());
            }
        }
        Err(anyhow!("websocket closed"))
    };
    tokio::time::timeout(Duration::from_secs(4), fut)
        .await
        .map_err(|_| anyhow!("timed out talking to Streamlabs (is it running with Remote Control enabled?)"))?
}

pub async fn collect() -> Value {
    let Some(token) = env("STREAMLABS_API_TOKEN") else {
        return payload("streamlabs", "not_configured", json!({}));
    };
    match call(&token, "getModel", "StreamingService").await {
        Ok(r) => {
            let m = if r["result"].is_object() { &r["result"] } else { &r };
            let on = |k: &str| m[k].as_str().map(|s| s != "offline").unwrap_or(false);
            payload("streamlabs", "ok", json!({ "streaming": on("streamingStatus"), "recording": on("recordingStatus") }))
        }
        Err(e) => {
            let msg = e.to_string();
            let not_running = msg.contains("websocket") || msg.contains("timed out");
            payload("streamlabs", if not_running { "not_running" } else { "error" }, json!({ "error": msg }))
        }
    }
}

pub async fn action(name: &str, _args: &[Value]) -> Result<Value> {
    match name {
        "launchStreamlabs" => crate::util::open_path(EXE)?,
        "toggleStreaming" | "toggleRecording" => {
            let token = env("STREAMLABS_API_TOKEN").ok_or_else(|| anyhow!("not configured"))?;
            call(&token, name, "StreamingService").await?;
        }
        _ => return super::unknown_action(name),
    }
    Ok(Value::Null)
}
