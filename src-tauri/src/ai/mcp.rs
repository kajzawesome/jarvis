//! Jarvis's tools as a tiny MCP server, so the Claude Code (subscription)
//! backend can use them too: show widgets, read node data, control Spotify /
//! timers / lights, add tasks and events...
//!
//! Streamable-HTTP transport, JSON responses only (no SSE), on 127.0.0.1 at
//! a random port, guarded by a random bearer token that only the Claude Code
//! child process is given. Each request is one short-lived connection.
use anyhow::Result;
use once_cell::sync::OnceCell;
use serde_json::{json, Value};
use std::hash::{BuildHasher, Hasher};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

pub struct Endpoint {
    pub url: String,
    pub token: String,
}

static ENDPOINT: OnceCell<Endpoint> = OnceCell::new();

fn random_token() -> String {
    // RandomState is seeded from the OS RNG per instance.
    let mut out = String::new();
    for _ in 0..2 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

/// Start the server once; returns where it listens.
pub async fn endpoint() -> Result<&'static Endpoint> {
    if let Some(e) = ENDPOINT.get() {
        return Ok(e);
    }
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let ep = Endpoint { url: format!("http://127.0.0.1:{port}/mcp"), token: random_token() };
    if ENDPOINT.set(ep).is_err() {
        return Ok(ENDPOINT.get().unwrap()); // lost a race; the winner's server is running
    }
    tauri::async_runtime::spawn(async move {
        loop {
            match listener.accept().await {
                Ok((sock, _)) => {
                    tauri::async_runtime::spawn(async move {
                        if let Err(e) = handle(sock).await {
                            log::debug!("mcp: {e:#}");
                        }
                    });
                }
                Err(e) => log::warn!("mcp accept: {e}"),
            }
        }
    });
    log::info!("jarvis tools (MCP) on 127.0.0.1:{port}");
    Ok(ENDPOINT.get().unwrap())
}

async fn handle(mut sock: TcpStream) -> Result<()> {
    // ---- read one HTTP request (headers, then Content-Length body)
    let mut buf = Vec::new();
    let mut tmp = [0u8; 8192];
    let header_end = loop {
        let n = sock.read(&mut tmp).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if buf.len() > 64 * 1024 {
            return respond(&mut sock, "431 Request Header Fields Too Large", None).await;
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.lines();
    let request_line = lines.next().unwrap_or_default().to_string();
    let mut content_length = 0usize;
    let mut auth = String::new();
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            match k.trim().to_ascii_lowercase().as_str() {
                "content-length" => content_length = v.trim().parse().unwrap_or(0),
                "authorization" => auth = v.trim().to_string(),
                _ => {}
            }
        }
    }
    let ep = ENDPOINT.get().expect("endpoint set before serving");
    if auth != format!("Bearer {}", ep.token) {
        return respond(&mut sock, "401 Unauthorized", None).await;
    }
    let mut parts = request_line.split_whitespace();
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    if path != "/mcp" {
        return respond(&mut sock, "404 Not Found", None).await;
    }
    if method != "POST" {
        // No server-initiated stream; DELETE (session end) is a no-op too.
        return respond(&mut sock, "405 Method Not Allowed", None).await;
    }
    if content_length > 4 * 1024 * 1024 {
        return respond(&mut sock, "413 Payload Too Large", None).await;
    }
    let mut body = buf[header_end..].to_vec();
    while body.len() < content_length {
        let n = sock.read(&mut tmp).await?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    let msg: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => {
            let err = json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "parse error" } });
            return respond(&mut sock, "200 OK", Some(err)).await;
        }
    };
    // Notifications / responses carry no id: acknowledge with 202.
    if msg.get("id").is_none() || msg.get("method").is_none() {
        return respond(&mut sock, "202 Accepted", None).await;
    }
    let reply = rpc(&msg).await;
    respond(&mut sock, "200 OK", Some(reply)).await
}

async fn rpc(msg: &Value) -> Value {
    let id = msg["id"].clone();
    let params = &msg["params"];
    let result = match msg["method"].as_str().unwrap_or("") {
        "initialize" => json!({
            "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": { "name": "jarvis", "version": env!("CARGO_PKG_VERSION") },
        }),
        "ping" => json!({}),
        "tools/list" => {
            let tools: Vec<Value> = super::tools::definitions()
                .as_array()
                .into_iter()
                .flatten()
                .map(|t| json!({ "name": t["name"], "description": t["description"], "inputSchema": t["input_schema"] }))
                .collect();
            json!({ "tools": tools })
        }
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or("");
            let args = if params["arguments"].is_object() { params["arguments"].clone() } else { json!({}) };
            log::info!("tool (via Claude Code): {name}");
            if name == "look_at_screen" {
                return json!({ "jsonrpc": "2.0", "id": id, "result": match super::utility::screenshot().await {
                    Ok((title, png)) => json!({ "content": [
                        { "type": "text", "text": format!("Screenshot of the window \"{title}\":") },
                        { "type": "image", "data": png, "mimeType": "image/png" },
                    ], "isError": false }),
                    Err(e) => json!({ "content": [{ "type": "text", "text": format!("{e:#}") }], "isError": true }),
                }});
            }
            match super::tools::run(name, &args).await {
                Ok(text) => json!({ "content": [{ "type": "text", "text": text }], "isError": false }),
                Err(e) => json!({ "content": [{ "type": "text", "text": format!("{e:#}") }], "isError": true }),
            }
        }
        other => {
            return json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("method not found: {other}") } });
        }
    };
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

async fn respond(sock: &mut TcpStream, status: &str, body: Option<Value>) -> Result<()> {
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    let ctype = if body.is_empty() { "" } else { "Content-Type: application/json\r\n" };
    let resp = format!("HTTP/1.1 {status}\r\n{ctype}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    sock.write_all(resp.as_bytes()).await?;
    sock.flush().await?;
    Ok(())
}
