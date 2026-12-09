//! Kanban view over productivity/data.json's `tasks`.
use super::productivity::{read, task_status, write};
use crate::util::{arg_i64, arg_str, err_payload, payload};
use anyhow::Result;
use serde_json::{json, Value};

pub async fn collect() -> Value {
    let d = match read() {
        Ok(d) => d,
        Err(e) => return err_payload("todo", e),
    };
    let tasks: Vec<Value> = d["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let mut t = t.clone();
            t["status"] = json!(task_status(&t));
            t["index"] = json!(i);
            t
        })
        .collect();
    let by = |s: &str| tasks.iter().filter(|t| t["status"] == s).cloned().collect::<Vec<_>>();
    payload("todo", "ok", json!({ "todo": by("todo"), "inProgress": by("in_progress"), "done": by("done") }))
}

pub async fn action(name: &str, args: &[Value]) -> Result<Value> {
    match name {
        "setStatus" => {
            let (i, status) = (arg_i64(args, 0) as usize, arg_str(args, 1));
            if ["todo", "in_progress", "done"].contains(&status.as_str()) {
                let mut d = read()?;
                if let Some(t) = d["tasks"].get_mut(i) {
                    t["status"] = json!(status);
                    if let Some(o) = t.as_object_mut() {
                        o.remove("done");
                    }
                    write(&d)?;
                }
            }
            Ok(Value::Null)
        }
        _ => super::unknown_action(name),
    }
}
