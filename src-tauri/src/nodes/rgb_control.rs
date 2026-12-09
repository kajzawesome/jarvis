//! OpenRGB SDK server (127.0.0.1:6742) - list devices, set a color.
use crate::util::{arg_i64, arg_str, env, payload};
use anyhow::Result;
use openrgb::OpenRGB;
use serde_json::{json, Value};

async fn client() -> Result<OpenRGB<tokio::net::TcpStream>> {
    let c = tokio::time::timeout(std::time::Duration::from_secs(3), OpenRGB::connect_to(("127.0.0.1", 6742))).await??;
    let _ = c.set_name("Jarvis").await;
    Ok(c)
}

pub fn parse_hex(hex: &str) -> openrgb::data::Color {
    let h = hex.trim_start_matches('#');
    let p = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("ff"), 16).unwrap_or(255);
    openrgb::data::Color::new(p(0), p(2), p(4))
}

async fn devices() -> Result<Vec<Value>> {
    let c = client().await?;
    let n = c.get_controller_count().await?;
    let mut out = Vec::new();
    for i in 0..n {
        let d = c.get_controller(i).await?;
        let mode = d.modes.get(d.active_mode.max(0) as usize).map(|m| m.name.clone());
        out.push(json!({ "id": i, "name": d.name, "ledCount": d.colors.len(), "activeMode": mode }));
    }
    Ok(out)
}

pub async fn set_all(hex: &str) -> Result<usize> {
    let c = client().await?;
    let n = c.get_controller_count().await?;
    for i in 0..n {
        let d = c.get_controller(i).await?;
        c.update_leds(i, vec![parse_hex(hex); d.colors.len()]).await?;
    }
    Ok(n as usize)
}

pub async fn collect() -> Value {
    let exe = env("OPENRGB_EXE_PATH").is_some();
    match devices().await {
        Ok(devices) => payload("rgb-control", "ok", json!({ "devices": devices, "exeConfigured": exe })),
        Err(e) => {
            let msg = e.to_string();
            let not_running = msg.contains("refused") || msg.contains("10061") || msg.contains("elapsed");
            payload("rgb-control", if not_running { "not_running" } else { "error" }, json!({ "error": msg, "exeConfigured": exe }))
        }
    }
}

pub async fn action(name: &str, args: &[Value]) -> Result<Value> {
    match name {
        "setColor" => {
            let (id, hex) = (arg_i64(args, 0) as u32, arg_str(args, 1));
            let c = client().await?;
            let d = c.get_controller(id).await?;
            c.update_leds(id, vec![parse_hex(&hex); d.colors.len()]).await?;
        }
        "launchOpenRgb" => {
            if let Some(p) = env("OPENRGB_EXE_PATH") {
                crate::util::open_path(&p)?;
            }
        }
        _ => return super::unknown_action(name),
    }
    Ok(Value::Null)
}
