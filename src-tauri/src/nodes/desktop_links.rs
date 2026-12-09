//! App/folder/URL launcher tiles (desktop-links/links.json). Icons are the
//! pre-extracted green-duotone PNGs in desktop-links/icons, sent to the
//! widget as data URLs.
use crate::util::{arg, arg_i64, node_dir, obj_str, payload, powershell_file, read_json, write_json};
use anyhow::{anyhow, Result};
use base64::Engine;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::path::PathBuf;

static APPS: Lazy<Mutex<Option<Value>>> = Lazy::new(|| Mutex::new(None));

fn dir() -> PathBuf {
    node_dir("desktop-links")
}

fn links() -> Value {
    let mut v = read_json(&dir().join("links.json")).unwrap_or_else(|_| json!({ "links": [] }));
    if !v["links"].is_array() {
        v["links"] = json!([]);
    }
    v
}

fn icon_data_url(rel: &str) -> Option<String> {
    let bytes = std::fs::read(dir().join(rel)).ok()?;
    Some(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

fn slugify(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if s.is_empty() { "item".into() } else { s }
}

/// Split a .lnk-style argument string, honouring double quotes.
fn parse_args(s: &str) -> Vec<String> {
    let re = regex::Regex::new(r#""[^"]*"|\S+"#).unwrap();
    re.find_iter(s).map(|m| m.as_str().trim_matches('"').to_string()).collect()
}

pub async fn collect() -> Value {
    let v = links();
    let list: Vec<Value> = v["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            let mut l = l.clone();
            if let Some(rel) = l["icon"].as_str() {
                l["iconUrl"] = json!(icon_data_url(rel));
            }
            l
        })
        .collect();
    payload("desktop-links", "ok", json!({ "links": list }))
}

pub async fn action(name: &str, args: &[Value]) -> Result<Value> {
    match name {
        "launch" => {
            let i = arg_i64(args, 0) as usize;
            let v = links();
            let l = v["links"].get(i).ok_or_else(|| anyhow!("no such link"))?;
            let target = obj_str(l, "target");
            let a = obj_str(l, "args");
            if l["type"] != "url" && !a.is_empty() {
                // e.g. "MC Server" = powershell.exe -File start.ps1
                crate::util::spawn_detached(&target, &parse_args(&a))?;
            } else {
                crate::util::open_path(&target)?;
            }
            Ok(Value::Null)
        }
        "removeLink" => {
            let i = arg_i64(args, 0) as usize;
            let mut v = links();
            let arr = v["links"].as_array_mut().unwrap();
            if i < arr.len() {
                let removed = arr.remove(i);
                write_json(&dir().join("links.json"), &v)?;
                // keep migrate-from-desktop.ps1 from re-adding it
                let ex_path = dir().join("excluded.json");
                let mut ex = read_json(&ex_path).unwrap_or_else(|_| json!({ "targets": [] }));
                if !ex["targets"].is_array() {
                    ex["targets"] = json!([]);
                }
                let t = obj_str(&removed, "target");
                let list = ex["targets"].as_array_mut().unwrap();
                if !list.iter().any(|x| x.as_str().map(|s| s.eq_ignore_ascii_case(&t)).unwrap_or(false)) {
                    list.push(json!(t));
                }
                write_json(&ex_path, &ex)?;
            }
            Ok(Value::Null)
        }
        "addLink" => {
            let a = arg(args, 0);
            let (label, ty, target) = (obj_str(a, "label"), obj_str(a, "type"), obj_str(a, "target"));
            let ty = if ty.is_empty() {
                if PathBuf::from(&target).is_dir() { "folder".to_string() } else { "app".to_string() }
            } else {
                ty
            };
            let mut icon = Value::Null;
            if ty != "url" && PathBuf::from(&target).is_file() {
                let script = dir().join("extract-icon.ps1");
                let icons = dir().join("icons").to_string_lossy().to_string();
                if let Ok(out) = powershell_file(&script, &["-Source", &target, "-Slug", &slugify(&label), "-OutDir", &icons], 8000).await {
                    let rel = out.trim().to_string();
                    if !rel.is_empty() {
                        icon = json!(rel);
                    }
                }
            }
            let mut v = links();
            let args_v = a.get("args").cloned().filter(|x| !x.is_null()).unwrap_or(Value::Null);
            v["links"].as_array_mut().unwrap().push(json!({ "label": label, "type": ty, "target": target, "args": args_v, "icon": icon }));
            write_json(&dir().join("links.json"), &v)?;
            Ok(Value::Null)
        }
        "listInstalledApps" => {
            if let Some(a) = APPS.lock().clone() {
                return Ok(a);
            }
            let out = powershell_file(&dir().join("list-apps.ps1"), &[], 15000).await?;
            let v: Value = serde_json::from_str(out.trim())?;
            *APPS.lock() = Some(v.clone());
            Ok(v)
        }
        _ => super::unknown_action(name),
    }
}
