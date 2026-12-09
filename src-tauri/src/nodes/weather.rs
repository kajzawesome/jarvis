//! Current conditions from Open-Meteo for the IP-geolocated city.
use crate::util::{err_payload, payload, HTTP};
use anyhow::{anyhow, Result};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::{json, Value};

#[derive(Clone)]
pub struct Location {
    pub lat: f64,
    pub lon: f64,
    pub place: String,
}

static LOCATION: Lazy<Mutex<Option<Location>>> = Lazy::new(|| Mutex::new(None));

/// Cached for the process lifetime - shared with weather-alerts.
pub async fn geolocate() -> Option<Location> {
    if let Some(l) = LOCATION.lock().clone() {
        return Some(l);
    }
    let mut found = None;
    if let Ok(r) = HTTP.get("http://ip-api.com/json/").send().await {
        if let Ok(d) = r.json::<Value>().await {
            if d["status"] == "success" {
                found = Some(Location {
                    lat: d["lat"].as_f64().unwrap_or(0.0),
                    lon: d["lon"].as_f64().unwrap_or(0.0),
                    place: format!("{}, {}", d["city"].as_str().unwrap_or(""), d["regionName"].as_str().unwrap_or("")),
                });
            }
        }
    }
    if found.is_none() {
        if let Ok(r) = HTTP.get("https://ipapi.co/json/").send().await {
            if let Ok(d) = r.json::<Value>().await {
                if d.get("error").is_none() {
                    found = Some(Location {
                        lat: d["latitude"].as_f64().unwrap_or(0.0),
                        lon: d["longitude"].as_f64().unwrap_or(0.0),
                        place: format!("{}, {}", d["city"].as_str().unwrap_or(""), d["region"].as_str().unwrap_or("")),
                    });
                }
            }
        }
    }
    *LOCATION.lock() = found.clone();
    found
}

fn condition(code: i64) -> &'static str {
    match code {
        0 => "Clear",
        1 => "Mostly clear",
        2 => "Partly cloudy",
        3 => "Overcast",
        45 | 48 => "Fog",
        51 => "Light drizzle",
        53 => "Drizzle",
        55 => "Heavy drizzle",
        61 => "Light rain",
        63 => "Rain",
        65 => "Heavy rain",
        71 => "Light snow",
        73 => "Snow",
        75 => "Heavy snow",
        80 | 81 => "Rain showers",
        82 => "Violent showers",
        85 | 86 => "Snow showers",
        95 => "Thunderstorm",
        96 | 99 => "Thunderstorm + hail",
        _ => "Unknown",
    }
}

async fn fetch(loc: &Location) -> Result<Value> {
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={}&longitude={}&current=temperature_2m,weather_code,wind_speed_10m,relative_humidity_2m&temperature_unit=fahrenheit&wind_speed_unit=mph",
        loc.lat, loc.lon
    );
    let d: Value = HTTP.get(url).send().await?.json().await?;
    let c = d.get("current").ok_or_else(|| anyhow!("no current conditions"))?;
    Ok(json!({
        "place": loc.place,
        "temp_f": c["temperature_2m"].as_f64().unwrap_or(0.0).round(),
        "condition": condition(c["weather_code"].as_i64().unwrap_or(-1)),
        "humidity_pct": c["relative_humidity_2m"],
        "wind_mph": c["wind_speed_10m"].as_f64().unwrap_or(0.0).round(),
    }))
}

pub async fn collect() -> Value {
    let Some(loc) = geolocate().await else {
        return err_payload("weather", "could not determine location");
    };
    match fetch(&loc).await {
        Ok(m) => payload("weather", "ok", m),
        Err(e) => err_payload("weather", e),
    }
}

pub async fn action(name: &str, _args: &[Value]) -> Result<Value> {
    super::unknown_action(name)
}

/// Daily forecast (up to 16 days) plus the next 24 hours in 3-hour steps,
/// for the user's location or a named place. Used by the weather_forecast tool.
pub async fn forecast(place: Option<&str>, days: i64) -> Result<Value> {
    let loc = match place.map(str::trim).filter(|p| !p.is_empty()) {
        Some(name) => {
            let g: Value = HTTP
                .get("https://geocoding-api.open-meteo.com/v1/search")
                .query(&[("name", name), ("count", "1")])
                .send()
                .await?
                .json()
                .await?;
            let r = g["results"].get(0).ok_or_else(|| anyhow!("couldn't find a place called {name}"))?;
            Location {
                lat: r["latitude"].as_f64().unwrap_or(0.0),
                lon: r["longitude"].as_f64().unwrap_or(0.0),
                place: format!("{}, {}", r["name"].as_str().unwrap_or(name), r["admin1"].as_str().or(r["country"].as_str()).unwrap_or("")),
            }
        }
        None => geolocate().await.ok_or_else(|| anyhow!("could not determine location"))?,
    };
    let days = days.clamp(1, 16);
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={}&longitude={}&daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,precipitation_sum,wind_speed_10m_max,sunrise,sunset&hourly=temperature_2m,weather_code,precipitation_probability&forecast_days={days}&forecast_hours=24&temperature_unit=fahrenheit&wind_speed_unit=mph&precipitation_unit=inch&timezone=auto",
        loc.lat, loc.lon
    );
    let d: Value = HTTP.get(url).send().await?.json().await?;
    let dl = &d["daily"];
    let n = dl["time"].as_array().map(|a| a.len()).unwrap_or(0);
    let daily: Vec<Value> = (0..n)
        .map(|i| {
            json!({
                "date": dl["time"][i],
                "condition": condition(dl["weather_code"][i].as_i64().unwrap_or(-1)),
                "high_f": dl["temperature_2m_max"][i].as_f64().map(f64::round),
                "low_f": dl["temperature_2m_min"][i].as_f64().map(f64::round),
                "rain_chance_pct": dl["precipitation_probability_max"][i],
                "precip_in": dl["precipitation_sum"][i],
                "wind_max_mph": dl["wind_speed_10m_max"][i].as_f64().map(f64::round),
                "sunrise": dl["sunrise"][i],
                "sunset": dl["sunset"][i],
            })
        })
        .collect();
    let hl = &d["hourly"];
    let hn = hl["time"].as_array().map(|a| a.len()).unwrap_or(0);
    let next_24h: Vec<Value> = (0..hn)
        .step_by(3)
        .map(|i| {
            json!({
                "time": hl["time"][i],
                "temp_f": hl["temperature_2m"][i].as_f64().map(f64::round),
                "condition": condition(hl["weather_code"][i].as_i64().unwrap_or(-1)),
                "rain_chance_pct": hl["precipitation_probability"][i],
            })
        })
        .collect();
    Ok(json!({ "place": loc.place, "daily": daily, "next_24h": next_24h }))
}
