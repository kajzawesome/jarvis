//! Twitch live status (app token) + followers/subs (user OAuth).
use crate::util::{env, env_update, payload, HTTP};
use anyhow::{anyhow, Result};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const PORT: u16 = 17563;
const SCOPES: &str = "moderator:read:followers channel:read:subscriptions";

static APP_TOKEN: Lazy<Mutex<Option<(String, Instant)>>> = Lazy::new(|| Mutex::new(None));
static BROADCASTER: Lazy<Mutex<Option<String>>> = Lazy::new(|| Mutex::new(None));

async fn token_post(form: &[(&str, &str)]) -> Result<Value> {
    let res = HTTP.post("https://id.twitch.tv/oauth2/token").form(form).send().await?;
    let ok = res.status().is_success();
    let d: Value = res.json().await?;
    if !ok {
        return Err(anyhow!(d["message"].as_str().unwrap_or("twitch token request failed").to_string()));
    }
    Ok(d)
}

async fn app_token(id: &str, secret: &str) -> Result<String> {
    if let Some((t, exp)) = APP_TOKEN.lock().clone() {
        if Instant::now() < exp {
            return Ok(t);
        }
    }
    let d = token_post(&[("client_id", id), ("client_secret", secret), ("grant_type", "client_credentials")]).await?;
    let t = d["access_token"].as_str().unwrap_or("").to_string();
    let secs = d["expires_in"].as_u64().unwrap_or(3600).saturating_sub(60);
    *APP_TOKEN.lock() = Some((t.clone(), Instant::now() + Duration::from_secs(secs)));
    Ok(t)
}

async fn helix(url: &str, id: &str, token: &str) -> Result<(u16, Value)> {
    let r = HTTP.get(url).header("Client-Id", id).bearer_auth(token).send().await?;
    let s = r.status().as_u16();
    Ok((s, r.json().await.unwrap_or_default()))
}

pub async fn connect_user_auth() -> Result<()> {
    let (Some(id), Some(secret)) = (env("TWITCH_CLIENT_ID"), env("TWITCH_CLIENT_SECRET")) else {
        return Err(anyhow!("set TWITCH_CLIENT_ID/SECRET in .env first"));
    };
    let redirect = format!("http://localhost:{PORT}");
    let url = format!(
        "https://id.twitch.tv/oauth2/authorize?client_id={id}&redirect_uri={}&response_type=code&scope={}",
        urlencoding::encode(&redirect),
        urlencoding::encode(SCOPES)
    );
    let code = super::oauth::wait_for_code(PORT, &url, "Twitch").await?;
    let t = token_post(&[("client_id", &id), ("client_secret", &secret), ("code", &code), ("grant_type", "authorization_code"), ("redirect_uri", &redirect)]).await?;
    env_update(&[
        ("TWITCH_USER_ACCESS_TOKEN", t["access_token"].as_str().unwrap_or("")),
        ("TWITCH_USER_REFRESH_TOKEN", t["refresh_token"].as_str().unwrap_or("")),
    ])
}

async fn follow_info(channel: &str, id: &str, secret: &str) -> Result<(Option<u64>, Option<u64>)> {
    let mut user_token = env("TWITCH_USER_ACCESS_TOKEN").ok_or_else(|| anyhow!("no user token"))?;
    let cached = BROADCASTER.lock().clone();
    let bid = match cached {
        Some(b) => b,
        None => {
            let (_, d) = helix(&format!("https://api.twitch.tv/helix/users?login={}", urlencoding::encode(channel)), id, &user_token).await?;
            let b = d["data"][0]["id"].as_str().ok_or_else(|| anyhow!("channel not found"))?.to_string();
            *BROADCASTER.lock() = Some(b.clone());
            b
        }
    };
    let furl = format!("https://api.twitch.tv/helix/channels/followers?broadcaster_id={bid}&first=1");
    let (mut s, mut d) = helix(&furl, id, &user_token).await?;
    if s == 401 {
        if let Some(rt) = env("TWITCH_USER_REFRESH_TOKEN") {
            let t = token_post(&[("client_id", id), ("client_secret", secret), ("refresh_token", &rt), ("grant_type", "refresh_token")]).await?;
            user_token = t["access_token"].as_str().unwrap_or("").to_string();
            env_update(&[("TWITCH_USER_ACCESS_TOKEN", &user_token), ("TWITCH_USER_REFRESH_TOKEN", t["refresh_token"].as_str().unwrap_or(&rt))])?;
            (s, d) = helix(&furl, id, &user_token).await?;
        }
    }
    let followers = (s == 200).then(|| d["total"].as_u64()).flatten();
    // 403s on non-affiliate channels - expected, not an error
    let subs = match helix(&format!("https://api.twitch.tv/helix/subscriptions?broadcaster_id={bid}&first=1"), id, &user_token).await {
        Ok((200, d)) => d["total"].as_u64(),
        _ => None,
    };
    Ok((followers, subs))
}

pub async fn collect() -> Value {
    let (Some(id), Some(secret), Some(channel)) = (env("TWITCH_CLIENT_ID"), env("TWITCH_CLIENT_SECRET"), env("TWITCH_CHANNEL")) else {
        return payload("twitch", "not_configured", json!({}));
    };
    let result: Result<Value> = async {
        let tok = app_token(&id, &secret).await?;
        let (s, d) = helix(&format!("https://api.twitch.tv/helix/streams?user_login={}", urlencoding::encode(&channel)), &id, &tok).await?;
        if s != 200 {
            return Err(anyhow!(d["message"].as_str().unwrap_or("twitch streams request failed").to_string()));
        }
        let stream = d["data"].get(0).cloned();
        let (followers, subs) = follow_info(&channel, &id, &secret).await.unwrap_or((None, None));
        let mut m = json!({ "channel": channel, "connected": env("TWITCH_USER_ACCESS_TOKEN").is_some(), "followers": followers, "subs": subs });
        if let Some(st) = &stream {
            m["title"] = st["title"].clone();
            m["category"] = st["game_name"].clone();
            m["viewers"] = st["viewer_count"].clone();
            m["started_at"] = st["started_at"].clone();
        }
        Ok(json!({ "state": if stream.is_some() { "live" } else { "offline" }, "metrics": m }))
    }
    .await;
    match result {
        Ok(v) => payload("twitch", v["state"].as_str().unwrap(), v["metrics"].clone()),
        Err(e) => payload("twitch", "error", json!({ "error": e.to_string() })),
    }
}

pub async fn action(name: &str, _args: &[Value]) -> Result<Value> {
    match name {
        "connectUserAuth" => {
            connect_user_auth().await?;
            Ok(Value::Null)
        }
        _ => super::unknown_action(name),
    }
}
