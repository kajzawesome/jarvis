//! Local Docker images + containers via the docker CLI.
use crate::util::{arg_str, payload, run, run_combined};
use anyhow::Result;
use serde_json::{json, Value};

pub const DOCKER_DESKTOP_EXE: &str = r"C:\Program Files\Docker\Docker\frontend\Docker Desktop.exe";

async fn docker_json(args: &[&str]) -> Result<Vec<Value>> {
    let out = run("docker", args, None, 8000).await?;
    Ok(out.lines().filter(|l| !l.trim().is_empty()).filter_map(|l| serde_json::from_str(l).ok()).collect())
}

pub async fn collect() -> Value {
    let (images, containers) = tokio::join!(
        docker_json(&["images", "--format", "{{json .}}"]),
        docker_json(&["ps", "-a", "--format", "{{json .}}"])
    );
    match (images, containers) {
        (Ok(images), Ok(containers)) => payload(
            "docker-images",
            "ok",
            json!({
                "images": images.iter().map(|i| json!({ "repo": i["Repository"], "tag": i["Tag"], "size": i["Size"], "id": i["ID"] })).collect::<Vec<_>>(),
                "containers": containers.iter().map(|c| json!({
                    "name": c["Names"], "image": c["Image"], "status": c["Status"],
                    "running": c["State"].as_str().unwrap_or("").eq_ignore_ascii_case("running"),
                })).collect::<Vec<_>>(),
            }),
        ),
        (Err(e), _) | (_, Err(e)) => {
            let msg = e.to_string();
            let down = ["pipe", "dockerDesktopLinuxEngine", "cannot connect", "Cannot connect"].iter().any(|p| msg.contains(p));
            payload("docker-images", if down { "daemon_down" } else { "error" }, json!({ "error": msg }))
        }
    }
}

pub async fn action(name: &str, args: &[Value]) -> Result<Value> {
    match name {
        "launchDockerDesktop" => {
            crate::util::open_path(DOCKER_DESKTOP_EXE)?;
            Ok(Value::Null)
        }
        "getLogs" => {
            let c = arg_str(args, 0);
            let out = run_combined("docker", &["logs", "--tail", "100", &c], 8000).await.unwrap_or_else(|e| format!("error fetching logs: {e}"));
            Ok(json!(if out.is_empty() { "(no output)".to_string() } else { out }))
        }
        _ => super::unknown_action(name),
    }
}
