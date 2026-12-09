//! Hacker News top stories.
use crate::util::{err_payload, payload, HTTP};
use anyhow::Result;
use futures_util::future::join_all;
use serde_json::{json, Value};

const STORY_COUNT: usize = 8;

async fn fetch() -> Result<Value> {
    let ids: Vec<u64> = HTTP.get("https://hacker-news.firebaseio.com/v0/topstories.json").send().await?.json().await?;
    let items = join_all(ids.into_iter().take(STORY_COUNT).map(|id| async move {
        let r = HTTP.get(format!("https://hacker-news.firebaseio.com/v0/item/{id}.json")).send().await.ok()?;
        r.json::<Value>().await.ok()
    }))
    .await;
    let stories: Vec<Value> = items
        .into_iter()
        .flatten()
        .map(|i| {
            let url = i["url"].as_str().map(String::from).unwrap_or_else(|| format!("https://news.ycombinator.com/item?id={}", i["id"]));
            json!({ "title": i["title"], "score": i["score"], "comments": i["descendants"].as_u64().unwrap_or(0), "url": url })
        })
        .collect();
    Ok(json!({ "stories": stories }))
}

pub async fn collect() -> Value {
    match fetch().await {
        Ok(m) => payload("tech-news", "ok", m),
        Err(e) => err_payload("tech-news", e),
    }
}

pub async fn action(name: &str, _args: &[Value]) -> Result<Value> {
    super::unknown_action(name)
}
