//! Active US National Weather Service alerts for the current location.
use crate::util::{err_payload, payload, HTTP};
use anyhow::Result;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashSet;

static KNOWN: Lazy<Mutex<(bool, HashSet<String>)>> = Lazy::new(|| Mutex::new((true, HashSet::new())));

pub async fn collect() -> Value {
    let Some(loc) = super::weather::geolocate().await else {
        return err_payload("weather-alerts", "could not determine location");
    };
    let url = format!("https://api.weather.gov/alerts/active?point={},{}", loc.lat, loc.lon);
    let res = match HTTP.get(url).header("Accept", "application/geo+json").send().await {
        Ok(r) => r,
        Err(e) => return err_payload("weather-alerts", e),
    };
    if !res.status().is_success() {
        // NWS is US-only: outside the US this is "not applicable", not an error.
        return payload("weather-alerts", "unavailable", json!({}));
    }
    let data: Value = match res.json().await {
        Ok(d) => d,
        Err(e) => return err_payload("weather-alerts", e),
    };
    let alerts: Vec<Value> = data["features"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|f| {
            let p = &f["properties"];
            json!({ "id": f["id"], "event": p["event"], "headline": p["headline"], "severity": p["severity"], "expires": p["expires"] })
        })
        .collect();
    let mut known = KNOWN.lock();
    let new_alerts: Vec<Value> = if known.0 {
        vec![]
    } else {
        alerts.iter().filter(|a| !known.1.contains(a["id"].as_str().unwrap_or(""))).cloned().collect()
    };
    known.0 = false;
    known.1 = alerts.iter().filter_map(|a| a["id"].as_str().map(String::from)).collect();
    for a in &new_alerts {
        super::toast(&format!("WEATHER ALERT: {}", a["event"].as_str().unwrap_or("")), a["headline"].as_str().unwrap_or(""));
    }
    payload("weather-alerts", "ok", json!({ "alerts": alerts, "newAlerts": new_alerts }))
}

pub async fn action(name: &str, _args: &[Value]) -> Result<Value> {
    super::unknown_action(name)
}
