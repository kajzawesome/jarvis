//! USD -> BRL from frankfurter.app, with 7-day change.
use crate::util::{err_payload, payload, HTTP};
use anyhow::{anyhow, Result};
use serde_json::{json, Value};

const BASE: &str = "USD";
const TARGET: &str = "BRL";

async fn fetch() -> Result<Value> {
    let week_ago = (chrono::Utc::now() - chrono::Duration::days(7)).format("%Y-%m-%d").to_string();
    let (cur, prev) = tokio::join!(
        HTTP.get(format!("https://api.frankfurter.app/latest?base={BASE}&symbols={TARGET}")).send(),
        HTTP.get(format!("https://api.frankfurter.app/{week_ago}?base={BASE}&symbols={TARGET}")).send()
    );
    let cur: Value = cur?.json().await?;
    let prev: Value = prev?.json().await?;
    let rate = cur["rates"][TARGET].as_f64().ok_or_else(|| anyhow!("no rate"))?;
    let change = prev["rates"][TARGET].as_f64().map(|p| (((rate - p) / p) * 100.0 * 100.0).round() / 100.0);
    Ok(json!({ "rate": rate, "inverse": 1.0 / rate, "date": cur["date"], "change_pct_7d": change }))
}

pub async fn collect() -> Value {
    match fetch().await {
        Ok(m) => payload("exchange-rate", "ok", m),
        Err(e) => err_payload("exchange-rate", e),
    }
}

pub async fn action(name: &str, _args: &[Value]) -> Result<Value> {
    super::unknown_action(name)
}
