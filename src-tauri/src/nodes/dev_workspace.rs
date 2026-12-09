//! Open VS Code windows + git state of recently opened project folders.
use crate::util::{arg_i64, arg_str, node_dir, payload, powershell_file, run};
use anyhow::Result;
use futures_util::future::join_all;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

async fn list_editor_windows() -> Vec<Value> {
    let script = node_dir("dev-workspace").join("list-editor-windows.ps1");
    match powershell_file(&script, &[], 8000).await {
        Ok(out) => match serde_json::from_str::<Value>(out.trim()) {
            Ok(Value::Array(a)) => a,
            Ok(v @ Value::Object(_)) => vec![v],
            _ => vec![],
        },
        Err(_) => vec![],
    }
}

fn decode_file_uri(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("file:///")?;
    Some(urlencoding::decode(rest).ok()?.replace('/', "\\"))
}

pub(crate) fn known_vscode_folders() -> Vec<String> {
    let appdata = std::env::var("APPDATA").unwrap_or_default();
    let p = PathBuf::from(appdata).join("Code").join("User").join("globalStorage").join("storage.json");
    let Ok(raw) = crate::util::read_json(&p) else { return vec![] };
    let mut uris: Vec<String> = Vec::new();
    let mut push = |v: &Value| {
        if let Some(s) = v.as_str() {
            if !uris.iter().any(|u| u == s) {
                uris.push(s.to_string());
            }
        }
    };
    push(&raw["windowsState"]["lastActiveWindow"]["folder"]);
    for w in raw["windowsState"]["openedWindows"].as_array().into_iter().flatten() {
        push(&w["folder"]);
    }
    for f in raw["backupWorkspaces"]["folders"].as_array().into_iter().flatten() {
        push(&f["folderUri"]);
    }
    uris.iter().filter_map(|u| decode_file_uri(u)).collect()
}

async fn git_status(repo: &Path) -> Option<Value> {
    if !repo.join(".git").exists() {
        return None;
    }
    let (branch, dirty) = tokio::join!(
        run("git", &["rev-parse", "--abbrev-ref", "HEAD"], Some(repo), 5000),
        run("git", &["status", "--porcelain"], Some(repo), 5000)
    );
    let branch = branch.ok()?.trim().to_string();
    let dirty = dirty.ok()?.lines().filter(|l| !l.trim().is_empty()).count();
    let (mut ahead, mut behind) = (0, 0);
    if let Ok(out) = run("git", &["rev-list", "--left-right", "--count", "HEAD...@{u}"], Some(repo), 5000).await {
        let n: Vec<i64> = out.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        ahead = *n.first().unwrap_or(&0);
        behind = *n.get(1).unwrap_or(&0);
    }
    Some(json!({ "branch": branch, "dirtyCount": dirty, "ahead": ahead, "behind": behind }))
}

pub async fn collect() -> Value {
    let windows = list_editor_windows().await;
    let open: HashSet<String> = windows
        .iter()
        .filter_map(|w| {
            let parts: Vec<&str> = w["title"].as_str()?.split(" - ").collect();
            (parts.len() >= 2).then(|| parts[parts.len() - 2].trim().to_lowercase())
        })
        .collect();
    let folders = known_vscode_folders();
    let projects: Vec<Value> = join_all(folders.into_iter().take(12).map(|f| {
        let open = &open;
        async move {
            let p = PathBuf::from(&f);
            let git = git_status(&p).await?;
            let name = p.file_name()?.to_string_lossy().to_string();
            Some(json!({ "name": name, "path": f, "open": open.contains(&name.to_lowercase()), "git": git }))
        }
    }))
    .await
    .into_iter()
    .flatten()
    .collect();
    payload("dev-workspace", "ok", json!({ "windows": windows, "projects": projects }))
}

pub async fn action(name: &str, args: &[Value]) -> Result<Value> {
    match name {
        "focusWindow" => {
            let pid = arg_i64(args, 0).to_string();
            let script = node_dir("dev-workspace").join("focus-window.ps1");
            powershell_file(&script, &["-ProcId", &pid], 5000).await?;
        }
        "openInEditor" => crate::util::spawn_detached("cmd", &["/C".into(), "code".into(), arg_str(args, 0)])?,
        _ => return super::unknown_action(name),
    }
    Ok(Value::Null)
}
