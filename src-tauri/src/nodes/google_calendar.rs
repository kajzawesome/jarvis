//! Google Calendar: next ~6 weeks of events, plus quick event creation.
use crate::util::{arg, env, env_update, obj_str, payload, HTTP};
use anyhow::{anyhow, Result};
use chrono::{Duration, Local, NaiveDate, NaiveTime, TimeZone, Utc};
use serde_json::{json, Value};

const PORT: u16 = 17565;
const SCOPE: &str = "https://www.googleapis.com/auth/calendar.events";

fn redirect() -> String {
    format!("http://127.0.0.1:{PORT}")
}

fn creds() -> Option<(String, String)> {
    Some((env("GOOGLE_CLIENT_ID")?, env("GOOGLE_CLIENT_SECRET")?))
}

async fn token(form: &[(&str, &str)]) -> Result<Value> {
    let res = HTTP.post("https://oauth2.googleapis.com/token").form(form).send().await?;
    let ok = res.status().is_success();
    let d: Value = res.json().await?;
    if !ok {
        return Err(anyhow!(d["error_description"].as_str().unwrap_or("google token request failed").to_string()));
    }
    Ok(d)
}

pub async fn connect_account() -> Result<()> {
    let (id, secret) = creds().ok_or_else(|| anyhow!("set GOOGLE_CLIENT_ID/SECRET in .env first"))?;
    let url = format!(
        "https://accounts.google.com/o/oauth2/v2/auth?client_id={id}&redirect_uri={}&response_type=code&scope={}&access_type=offline&prompt=consent",
        urlencoding::encode(&redirect()),
        urlencoding::encode(SCOPE)
    );
    let code = super::oauth::wait_for_code(PORT, &url, "Google").await?;
    let r = redirect();
    let t = token(&[("client_id", &id), ("client_secret", &secret), ("code", &code), ("grant_type", "authorization_code"), ("redirect_uri", &r)]).await?;
    env_update(&[
        ("GOOGLE_ACCESS_TOKEN", t["access_token"].as_str().unwrap_or("")),
        ("GOOGLE_REFRESH_TOKEN", t["refresh_token"].as_str().unwrap_or("")),
    ])
}

async fn refresh() -> Result<String> {
    let (id, secret) = creds().ok_or_else(|| anyhow!("not configured"))?;
    let rt = env("GOOGLE_REFRESH_TOKEN").unwrap_or_default();
    let t = token(&[("client_id", &id), ("client_secret", &secret), ("refresh_token", &rt), ("grant_type", "refresh_token")]).await?;
    let access = t["access_token"].as_str().unwrap_or("").to_string();
    env_update(&[("GOOGLE_ACCESS_TOKEN", &access)])?;
    Ok(access)
}

async fn authed(build: impl Fn(&str) -> reqwest::RequestBuilder) -> Result<reqwest::Response> {
    let tok = env("GOOGLE_ACCESS_TOKEN").ok_or_else(|| anyhow!("not connected"))?;
    let mut res = build(&tok).send().await?;
    if res.status().as_u16() == 401 {
        let tok = refresh().await?;
        res = build(&tok).send().await?;
    }
    Ok(res)
}

pub async fn events() -> Result<Vec<Value>> {
    let now = Utc::now();
    let url = format!(
        "https://www.googleapis.com/calendar/v3/calendars/primary/events?timeMin={}&timeMax={}&maxResults=100&singleEvents=true&orderBy=startTime",
        urlencoding::encode(&now.to_rfc3339()),
        urlencoding::encode(&(now + Duration::days(42)).to_rfc3339())
    );
    let res = authed(|t| HTTP.get(&url).bearer_auth(t)).await?;
    if !res.status().is_success() {
        return Err(anyhow!("google calendar API returned {}", res.status().as_u16()));
    }
    let d: Value = res.json().await?;
    Ok(d["items"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|e| {
            let start = e["start"]["dateTime"].as_str().or(e["start"]["date"].as_str());
            json!({ "title": e["summary"].as_str().unwrap_or("(no title)"), "start": start, "allDay": e["start"]["date"].is_string() && !e["start"]["dateTime"].is_string() })
        })
        .collect())
}

pub async fn add_event(title: &str, date: &str, time: Option<&str>, all_day: bool) -> Result<()> {
    creds().ok_or_else(|| anyhow!("not configured"))?;
    let day = NaiveDate::parse_from_str(date, "%Y-%m-%d")?;
    let body = match (all_day, time.filter(|t| !t.is_empty())) {
        (false, Some(t)) => {
            let t = NaiveTime::parse_from_str(t, "%H:%M")?;
            let start = Local.from_local_datetime(&day.and_time(t)).single().ok_or_else(|| anyhow!("bad local time"))?;
            let end = start + Duration::hours(1);
            json!({ "summary": title, "start": { "dateTime": start.to_rfc3339() }, "end": { "dateTime": end.to_rfc3339() } })
        }
        // all-day end date is exclusive
        _ => json!({ "summary": title, "start": { "date": date }, "end": { "date": (day + Duration::days(1)).format("%Y-%m-%d").to_string() } }),
    };
    let url = "https://www.googleapis.com/calendar/v3/calendars/primary/events";
    let res = authed(|t| HTTP.post(url).bearer_auth(t).json(&body)).await?;
    if !res.status().is_success() {
        let s = res.status().as_u16();
        let d: Value = res.json().await.unwrap_or_default();
        return Err(anyhow!(d["error"]["message"].as_str().map(String::from).unwrap_or_else(|| format!("insert failed ({s})"))));
    }
    Ok(())
}

pub async fn collect() -> Value {
    if creds().is_none() {
        return payload("google-calendar", "not_configured", json!({}));
    }
    if env("GOOGLE_ACCESS_TOKEN").is_none() {
        return payload("google-calendar", "not_connected", json!({}));
    }
    match events().await {
        Ok(ev) => payload("google-calendar", "ok", json!({ "events": ev })),
        Err(e) => payload("google-calendar", "error", json!({ "error": e.to_string() })),
    }
}

pub async fn action(name: &str, args: &[Value]) -> Result<Value> {
    match name {
        "connectAccount" => connect_account().await?,
        "addEvent" => {
            let a = arg(args, 0);
            let time = obj_str(a, "time");
            add_event(&obj_str(a, "title"), &obj_str(a, "date"), Some(time.as_str()), a["allDay"].as_bool().unwrap_or(false)).await?;
        }
        _ => return super::unknown_action(name),
    }
    Ok(Value::Null)
}
