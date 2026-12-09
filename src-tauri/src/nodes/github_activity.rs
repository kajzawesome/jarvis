//! Recent GitHub events, repos, stars and (with a token) pinned repos.
use crate::util::{env, err_payload, payload, HTTP};
use anyhow::{anyhow, Result};
use serde_json::{json, Value};

fn summarize(e: &Value) -> String {
    let repo = e["repo"]["name"].as_str().unwrap_or("");
    let p = &e["payload"];
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    match e["type"].as_str().unwrap_or("") {
        "PushEvent" => {
            let branch = s(&p["ref"]).trim_start_matches("refs/heads/").to_string();
            format!("pushed to {} in {repo}", if branch.is_empty() { repo.to_string() } else { branch })
        }
        "PullRequestEvent" => format!("{} PR #{} in {repo}", s(&p["action"]), p["number"]),
        "IssuesEvent" => format!("{} issue #{} in {repo}", s(&p["action"]), p["issue"]["number"]),
        "IssueCommentEvent" => format!("commented on {repo}#{}", p["issue"]["number"]),
        "CreateEvent" => format!("created {} {} in {repo}", s(&p["ref_type"]), s(&p["ref"])).replace("  ", " "),
        "DeleteEvent" => format!("deleted {} {} in {repo}", s(&p["ref_type"]), s(&p["ref"])).replace("  ", " "),
        "WatchEvent" => format!("starred {repo}"),
        "ForkEvent" => format!("forked {repo}"),
        "ReleaseEvent" => format!("{} release in {repo}", s(&p["action"])),
        t => format!("{} in {repo}", t.trim_end_matches("Event")),
    }
}

fn gh(url: String, token: &Option<String>) -> reqwest::RequestBuilder {
    let mut r = HTTP.get(url).header("Accept", "application/vnd.github+json");
    if let Some(t) = token {
        r = r.bearer_auth(t);
    }
    r
}

async fn pinned(user: &str, token: &Option<String>) -> Vec<Value> {
    let Some(t) = token else { return vec![] };
    let q = "query($login: String!) { user(login: $login) { pinnedItems(first: 6, types: REPOSITORY) { nodes { ... on Repository { name stargazerCount url } } } } }";
    let Ok(r) = HTTP.post("https://api.github.com/graphql").bearer_auth(t).json(&json!({ "query": q, "variables": { "login": user } })).send().await else {
        return vec![];
    };
    let d: Value = r.json().await.unwrap_or_default();
    d["data"]["user"]["pinnedItems"]["nodes"]
        .as_array()
        .map(|a| a.iter().map(|r| json!({ "name": r["name"], "stars": r["stargazerCount"], "url": r["url"] })).collect())
        .unwrap_or_default()
}

async fn fetch(user: &str, token: Option<String>) -> Result<Value> {
    let u = urlencoding::encode(user).to_string();
    let (ev, repos, starred, pins) = tokio::join!(
        gh(format!("https://api.github.com/users/{u}/events"), &token).send(),
        gh(format!("https://api.github.com/users/{u}/repos?sort=pushed&direction=desc&per_page=5"), &token).send(),
        gh(format!("https://api.github.com/users/{u}/starred?per_page=5"), &token).send(),
        pinned(user, &token)
    );
    let ev = ev?;
    if !ev.status().is_success() {
        return Err(anyhow!("GitHub API returned {}", ev.status().as_u16()));
    }
    let events: Vec<Value> = ev.json().await?;
    let repos: Vec<Value> = match repos { Ok(r) if r.status().is_success() => r.json().await.unwrap_or_default(), _ => vec![] };
    let starred: Vec<Value> = match starred { Ok(r) if r.status().is_success() => r.json().await.unwrap_or_default(), _ => vec![] };
    Ok(json!({
        "username": user,
        "pinnedAvailable": token.is_some(),
        "events": events.iter().take(5).map(|e| json!({ "summary": summarize(e), "when": e["created_at"] })).collect::<Vec<_>>(),
        "recentRepos": repos.iter().take(5).map(|r| json!({ "name": r["name"], "stars": r["stargazers_count"], "private": r["private"] })).collect::<Vec<_>>(),
        "starred": starred.iter().take(5).map(|r| json!({ "name": r["full_name"], "stars": r["stargazers_count"] })).collect::<Vec<_>>(),
        "pinned": pins,
    }))
}

pub async fn collect() -> Value {
    let Some(user) = env("GITHUB_USERNAME") else {
        return payload("github-activity", "not_configured", json!({}));
    };
    let token = env("GITHUB_TOKEN");
    match fetch(&user, token.clone()).await {
        Ok(m) => payload("github-activity", "ok", m),
        // Expired/revoked token: public activity still works without one.
        Err(e) if token.is_some() && e.to_string().contains("401") => match fetch(&user, None).await {
            Ok(mut m) => {
                m["tokenExpired"] = json!(true);
                m["note"] = json!("GITHUB_TOKEN was rejected (expired or revoked) - showing public activity only");
                payload("github-activity", "ok", m)
            }
            Err(e) => err_payload("github-activity", e),
        },
        Err(e) => err_payload("github-activity", e),
    }
}

pub async fn action(name: &str, _args: &[Value]) -> Result<Value> {
    super::unknown_action(name)
}
