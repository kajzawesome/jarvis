//! Deadlines + job applications + the shared task list, all in
//! productivity/data.json (todo and quick-capture read/write the same file).
use crate::util::{arg, arg_i64, arg_str, err_payload, node_dir, obj_str, payload, read_json, write_json};
use anyhow::Result;
use serde_json::{json, Value};

pub const APPLICATION_STATUSES: &[&str] = &["applied", "oa", "phone_screen", "onsite", "offer", "rejected"];

pub fn data_path() -> std::path::PathBuf {
    node_dir("productivity").join("data.json")
}

pub fn read() -> Result<Value> {
    let mut d = read_json(&data_path())?;
    for key in ["tasks", "deadlines", "applications"] {
        if !d[key].is_array() {
            d[key] = json!([]);
        }
    }
    Ok(d)
}

pub fn write(d: &Value) -> Result<()> {
    write_json(&data_path(), d)
}

/// Older tasks only carry `done: bool` - treat those as todo/done.
pub fn task_status(t: &Value) -> String {
    match t["status"].as_str() {
        Some(s @ ("todo" | "in_progress" | "done")) => s.to_string(),
        _ => if t["done"].as_bool().unwrap_or(false) { "done".into() } else { "todo".into() },
    }
}

pub fn deadlines_with_days(d: &Value) -> Vec<Value> {
    let today = chrono::Local::now().date_naive();
    let mut out: Vec<Value> = d["deadlines"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|mut x| {
            let days = x["due"]
                .as_str()
                .and_then(|s| chrono::NaiveDate::parse_from_str(&s[..s.len().min(10)], "%Y-%m-%d").ok())
                .map(|due| (due - today).num_days())
                .unwrap_or(9999);
            x["daysLeft"] = json!(days);
            x
        })
        .collect();
    out.sort_by_key(|x| x["daysLeft"].as_i64().unwrap_or(9999));
    out
}

pub async fn collect() -> Value {
    let d = match read() {
        Ok(d) => d,
        Err(e) => return err_payload("productivity", e),
    };
    let applications: Vec<Value> = d["applications"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let mut a = a.clone();
            a["index"] = json!(i);
            a
        })
        .collect();
    let open = d["tasks"].as_array().unwrap().iter().filter(|t| task_status(t) != "done").count();
    payload(
        "productivity",
        "ok",
        json!({ "deadlines": deadlines_with_days(&d), "applications": applications, "openTaskCount": open, "applicationStatuses": APPLICATION_STATUSES }),
    )
}

pub fn add_deadline(title: &str, due: &str, course: &str) -> Result<()> {
    if title.is_empty() || due.is_empty() {
        return Ok(());
    }
    let mut d = read()?;
    d["deadlines"].as_array_mut().unwrap().push(json!({ "title": title, "due": due, "course": course }));
    write(&d)
}

pub async fn action(name: &str, args: &[Value]) -> Result<Value> {
    match name {
        "addDeadline" => {
            let a = arg(args, 0);
            add_deadline(&obj_str(a, "title"), &obj_str(a, "due"), &obj_str(a, "course"))?;
        }
        "addApplication" => {
            let a = arg(args, 0);
            let (company, role) = (obj_str(a, "company"), obj_str(a, "role"));
            if !company.is_empty() && !role.is_empty() {
                let status = obj_str(a, "status");
                let status = if APPLICATION_STATUSES.contains(&status.as_str()) { status } else { "applied".into() };
                let mut d = read()?;
                d["applications"].as_array_mut().unwrap().push(json!({
                    "company": company, "role": role, "status": status,
                    "applied": chrono::Local::now().format("%Y-%m-%d").to_string(),
                }));
                write(&d)?;
            }
        }
        "setApplicationStatus" => {
            let (i, status) = (arg_i64(args, 0) as usize, arg_str(args, 1));
            if APPLICATION_STATUSES.contains(&status.as_str()) {
                let mut d = read()?;
                if let Some(a) = d["applications"].get_mut(i) {
                    a["status"] = json!(status);
                    write(&d)?;
                }
            }
        }
        _ => return super::unknown_action(name),
    }
    Ok(Value::Null)
}
