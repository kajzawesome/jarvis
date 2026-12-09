//! ASUSWRT router status via the web UI's own login.cgi/appGet.cgi calls.
use crate::util::{env, err_payload, payload};
use anyhow::{anyhow, Result};
use base64::Engine;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

static SESSION: Lazy<Mutex<Option<(String, Instant)>>> = Lazy::new(|| Mutex::new(None));
static CLIENT: Lazy<reqwest::Client> = Lazy::new(|| {
    reqwest::Client::builder().user_agent("Mozilla/5.0").timeout(Duration::from_secs(10)).build().unwrap()
});

async fn login(host: &str, user: &str, pass: &str) -> Result<String> {
    let auth = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"));
    let body = format!(
        "group_id=&action_mode=&action_script=&action_wait=5&current_page=Main_Login.asp&next_page=index.asp&login_authorization={}",
        urlencoding::encode(&auth)
    );
    let res = CLIENT
        .post(format!("http://{host}/login.cgi"))
        .header("Content-Type", "application/x-www-form-urlencoded")
        .header("Referer", format!("http://{host}/Main_Login.asp"))
        .header("Origin", format!("http://{host}"))
        .body(body)
        .send()
        .await?;
    for v in res.headers().get_all("set-cookie") {
        if let Some(tok) = v.to_str().ok().and_then(|s| s.split(';').next()).and_then(|s| s.strip_prefix("asus_token=")) {
            return Ok(tok.to_string());
        }
    }
    Err(anyhow!("login failed - check ROUTER_USER/ROUTER_PASSWORD in .env (this is also what a wrong password looks like)"))
}

async fn fetch(host: &str, user: &str, pass: &str) -> Result<Value> {
    let cached = SESSION.lock().clone().filter(|(_, at)| at.elapsed() < Duration::from_secs(600));
    let token = match cached {
        Some((t, _)) => t,
        None => {
            let t = login(host, user, pass).await?;
            *SESSION.lock() = Some((t.clone(), Instant::now()));
            t
        }
    };
    let text = CLIENT
        .post(format!("http://{host}/appGet.cgi"))
        .header("Content-Type", "application/x-www-form-urlencoded")
        .header("Cookie", format!("asus_token={token}"))
        .header("Referer", format!("http://{host}/index.asp"))
        .body(format!("hook={}", urlencoding::encode("nvram_get(wan0_ipaddr);nvram_get(wan0_state_t);get_clientlist();")))
        .send()
        .await?
        .text()
        .await?;
    let status: Value = serde_json::from_str(&text).unwrap_or(json!({}));
    let devices: Vec<Value> = status["get_clientlist"]
        .as_object()
        .map(|m| {
            m.iter()
                .filter(|(_, v)| v["isOnline"] == "1")
                .map(|(mac, v)| {
                    let name = [&v["nickName"], &v["name"]].iter().find_map(|x| x.as_str().filter(|s| !s.is_empty())).unwrap_or(mac).to_string();
                    json!({ "name": name, "ip": v["ip"] })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(json!({ "wan_ip": status["wan0_ipaddr"], "wan_connected": status["wan0_state_t"] == "2", "connected_devices": devices.len(), "devices": devices }))
}

pub async fn collect() -> Value {
    let host = env("ROUTER_HOST").unwrap_or_else(|| "192.168.50.1".into());
    let (Some(user), Some(pass)) = (env("ROUTER_USER"), env("ROUTER_PASSWORD")) else {
        return payload("router-network", "not_configured", json!({ "host": host }));
    };
    match fetch(&host, &user, &pass).await {
        Ok(m) => payload("router-network", "ok", m),
        Err(e) => {
            *SESSION.lock() = None;
            err_payload("router-network", e)
        }
    }
}

pub async fn action(name: &str, _args: &[Value]) -> Result<Value> {
    super::unknown_action(name)
}
