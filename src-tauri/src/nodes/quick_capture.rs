//! One-line task capture straight into the shared task list.
use super::productivity::{read, task_status, write};
use crate::util::{arg_str, err_payload, payload};
use anyhow::Result;
use serde_json::{json, Value};

pub fn capture(text: &str) -> Result<()> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(());
    }
    let mut d = read()?;
    d["tasks"].as_array_mut().unwrap().push(json!({ "text": text, "status": "todo" }));
    write(&d)
}

pub async fn collect() -> Value {
    match read() {
        Ok(d) => {
            let open = d["tasks"].as_array().unwrap().iter().filter(|t| task_status(t) != "done").count();
            payload("quick-capture", "ok", json!({ "openCount": open }))
        }
        Err(e) => err_payload("quick-capture", e),
    }
}

pub async fn action(name: &str, args: &[Value]) -> Result<Value> {
    match name {
        "capture" => {
            capture(&arg_str(args, 0))?;
            Ok(Value::Null)
        }
        _ => super::unknown_action(name),
    }
}
