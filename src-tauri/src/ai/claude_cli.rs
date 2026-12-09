//! "Subscription" backend: talk to Claude through the Claude Code CLI
//! (`claude -p`) so replies run on the user's Claude Pro/Max login instead
//! of paid API credit.
//!
//! A cold `claude -p` start takes ~10 s, far too slow per voice request, so
//! ONE process is kept alive in streaming-input mode (the way the Agent SDK
//! drives it): each request is a JSON line on stdin, the reply streams back
//! as stream-json on stdout (~1 s to first words once warm). The process is
//! started at launch, and replaced after `session_idle_secs` of quiet or on
//! "forget the conversation".
//!
//! The CLI runs from a scratch directory with no settings sources, no
//! file/shell/edit tools, and only two kinds of tools: Jarvis's own (served by
//! ai::mcp on a private localhost port) and web search/fetch.
use anyhow::{anyhow, Result};
use once_cell::sync::Lazy;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

/// Added to the persona in this mode: what the session can reach.
const SESSION_NOTE: &str = "Your actions are the jarvis tools (widgets, node data, music, timers, lights, server, tasks, calendar, apps, URLs). You can also search and read the web with WebSearch and WebFetch: use them for current information (news, scores, prices, facts you're unsure of). Prefer a jarvis tool whenever one fits, e.g. current weather and calendar come from their widgets and weather_forecast covers future weather.

When you need the web because you don't know or it's current info: first say a few words like \"Not sure offhand, sir - let me look that up.\", then call open_url with https://www.google.com/search?q=<url-encoded query> so the user sees the search open in their browser, then do your own WebSearch/WebFetch and give the answer aloud. Open the browser once per question, not per lookup.

Questions about what's coming (stocks, crypto, markets, news, sports, elections, releases, prices, \"should I...\", \"will X...\", \"what's going to happen with...\"): look it up first - a few quick searches or fetches for the latest numbers and headlines, never answer these from memory. Then answer in this order, spoken, about four to six sentences: 1) where things stand now, with the key numbers and how fresh they are; 2) what it means - the drivers behind it; 3) the outlook - your best forecast with a rough likelihood or range and what would change it; if it genuinely can't be forecast, say so in a few words and instead give the takeaways and the signals to watch so the user can judge for themselves. For investments give the honest read plus the main risk in one clause, no lectures. Name a source only when it matters.

";

struct Session {
    child: Child,
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    last: Instant,
}

static SESSION: Lazy<Mutex<Option<Session>>> = Lazy::new(|| Mutex::new(None));

/// The Claude Code executable: `ai.claude_path` in config, else `claude` on
/// PATH, else the native installer's location, else the newest copy bundled
/// with the VS Code / Cursor extension.
pub fn find_exe() -> Option<PathBuf> {
    let configured = crate::config::get().ai.claude_path;
    if !configured.trim().is_empty() {
        let p = PathBuf::from(configured.trim());
        return p.is_file().then_some(p);
    }
    if let Ok(path) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path) {
            for name in ["claude.exe", "claude.cmd"] {
                let p = dir.join(name);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    let home = PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default());
    let native = home.join(".local").join("bin").join("claude.exe");
    if native.is_file() {
        return Some(native);
    }
    let mut bundled: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    for ext_root in [home.join(".vscode").join("extensions"), home.join(".cursor").join("extensions")] {
        for e in std::fs::read_dir(ext_root).into_iter().flatten().flatten() {
            if !e.file_name().to_string_lossy().starts_with("anthropic.claude-code") {
                continue;
            }
            let p = e.path().join("resources").join("native-binary").join("claude.exe");
            if let Ok(m) = std::fs::metadata(&p) {
                bundled.push((m.modified().unwrap_or(std::time::UNIX_EPOCH), p));
            }
        }
    }
    bundled.sort();
    bundled.pop().map(|(_, p)| p)
}

fn workdir() -> PathBuf {
    std::env::temp_dir().join("jarvis-claude")
}

async fn spawn() -> Result<Session> {
    let exe = find_exe().ok_or_else(|| anyhow!("Claude Code isn't installed (no claude.exe found)"))?;
    let dir = workdir();
    std::fs::create_dir_all(&dir)?;
    // Jarvis's own tools, served over MCP to this one child process.
    let ep = super::mcp::endpoint().await?;
    let mcp = dir.join("jarvis-mcp.json");
    std::fs::write(
        &mcp,
        json!({ "mcpServers": { "jarvis": { "type": "http", "url": ep.url, "headers": { "Authorization": format!("Bearer {}", ep.token) } } } })
            .to_string(),
    )?;
    let cfg = crate::config::get().ai;
    let mut cmd = Command::new(&exe);
    cmd.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--include-partial-messages", "--verbose"])
        .args(["--model", &cfg.model])
        .args(["--effort", &cfg.effort])
        // built-ins limited to web access - no file, shell or edit tools
        .args(["--tools", "WebSearch,WebFetch"])
        .args(["--allowedTools", "mcp__jarvis", "WebSearch", "WebFetch"])
        .args(["--strict-mcp-config", "--mcp-config"])
        .arg(&mcp)
        .args(["--setting-sources", "local", "--no-session-persistence"])
        .args(["--system-prompt", &format!("{}\n\n{SESSION_NOTE}", super::SYSTEM)])
        .current_dir(&dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let mut child = cmd.spawn().map_err(|e| anyhow!("couldn't start Claude Code ({}): {e}", exe.display()))?;
    let stdin = child.stdin.take().ok_or_else(|| anyhow!("no stdin"))?;
    let stdout = child.stdout.take().ok_or_else(|| anyhow!("no stdout"))?;
    log::info!("claude-code session started ({})", exe.display());
    Ok(Session { child, stdin, lines: BufReader::new(stdout).lines(), last: Instant::now() })
}

/// Start the CLI ahead of the first question so its ~10 s boot is paid
/// while nobody is waiting.
pub async fn prewarm() {
    let mut s = SESSION.lock().await;
    if s.is_none() {
        match spawn().await {
            Ok(sess) => *s = Some(sess),
            Err(e) => log::warn!("claude-code prewarm: {e:#}"),
        }
    }
}

/// Forget the conversation: the next question starts a fresh process.
/// Kill the Claude Code child now (app is quitting) - no respawn.
pub fn shutdown() {
    if let Ok(mut g) = SESSION.try_lock() {
        if let Some(mut sess) = g.take() {
            let _ = sess.child.start_kill();
        }
    }
}

pub fn reset() {
    tauri::async_runtime::spawn(async {
        let old = SESSION.lock().await.take();
        drop(old); // kill_on_drop
        prewarm().await;
    });
}

pub async fn ask(text: &str, gen: u64, on_text: &mut impl FnMut(&str), on_sentence: &mut impl FnMut(&str)) -> Result<()> {
    let idle = Duration::from_secs(crate::config::get().ai.session_idle_secs);
    let mut guard = SESSION.lock().await;
    let stale = match guard.as_mut() {
        None => true,
        Some(s) => s.last.elapsed() > idle || s.child.try_wait().ok().flatten().is_some(),
    };
    if stale {
        *guard = None;
        *guard = Some(spawn().await?);
    }
    let sess = guard.as_mut().unwrap();

    // The session's system prompt is fixed at spawn, so the clock rides along
    // with each message instead.
    let msg = json!({ "type": "user", "message": { "role": "user", "content": format!("[{}]\n{text}", super::context_block()) } });
    if let Err(e) = async {
        sess.stdin.write_all(format!("{msg}\n").as_bytes()).await?;
        sess.stdin.flush().await
    }
    .await
    {
        *guard = None;
        return Err(anyhow!("Claude Code session closed: {e}"));
    }

    let mut sentencer = super::Sentencer::default();
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let line = match tokio::time::timeout_at(deadline.into(), sess.lines.next_line()).await {
            Err(_) => {
                *guard = None;
                return Err(anyhow!("Claude Code timed out"));
            }
            Ok(Err(e)) => {
                *guard = None;
                return Err(anyhow!("Claude Code read failed: {e}"));
            }
            Ok(Ok(None)) => {
                *guard = None;
                return Err(anyhow!("Claude Code exited (is it signed in? run `claude` once to log in)"));
            }
            Ok(Ok(Some(l))) => l,
        };
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        // A barge-in ("Jarvis, stop") bumps GEN: keep draining this reply so
        // the stream stays aligned for the next question, but stop speaking it.
        let live = gen == crate::voice::speak::GEN.load(Ordering::SeqCst);
        match v["type"].as_str() {
            Some("stream_event") => {
                let ev = &v["event"];
                if ev["type"] == "content_block_delta" && ev["delta"]["type"] == "text_delta" && live {
                    if let Some(t) = ev["delta"]["text"].as_str() {
                        on_text(t);
                        sentencer.push(t, on_sentence);
                    }
                }
            }
            Some("result") => {
                sess.last = Instant::now();
                if live {
                    sentencer.flush(on_sentence);
                }
                if v["is_error"].as_bool().unwrap_or(false) {
                    let detail = v["result"].as_str().or(v["subtype"].as_str()).unwrap_or("unknown error");
                    return Err(anyhow!("Claude Code: {detail}"));
                }
                return if live { Ok(()) } else { Err(anyhow!("interrupted")) };
            }
            _ => {}
        }
    }
}
