//! What Jarvis can actually do. Each tool maps onto a node action or an app
//! function; results go back to Claude, which phrases the spoken reply.
use anyhow::{anyhow, Result};
use serde_json::{json, Value};

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "eager_input_streaming": true,
        "input_schema": { "type": "object", "properties": properties, "required": required, "additionalProperties": false },
    })
}

fn node_ids() -> String {
    crate::nodes::discover().iter().map(|m| m.id.clone()).collect::<Vec<_>>().join(", ")
}

pub fn definitions() -> Value {
    // Deterministic order/contents so the prompt-cache prefix stays stable.
    let ids = node_ids();
    json!([
        tool("show_node_widget",
            &format!("Pop the live widget for a node up in front of the user and get its current data. Use for anything the user wants to see or check that has a widget (\"how's the weather\", \"show me my PC stats\", \"what's on my calendar\", \"is the server up\"). Node ids: {ids}."),
            json!({ "nodeId": { "type": "string" } }), &["nodeId"]),
        tool("get_node_status",
            &format!("Read a node's current data without showing anything, for a quick factual question. Node ids: {ids}."),
            json!({ "nodeId": { "type": "string" } }), &["nodeId"]),
        tool("pomodoro_control", "Start/resume or pause the focus timer.",
            json!({ "action": { "type": "string", "enum": ["start", "pause"] } }), &["action"]),
        tool("spotify_control", "Control Spotify playback: resume/pause/skip/back, shuffle, repeat, or set the volume (action \"volume\" with volume_percent).",
            json!({ "action": { "type": "string", "enum": ["play", "pause", "next", "previous", "shuffle_on", "shuffle_off", "repeat_track", "repeat_off", "volume"] },
                    "volume_percent": { "type": "integer", "description": "0-100, only for action volume" } }), &["action"]),
        tool("spotify_play", "Play something specific on Spotify: one of the user's playlists (\"play my gym playlist\"), a song, an album or an artist.",
            json!({ "query": { "type": "string", "description": "playlist/song/album/artist name as the user said it" },
                    "kind": { "type": "string", "enum": ["playlist", "track", "album", "artist", "any"] } }), &["query", "kind"]),
        tool("network_speed_test", "Run a download/upload internet speed test (takes ~10 seconds) and return the result.",
            json!({}), &[]),
        tool("rgb_set_color", "Set every RGB device (via OpenRGB) to one color.",
            json!({ "color": { "type": "string", "description": "hex like #ff0000 or a color name" } }), &["color"]),
        tool("add_task", "Add a task to the user's to-do list (\"remind me to...\", \"add a task...\").",
            json!({ "text": { "type": "string" } }), &["text"]),
        tool("add_deadline", "Add a school/work deadline with a due date to the productivity tracker.",
            json!({ "title": { "type": "string" }, "due": { "type": "string", "description": "YYYY-MM-DD" }, "course": { "type": "string" } }), &["title", "due"]),
        tool("add_calendar_event", "Create a Google Calendar event (1 hour long when a time is given, otherwise all-day).",
            json!({ "title": { "type": "string" }, "date": { "type": "string", "description": "YYYY-MM-DD" }, "time": { "type": "string", "description": "24h HH:MM; omit for all-day" } }), &["title", "date"]),
        tool("get_briefing_data", "Gather today's deadlines, calendar, weather and GitHub activity for a spoken briefing (\"give me my briefing\", \"what's today look like\").",
            json!({}), &[]),
        tool("open_app", "Launch an app, folder or website shortcut by name (\"open Discord\", \"launch Steam\"): the user's saved shortcuts first, then any installed app from the Start menu.",
            json!({ "name": { "type": "string" } }), &["name"]),
        tool("open_url", "Open a web page in the default browser.",
            json!({ "url": { "type": "string" } }), &["url"]),
        tool("set_widgets_visible", "Show or hide all desktop widgets.",
            json!({ "visible": { "type": "boolean" } }), &["visible"]),
        tool("repo_status", "Git status of one of the user's code repositories by name (\"what's the status of my jarvis repo\", \"anything uncommitted in X\"): branch, uncommitted/staged/untracked changes, ahead/behind the remote, last commit. Searches VS Code's recent projects and the usual code folders.",
            json!({ "name": { "type": "string", "description": "repo/folder name, roughly as the user said it" } }), &["name"]),
        tool("weather_forecast", "Weather forecast: daily highs/lows, conditions, rain chance, wind and sunrise/sunset for up to 16 days, plus the next 24 hours in 3-hour steps (\"will it rain tomorrow\", \"what's the weather this weekend\", \"forecast for Chicago Friday\"). Defaults to the user's location. For current conditions use show_node_widget with weather instead.",
            json!({ "days": { "type": "integer", "description": "days ahead incl. today, 1-16, default 7" }, "place": { "type": "string", "description": "city name; omit for the user's location" } }), &[]),
        tool("look_at_screen", "Take a screenshot of the window the user is currently looking at and see it. ONLY use when the user explicitly asks you to look at / read / check their screen or the window they have open (\"look at my screen\", \"what's on this page\", \"read my assignments on screen\").",
            json!({}), &[]),
        tool("mute_microphone", "Stop listening until the user unmutes with Ctrl+Alt+M or the tray icon. Use when asked to stop listening / go to sleep.",
            json!({}), &[]),
    ])
}

fn compact(v: &Value) -> String {
    let s = serde_json::to_string(v).unwrap_or_default();
    // keep tool results small - this is a voice reply, not a report
    if s.len() > 6000 { format!("{}…", &s[..s.char_indices().take_while(|(i, _)| *i < 6000).last().map(|(i, _)| i).unwrap_or(0)]) } else { s }
}

fn color_hex(name: &str) -> String {
    let n = name.trim().to_lowercase();
    if n.starts_with('#') {
        return n;
    }
    match n.as_str() {
        "red" => "#ff0000", "green" => "#00ff9c", "blue" => "#0066ff", "white" => "#ffffff", "off" | "black" => "#000000",
        "purple" => "#8800ff", "orange" => "#ff6600", "yellow" => "#ffee00", "pink" => "#ff66aa", "cyan" => "#00ffff",
        _ => "#ffffff",
    }
    .into()
}

fn s<'a>(input: &'a Value, k: &str) -> Result<&'a str> {
    input[k].as_str().filter(|x| !x.trim().is_empty()).ok_or_else(|| anyhow!("missing {k}"))
}

pub async fn run(name: &str, input: &Value) -> Result<String> {
    use crate::nodes;
    match name {
        "repo_status" => super::utility::repo_status(s(input, "name")?).await,
        "weather_forecast" => {
            let v = nodes::weather::forecast(input["place"].as_str(), input["days"].as_i64().unwrap_or(7)).await?;
            Ok(compact(&v))
        }
        "look_at_screen" => {
            // Callers that can carry images handle this tool via screenshot();
            // this text fallback only says what was captured.
            let (title, _) = super::utility::screenshot().await?;
            Ok(format!("Captured the window \"{title}\", but this channel can't carry images."))
        }
        "show_node_widget" | "get_node_status" => {
            let id = s(input, "nodeId")?;
            if nodes::manifest(id).is_none() {
                return Err(anyhow!("no node called {id}; valid ids: {}", node_ids()));
            }
            let v = nodes::collect(id).await;
            if name == "show_node_widget" {
                if let Some(app) = nodes::app() {
                    crate::windows::show_popup(app, id);
                }
            }
            Ok(compact(&json!({ "state": v["state"], "data": v["metrics"] })))
        }
        "pomodoro_control" => {
            if s(input, "action")? == "start" { nodes::pomodoro::start() } else { nodes::pomodoro::pause() }
            Ok("done".into())
        }
        "spotify_control" => {
            let action = s(input, "action")?;
            if action == "volume" {
                let pct = input["volume_percent"].as_i64().ok_or_else(|| anyhow!("missing volume_percent"))?.clamp(0, 100);
                nodes::spotify::set_volume(pct).await?;
                return Ok(format!("volume set to {pct}%"));
            }
            nodes::spotify::command(action).await?;
            Ok("done".into())
        }
        "spotify_play" => nodes::spotify::play_search(s(input, "query")?, input["kind"].as_str().unwrap_or("any")).await,
        "network_speed_test" => Ok(compact(&nodes::network_speed::run_test().await?)),
        "rgb_set_color" => {
            let n = nodes::rgb_control::set_all(&color_hex(s(input, "color")?)).await.map_err(|e| anyhow!("OpenRGB not reachable: {e}"))?;
            Ok(format!("set {n} devices"))
        }
        "add_task" => {
            nodes::quick_capture::capture(s(input, "text")?)?;
            Ok("added".into())
        }
        "add_deadline" => {
            nodes::productivity::add_deadline(s(input, "title")?, s(input, "due")?, input["course"].as_str().unwrap_or(""))?;
            Ok("added".into())
        }
        "add_calendar_event" => {
            let time = input["time"].as_str();
            nodes::google_calendar::add_event(s(input, "title")?, s(input, "date")?, time, time.is_none())
                .await
                .map_err(|e| anyhow!("{e} - Google Calendar may need connecting on its widget first"))?;
            Ok("created".into())
        }
        "get_briefing_data" => Ok(compact(&briefing_data().await)),
        "open_app" => {
            let want = s(input, "name")?.to_lowercase();
            let links = nodes::collect("desktop-links").await;
            let list = links["metrics"]["links"].as_array().cloned().unwrap_or_default();
            let idx = list
                .iter()
                .position(|l| l["label"].as_str().map(|x| x.to_lowercase() == want).unwrap_or(false))
                .or_else(|| list.iter().position(|l| l["label"].as_str().map(|x| x.to_lowercase().contains(&want) || want.contains(&x.to_lowercase())).unwrap_or(false)));
            match idx {
                Some(i) => {
                    nodes::desktop_links::action("launch", &[json!(i)]).await?;
                    Ok(format!("launched {}", list[i]["label"].as_str().unwrap_or("")))
                }
                None => {
                    // Not a saved shortcut: try every installed app (Start menu + taskbar).
                    let apps = nodes::desktop_links::action("listInstalledApps", &[]).await.unwrap_or_default();
                    let apps = apps.as_array().cloned().unwrap_or_default();
                    let name_of = |a: &Value| a["name"].as_str().unwrap_or("").to_lowercase();
                    let hit = apps
                        .iter()
                        .find(|a| name_of(a) == want)
                        .or_else(|| apps.iter().filter(|a| name_of(a).starts_with(&want)).min_by_key(|a| name_of(a).len()))
                        .or_else(|| apps.iter().filter(|a| name_of(a).contains(&want)).min_by_key(|a| name_of(a).len()));
                    match hit {
                        Some(a) => {
                            let target = a["target"].as_str().unwrap_or("");
                            let args = a["args"].as_str().unwrap_or("");
                            if args.trim().is_empty() {
                                crate::util::open_path(target)?;
                            } else {
                                let parts: Vec<String> = args.split_whitespace().map(String::from).collect();
                                crate::util::spawn_detached(target, &parts)?;
                            }
                            Ok(format!("launched {}", a["name"].as_str().unwrap_or("")))
                        }
                        None => Err(anyhow!(
                            "no app called {want}; saved shortcuts are: {}",
                            list.iter().filter_map(|l| l["label"].as_str()).collect::<Vec<_>>().join(", ")
                        )),
                    }
                }
            }
        }
        "open_url" => {
            let url = s(input, "url")?;
            if !(url.starts_with("https://") || url.starts_with("http://")) {
                return Err(anyhow!("only http(s) URLs"));
            }
            crate::util::open_path(url)?;
            Ok("opened".into())
        }
        "set_widgets_visible" => {
            let visible = input["visible"].as_bool().unwrap_or(true);
            if let Some(app) = nodes::app() {
                crate::windows::set_widgets_hidden(app, !visible);
            }
            Ok("done".into())
        }
        "mute_microphone" => {
            // after this reply has been spoken
            tauri::async_runtime::spawn(async {
                tokio::time::sleep(std::time::Duration::from_secs(4)).await;
                crate::voice::set_muted(true);
            });
            Ok("microphone will mute after this reply".into())
        }
        other => Err(anyhow!("unknown tool {other}")),
    }
}

pub async fn briefing_data() -> Value {
    use crate::nodes;
    let (prod, cal, weather, gh) = tokio::join!(
        nodes::collect("productivity"),
        nodes::collect("google-calendar"),
        nodes::collect("weather"),
        nodes::collect("github-activity")
    );
    let soon: Vec<Value> = prod["metrics"]["deadlines"]
        .as_array()
        .map(|a| a.iter().filter(|d| d["daysLeft"].as_i64().map(|n| n <= 7).unwrap_or(false)).cloned().collect())
        .unwrap_or_default();
    let mut out = json!({ "deadlines_within_7_days": soon });
    for (k, v) in [("calendar", &cal), ("weather", &weather), ("github", &gh)] {
        if v["state"] == "ok" {
            out[k] = v["metrics"].clone();
        }
    }
    if let Some(ev) = out["calendar"]["events"].as_array_mut() {
        ev.truncate(8);
    }
    out
}
