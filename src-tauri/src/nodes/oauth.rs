//! One-time browser consent flow shared by spotify / google-calendar /
//! twitch: open the provider's auth page, catch the redirect on a loopback
//! port, return the `code`.
use anyhow::{anyhow, Result};
use std::collections::HashMap;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

pub async fn wait_for_code(port: u16, auth_url: &str, label: &str) -> Result<String> {
    let listener = TcpListener::bind(("127.0.0.1", port)).await?;
    crate::util::open_path(auth_url)?;
    let fut = async {
        loop {
            let (mut sock, _) = listener.accept().await?;
            let mut buf = vec![0u8; 8192];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let target = req.split_whitespace().nth(1).unwrap_or("/").to_string();
            let query = target.split_once('?').map(|(_, q)| q).unwrap_or("");
            let params: HashMap<String, String> = query
                .split('&')
                .filter_map(|kv| kv.split_once('='))
                .map(|(k, v)| (k.to_string(), urlencoding::decode(&v.replace('+', " ")).map(|s| s.into_owned()).unwrap_or_default()))
                .collect();
            let code = params.get("code").cloned();
            let error = params.get("error_description").or(params.get("error")).cloned();
            if code.is_none() && error.is_none() {
                let _ = sock.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n").await;
                continue; // favicon etc.
            }
            let msg = match &code {
                Some(_) => "Connected &mdash; you can close this tab.".to_string(),
                None => format!("{label} auth failed: {}", error.clone().unwrap_or_default()),
            };
            let body = format!("<html><body style=\"background:#020403;color:#00ff9c;font-family:monospace;padding:40px;\">{msg}</body></html>");
            let _ = sock
                .write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes())
                .await;
            return match code {
                Some(c) => Ok(c),
                None => Err(anyhow!(error.unwrap_or_else(|| format!("{label} authorization was not completed")))),
            };
        }
    };
    tokio::time::timeout(Duration::from_secs(120), fut)
        .await
        .map_err(|_| anyhow!("timed out waiting for {label} authorization (2 min)"))?
}
