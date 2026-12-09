//! Clocks for a few zones. Edit ZONES to add more (IANA names).
use crate::util::payload;
use anyhow::Result;
use chrono::Utc;
use chrono_tz::Tz;
use serde_json::{json, Value};

const ZONES: &[(&str, &str)] = &[("BRAZIL", "America/Sao_Paulo")];

fn zone(label: &str, tz_name: &str) -> Value {
    let tz: Tz = tz_name.parse().unwrap_or(chrono_tz::UTC);
    let now = Utc::now().with_timezone(&tz);
    json!({ "label": label, "tz": tz_name, "time": now.format("%H:%M").to_string(), "date": now.format("%a, %b %-d").to_string() })
}

pub async fn collect() -> Value {
    let local = iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".into());
    let mut zones = vec![zone("HERE", &local)];
    zones.extend(ZONES.iter().map(|(l, t)| zone(l, t)));
    payload("world-clock", "ok", json!({ "zones": zones }))
}

pub async fn action(name: &str, _args: &[Value]) -> Result<Value> {
    super::unknown_action(name)
}
