//! Spotify now-playing + playback controls (Web API, user OAuth).
use crate::util::{arg, arg_str, env, env_update, payload, HTTP};
use anyhow::{anyhow, Result};
use base64::Engine;
use reqwest::Method;
use serde_json::{json, Value};

const PORT: u16 = 17564;
// playlist-read-* lets "play my <name> playlist" find the user's own
// (including private) playlists; tokens from before this need a reconnect.
const SCOPES: &str = "user-read-currently-playing user-read-playback-state user-modify-playback-state playlist-read-private playlist-read-collaborative";

fn redirect() -> String {
    format!("http://127.0.0.1:{PORT}/callback")
}

fn basic(id: &str, secret: &str) -> String {
    format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{id}:{secret}")))
}

async fn token_request(form: &[(&str, &str)]) -> Result<Value> {
    let (id, secret) = (env("SPOTIFY_CLIENT_ID").unwrap_or_default(), env("SPOTIFY_CLIENT_SECRET").unwrap_or_default());
    let res = HTTP.post("https://accounts.spotify.com/api/token").header("Authorization", basic(&id, &secret)).form(form).send().await?;
    let ok = res.status().is_success();
    let d: Value = res.json().await?;
    if !ok {
        return Err(anyhow!(d["error_description"].as_str().unwrap_or("spotify token request failed").to_string()));
    }
    Ok(d)
}

pub async fn connect_account() -> Result<()> {
    let id = env("SPOTIFY_CLIENT_ID").ok_or_else(|| anyhow!("set SPOTIFY_CLIENT_ID/SECRET in .env first"))?;
    env("SPOTIFY_CLIENT_SECRET").ok_or_else(|| anyhow!("set SPOTIFY_CLIENT_ID/SECRET in .env first"))?;
    let url = format!(
        "https://accounts.spotify.com/authorize?client_id={id}&response_type=code&redirect_uri={}&scope={}",
        urlencoding::encode(&redirect()),
        urlencoding::encode(SCOPES)
    );
    let code = super::oauth::wait_for_code(PORT, &url, "Spotify").await?;
    let t = token_request(&[("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", &redirect())]).await?;
    env_update(&[
        ("SPOTIFY_ACCESS_TOKEN", t["access_token"].as_str().unwrap_or("")),
        ("SPOTIFY_REFRESH_TOKEN", t["refresh_token"].as_str().unwrap_or("")),
    ])
}

/// Authed request with one refresh-and-retry on 401.
async fn api(method: Method, path: &str) -> Result<reqwest::Response> {
    if env("SPOTIFY_CLIENT_ID").is_none() || env("SPOTIFY_CLIENT_SECRET").is_none() {
        return Err(anyhow!("not_configured"));
    }
    let token = env("SPOTIFY_ACCESS_TOKEN").ok_or_else(|| anyhow!("not_connected"))?;
    let send = |tok: String| HTTP.request(method.clone(), format!("https://api.spotify.com/v1{path}")).bearer_auth(tok).header("Content-Length", "0").send();
    let mut res = send(token).await?;
    if res.status().as_u16() == 401 {
        let refresh = env("SPOTIFY_REFRESH_TOKEN").unwrap_or_default();
        let t = token_request(&[("grant_type", "refresh_token"), ("refresh_token", &refresh)]).await?;
        let access = t["access_token"].as_str().unwrap_or("").to_string();
        let new_refresh = t["refresh_token"].as_str().map(String::from).unwrap_or(refresh);
        env_update(&[("SPOTIFY_ACCESS_TOKEN", &access), ("SPOTIFY_REFRESH_TOKEN", &new_refresh)])?;
        res = send(access).await?;
    }
    Ok(res)
}

/// Like api(), with a JSON body (for /me/player/play with a context/uris).
async fn api_json(method: Method, path: &str, body: &Value) -> Result<reqwest::Response> {
    let token = env("SPOTIFY_ACCESS_TOKEN").ok_or_else(|| anyhow!("not_connected"))?;
    let send = |tok: String| HTTP.request(method.clone(), format!("https://api.spotify.com/v1{path}")).bearer_auth(tok).json(body).send();
    let mut res = send(token).await?;
    if res.status().as_u16() == 401 {
        // let api() do the refresh dance, then retry with the new token
        let _ = api(Method::GET, "/me").await?;
        res = send(env("SPOTIFY_ACCESS_TOKEN").unwrap_or_default()).await?;
    }
    Ok(res)
}

async fn get_json(path: &str) -> Result<Value> {
    let res = api(Method::GET, path).await?;
    let s = res.status().as_u16();
    if !(200..300).contains(&s) {
        return Err(anyhow!("spotify {path} returned {s}"));
    }
    Ok(res.json().await?)
}

fn norm(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric() || *c == ' ').collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Start playback of `body` ({context_uri} or {uris}); if no device is
/// active, hand it to the first available one (e.g. the closed-but-running
/// desktop app).
async fn start_playback(body: &Value) -> Result<()> {
    let res = api_json(Method::PUT, "/me/player/play", body).await?;
    let s = res.status().as_u16();
    if (200..300).contains(&s) {
        return Ok(());
    }
    if s == 404 {
        let devices = get_json("/me/player/devices").await?;
        if let Some(id) = devices["devices"].as_array().and_then(|d| d.first()).and_then(|d| d["id"].as_str()) {
            let res = api_json(Method::PUT, &format!("/me/player/play?device_id={id}"), body).await?;
            if res.status().is_success() {
                return Ok(());
            }
        }
        return Err(anyhow!("no Spotify device is available - open Spotify on this PC or your phone first"));
    }
    if s == 403 {
        return Err(anyhow!("Spotify refused (403) - playback control needs Spotify Premium"));
    }
    Err(anyhow!("Spotify play failed ({s})"))
}

/// "Play my gym playlist" / "play Bohemian Rhapsody" / "play some Daft Punk".
/// kind: playlist | track | album | artist | any. Playlists check the
/// user's own library first, then all of Spotify.
pub async fn play_search(query: &str, kind: &str) -> Result<String> {
    let q = norm(query.trim_end_matches(" playlist"));
    if q.is_empty() {
        return Err(anyhow!("what should I play?"));
    }
    if kind == "playlist" || kind == "any" {
        let mut own_err = None;
        let mut path = "/me/playlists?limit=50".to_string();
        for _page in 0..4 {
            match get_json(&path).await {
                Ok(page) => {
                    let items = page["items"].as_array().cloned().unwrap_or_default();
                    let hit = items.iter().find(|p| p["name"].as_str().map(|n| norm(n) == q).unwrap_or(false)).or_else(|| {
                        items.iter().find(|p| p["name"].as_str().map(|n| { let n = norm(n); n.contains(&q) || q.contains(&n) && n.len() > 2 }).unwrap_or(false))
                    });
                    if let Some(p) = hit {
                        start_playback(&json!({ "context_uri": p["uri"] })).await?;
                        return Ok(format!("playing your playlist {}", p["name"].as_str().unwrap_or("")));
                    }
                    match page["next"].as_str() {
                        Some(next) => path = next.trim_start_matches("https://api.spotify.com/v1").to_string(),
                        None => break,
                    }
                }
                Err(e) => {
                    own_err = Some(e);
                    break;
                }
            }
        }
        if kind == "playlist" {
            let found = get_json(&format!("/search?type=playlist&limit=5&q={}", urlencoding::encode(&q))).await?;
            if let Some(p) = found["playlists"]["items"].as_array().into_iter().flatten().find(|p| !p.is_null()) {
                start_playback(&json!({ "context_uri": p["uri"] })).await?;
                let note = if own_err.is_some() { " (reconnect Spotify in its widget so I can search your own playlists)" } else { "" };
                return Ok(format!("playing the playlist {} by {}{note}", p["name"].as_str().unwrap_or(""), p["owner"]["display_name"].as_str().unwrap_or("someone")));
            }
            return Err(anyhow!("couldn't find a playlist called {query}"));
        }
    }
    let t = match kind { "album" => "album", "artist" => "artist", "track" => "track", _ => "track" };
    let found = get_json(&format!("/search?type={t}&limit=1&q={}", urlencoding::encode(&q))).await?;
    let item = found[format!("{t}s")]["items"].as_array().and_then(|a| a.first()).cloned().ok_or_else(|| anyhow!("nothing on Spotify matches {query}"))?;
    let name = item["name"].as_str().unwrap_or("").to_string();
    let by = item["artists"].as_array().and_then(|a| a.first()).and_then(|a| a["name"].as_str()).unwrap_or("").to_string();
    if t == "track" {
        start_playback(&json!({ "uris": [item["uri"]] })).await?;
        Ok(format!("playing {name} by {by}"))
    } else {
        start_playback(&json!({ "context_uri": item["uri"] })).await?;
        Ok(if t == "artist" { format!("playing {name}") } else { format!("playing the album {name} by {by}") })
    }
}

async fn control(method: Method, path: &str, what: &str) -> Result<Value> {
    let res = api(method, path).await?;
    let s = res.status().as_u16();
    if s == 404 {
        return Err(anyhow!("{what} failed - no active Spotify device (open Spotify and start playback somewhere first)"));
    }
    if !(200..300).contains(&s) {
        return Err(anyhow!("{what} failed ({s})"));
    }
    Ok(Value::Null)
}

pub async fn set_volume(pct: i64) -> Result<Value> {
    control(Method::PUT, &format!("/me/player/volume?volume_percent={pct}"), "volume").await
}

pub async fn command(cmd: &str) -> Result<Value> {
    match cmd {
        "play" => control(Method::PUT, "/me/player/play", "play").await,
        "pause" => control(Method::PUT, "/me/player/pause", "pause").await,
        "next" => control(Method::POST, "/me/player/next", "skip").await,
        "previous" => control(Method::POST, "/me/player/previous", "go back").await,
        "shuffle_on" => control(Method::PUT, "/me/player/shuffle?state=true", "shuffle").await,
        "shuffle_off" => control(Method::PUT, "/me/player/shuffle?state=false", "shuffle").await,
        "repeat_track" => control(Method::PUT, "/me/player/repeat?state=track", "repeat").await,
        "repeat_off" => control(Method::PUT, "/me/player/repeat?state=off", "repeat").await,
        other => Err(anyhow!("unknown spotify command {other}")),
    }
}

pub async fn collect() -> Value {
    if env("SPOTIFY_CLIENT_ID").is_none() || env("SPOTIFY_CLIENT_SECRET").is_none() {
        return payload("spotify", "not_configured", json!({}));
    }
    if env("SPOTIFY_ACCESS_TOKEN").is_none() {
        return payload("spotify", "not_connected", json!({}));
    }
    let res = match api(Method::GET, "/me/player").await {
        Ok(r) => r,
        Err(e) => return payload("spotify", "error", json!({ "error": e.to_string() })),
    };
    if res.status().as_u16() == 204 {
        return payload("spotify", "idle", json!({}));
    }
    if !res.status().is_success() {
        return payload("spotify", "error", json!({ "error": format!("spotify API returned {}", res.status().as_u16()) }));
    }
    let d: Value = res.json().await.unwrap_or_default();
    let item = &d["item"];
    if item.is_null() {
        return payload("spotify", "idle", json!({}));
    }
    let artists = item["artists"].as_array().map(|a| a.iter().filter_map(|x| x["name"].as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
    payload(
        "spotify",
        if d["is_playing"] == true { "playing" } else { "paused" },
        json!({
            "track": item["name"], "artist": artists, "album": item["album"]["name"],
            "progressMs": d["progress_ms"], "durationMs": item["duration_ms"],
            "shuffle": d["shuffle_state"] == true, "repeat": d["repeat_state"],
        }),
    )
}

pub async fn action(name: &str, args: &[Value]) -> Result<Value> {
    match name {
        "connectAccount" => {
            connect_account().await?;
            Ok(Value::Null)
        }
        "play" | "pause" | "next" | "previous" => command(name).await,
        "setShuffle" => {
            let on = arg(args, 0).as_bool().unwrap_or(false);
            control(Method::PUT, &format!("/me/player/shuffle?state={on}"), "shuffle").await
        }
        "cycleRepeat" => {
            let next = match arg_str(args, 0).as_str() {
                "off" => "context",
                "context" => "track",
                _ => "off",
            };
            control(Method::PUT, &format!("/me/player/repeat?state={next}"), "repeat").await?;
            Ok(json!(next))
        }
        _ => super::unknown_action(name),
    }
}
