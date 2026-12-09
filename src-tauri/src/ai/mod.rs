//! Claude, streamed. Raw HTTP (there's no official Rust SDK): POST
//! /v1/messages with stream=true, rebuild content blocks from the SSE
//! deltas, run tool calls, loop. Text is pushed out sentence-by-sentence as
//! it streams so Jarvis starts talking before the reply is finished.
pub mod claude_cli;
pub mod mcp;
pub mod tools;
pub mod utility;

use anyhow::{anyhow, Result};
use futures_util::StreamExt;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const MAX_TOOL_ROUNDS: usize = 6;
const MAX_HISTORY_MESSAGES: usize = 40;

pub(crate) const SYSTEM: &str = "You are J.A.R.V.I.S., the user's personal desktop AI, modelled on the assistant from the Iron Man films: \
calm, precise, quietly witty, unfailingly competent. You run on the user's Windows PC, can see its dashboard widgets \
and control parts of it through your tools.\n\n\
Everything you write is spoken aloud by a text-to-speech voice, so:\n\
- Answer in one to three short spoken sentences unless the user asks for detail.\n\
- No markdown, bullet points, headings, emoji, code blocks or URLs. Write numbers and units the way a person says them.\n\
- Never mention tools, JSON, APIs or node ids; just report the result naturally.\n\
- Don't end a reply with an offer or a question like \"Anything else?\"; just stop when you're done.\n\
- Address the user as \"sir\", the way the films' JARVIS does.\n\
- When you've carried out an action (launched an app, paused music, set the lights, started a timer...), confirm in \
a few words, like \"Done, sir.\" or \"Playing your gym playlist, sir.\" Say more only if something failed.\n\n\
Use a tool whenever the request matches one; for questions about something with its own widget (weather, PC stats, \
calendar, server, music...) prefer show_node_widget so the user can also see it. If no tool fits, answer directly from \
your own knowledge. If a request is ambiguous, make the sensible assumption rather than asking, unless acting on the \
wrong guess would be destructive. The user's speech comes from a speech recogniser, so read past small transcription \
errors.";

struct Conversation {
    messages: Vec<Value>,
    last: Instant,
}

static CONV: Lazy<Mutex<Conversation>> = Lazy::new(|| Mutex::new(Conversation { messages: vec![], last: Instant::now() }));

pub fn reset() {
    CONV.lock().messages.clear();
    if backend() == Backend::ClaudeCode {
        claude_cli::reset();
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Backend {
    /// Anthropic API with ANTHROPIC_API_KEY (pay per use, has Jarvis's tools).
    Api,
    /// Claude Code CLI on the user's Claude subscription (Jarvis tools over MCP + web).
    ClaudeCode,
}

/// `ai.backend`: "api", "claude-code", or "auto" (the subscription via
/// Claude Code when it's installed, otherwise the API).
pub fn backend() -> Backend {
    match crate::config::get().ai.backend.as_str() {
        "api" => Backend::Api,
        "claude-code" => Backend::ClaudeCode,
        _ if claude_cli::find_exe().is_some() => Backend::ClaudeCode,
        _ => Backend::Api,
    }
}

/// Can Jarvis think right now? (a CLI to run, or an API key)
pub fn available() -> bool {
    match backend() {
        Backend::ClaudeCode => true,
        Backend::Api => crate::util::env("ANTHROPIC_API_KEY").is_some(),
    }
}

pub fn backend_name() -> &'static str {
    match backend() {
        Backend::ClaudeCode => "claude-code",
        Backend::Api => "api",
    }
}

/// Warm up whichever backend is in use (the CLI takes ~10 s to boot).
pub async fn prewarm() {
    if backend() == Backend::ClaudeCode {
        claude_cli::prewarm().await;
    }
}

pub async fn ask(text: &str, gen: u64, mut on_text: impl FnMut(&str), mut on_sentence: impl FnMut(&str)) -> Result<()> {
    match backend() {
        Backend::ClaudeCode => claude_cli::ask(text, gen, &mut on_text, &mut on_sentence).await,
        Backend::Api => ask_api(text, gen, on_text, on_sentence).await,
    }
}

pub(crate) fn context_block() -> String {
    let now = chrono::Local::now();
    format!("Current local date and time: {} ({}).", now.format("%A, %B %-d, %Y, %-I:%M %p"), now.format("%Y-%m-%d %H:%M"))
}

/// Accumulates SSE deltas back into full content blocks.
#[derive(Default)]
struct BlockBuilder {
    blocks: Vec<Value>,
    json_bufs: Vec<String>,
    stop_reason: Option<String>,
}

impl BlockBuilder {
    fn start(&mut self, index: usize, block: Value) {
        while self.blocks.len() <= index {
            self.blocks.push(Value::Null);
            self.json_bufs.push(String::new());
        }
        self.blocks[index] = block;
    }

    /// Returns new visible text, if any.
    fn delta(&mut self, index: usize, delta: &Value) -> Option<String> {
        let b = self.blocks.get_mut(index)?;
        match delta["type"].as_str()? {
            "text_delta" => {
                let t = delta["text"].as_str().unwrap_or("");
                let cur = b["text"].as_str().unwrap_or("").to_string();
                b["text"] = json!(cur + t);
                Some(t.to_string())
            }
            "input_json_delta" => {
                self.json_bufs[index].push_str(delta["partial_json"].as_str().unwrap_or(""));
                None
            }
            "thinking_delta" => {
                let cur = b["thinking"].as_str().unwrap_or("").to_string();
                b["thinking"] = json!(cur + delta["thinking"].as_str().unwrap_or(""));
                None
            }
            "signature_delta" => {
                b["signature"] = delta["signature"].clone();
                None
            }
            _ => None,
        }
    }

    fn stop(&mut self, index: usize) {
        if let Some(b) = self.blocks.get_mut(index) {
            if b["type"] == "tool_use" {
                let raw = &self.json_bufs[index];
                // Strict parse; invalid/truncated JSON is flagged so the tool isn't run.
                match if raw.trim().is_empty() { Ok(json!({})) } else { serde_json::from_str::<Value>(raw) } {
                    Ok(v) => b["input"] = v,
                    Err(_) => {
                        b["input"] = json!({});
                        b["_invalid_json"] = json!(raw);
                    }
                }
            }
        }
    }
}

/// Splits streamed text into speakable sentences.
#[derive(Default)]
pub(crate) struct Sentencer {
    buf: String,
}

impl Sentencer {
    pub(crate) fn push(&mut self, t: &str, out: &mut impl FnMut(&str)) {
        self.buf.push_str(t);
        loop {
            let bytes = self.buf.as_bytes();
            let mut cut = None;
            for i in 0..bytes.len() {
                let c = bytes[i];
                let boundary = matches!(c, b'.' | b'!' | b'?' | b'\n') && bytes.get(i + 1).map(|n| n.is_ascii_whitespace()).unwrap_or(false);
                if boundary && i >= 12 {
                    cut = Some(i + 1);
                    break;
                }
            }
            match cut {
                Some(i) => {
                    let s: String = self.buf.drain(..i).collect();
                    let s = s.trim();
                    if !s.is_empty() {
                        out(s);
                    }
                }
                None => break,
            }
        }
    }

    pub(crate) fn flush(&mut self, out: &mut impl FnMut(&str)) {
        let s = std::mem::take(&mut self.buf);
        if !s.trim().is_empty() {
            out(s.trim());
        }
    }
}

async fn stream_once(
    messages: &[Value],
    on_text: &mut impl FnMut(&str),
    on_sentence: &mut impl FnMut(&str),
    gen: u64,
) -> Result<(Vec<Value>, String)> {
    let key = crate::util::env("ANTHROPIC_API_KEY")
        .ok_or_else(|| anyhow!("Add ANTHROPIC_API_KEY to the .env file so I can think."))?;
    let cfg = crate::config::get().ai;
    let body = json!({
        "model": cfg.model,
        "max_tokens": 4096,
        "stream": true,
        "output_config": { "effort": cfg.effort },
        "system": [
            { "type": "text", "text": SYSTEM, "cache_control": { "type": "ephemeral" } },
            { "type": "text", "text": context_block() },
        ],
        "tools": tools::definitions(),
        "messages": messages,
    });
    let res = crate::util::HTTP
        .post("https://api.anthropic.com/v1/messages")
        .timeout(Duration::from_secs(120))
        .header("x-api-key", key)
        .header("anthropic-version", "2023-06-01")
        .json(&body)
        .send()
        .await?;
    if !res.status().is_success() {
        let s = res.status();
        let text = res.text().await.unwrap_or_default();
        let msg = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["error"]["message"].as_str().map(String::from)).unwrap_or(text);
        return Err(anyhow!("Claude API error ({s}): {}", msg.chars().take(300).collect::<String>()));
    }

    let mut bb = BlockBuilder::default();
    let mut sentencer = Sentencer::default();
    let mut line_buf = String::new();
    let mut stream = res.bytes_stream();
    while let Some(chunk) = stream.next().await {
        if gen != crate::voice::speak::GEN.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(anyhow!("interrupted"));
        }
        line_buf.push_str(&String::from_utf8_lossy(&chunk?));
        while let Some(nl) = line_buf.find('\n') {
            let line: String = line_buf.drain(..=nl).collect();
            let Some(data) = line.trim_end().strip_prefix("data:") else { continue };
            let Ok(ev) = serde_json::from_str::<Value>(data.trim()) else { continue };
            let index = ev["index"].as_u64().unwrap_or(0) as usize;
            match ev["type"].as_str().unwrap_or("") {
                "content_block_start" => bb.start(index, ev["content_block"].clone()),
                "content_block_delta" => {
                    if let Some(t) = bb.delta(index, &ev["delta"]) {
                        on_text(&t);
                        sentencer.push(&t, on_sentence);
                    }
                }
                "content_block_stop" => {
                    bb.stop(index);
                    // finish a text block's last sentence before any tool runs
                    if bb.blocks.get(index).map(|b| b["type"] == "text").unwrap_or(false) {
                        sentencer.flush(on_sentence);
                        on_text(" ");
                    }
                }
                "message_delta" => {
                    if let Some(r) = ev["delta"]["stop_reason"].as_str() {
                        bb.stop_reason = Some(r.to_string());
                    }
                }
                "error" => return Err(anyhow!("Claude stream error: {}", ev["error"]["message"].as_str().unwrap_or("unknown"))),
                _ => {}
            }
        }
    }
    sentencer.flush(on_sentence);
    let blocks: Vec<Value> = bb.blocks.into_iter().filter(|b| !b.is_null()).collect();
    Ok((blocks, bb.stop_reason.unwrap_or_else(|| "end_turn".into())))
}

/// Ask Jarvis something. `on_text` gets raw streamed text (for captions),
/// `on_sentence` complete sentences (for the voice).
async fn ask_api(text: &str, gen: u64, mut on_text: impl FnMut(&str), mut on_sentence: impl FnMut(&str)) -> Result<()> {
    let idle = Duration::from_secs(crate::config::get().ai.session_idle_secs);
    let mut messages = {
        let mut c = CONV.lock();
        // Start fresh after a quiet spell or a long session (history is only
        // ever appended to, never trimmed mid-way).
        if c.last.elapsed() > idle || c.messages.len() > MAX_HISTORY_MESSAGES {
            c.messages.clear();
        }
        c.messages.clone()
    };
    messages.push(json!({ "role": "user", "content": text }));

    for _round in 0..MAX_TOOL_ROUNDS {
        let (blocks, stop) = stream_once(&messages, &mut on_text, &mut on_sentence, gen).await?;
        // drop our private parse marker before echoing blocks back
        let clean: Vec<Value> = blocks
            .iter()
            .map(|b| {
                let mut b = b.clone();
                if let Some(o) = b.as_object_mut() {
                    o.remove("_invalid_json");
                }
                b
            })
            .collect();
        messages.push(json!({ "role": "assistant", "content": clean }));

        match stop.as_str() {
            "tool_use" => {
                let mut results = Vec::new();
                for b in blocks.iter().filter(|b| b["type"] == "tool_use") {
                    let id = b["id"].clone();
                    if let Some(raw) = b.get("_invalid_json") {
                        results.push(json!({ "type": "tool_result", "tool_use_id": id, "is_error": true,
                            "content": format!("INVALID_JSON: the tool input could not be parsed: {raw}") }));
                        continue;
                    }
                    let name = b["name"].as_str().unwrap_or("");
                    if name == "look_at_screen" {
                        let content = match utility::screenshot().await {
                            Ok((title, png)) => json!([
                                { "type": "text", "text": format!("Screenshot of the window \"{title}\":") },
                                { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": png } },
                            ]),
                            Err(e) => json!(format!("Error: {e}")),
                        };
                        results.push(json!({ "type": "tool_result", "tool_use_id": id, "content": content }));
                        continue;
                    }
                    let (content, is_error) = match tools::run(name, &b["input"]).await {
                        Ok(s) => (s, false),
                        Err(e) => (format!("Error: {e}"), true),
                    };
                    results.push(json!({ "type": "tool_result", "tool_use_id": id, "content": content, "is_error": is_error }));
                }
                messages.push(json!({ "role": "user", "content": results }));
            }
            "refusal" => {
                on_sentence("I'm afraid I can't help with that one.");
                break;
            }
            "max_tokens" => {
                // a tool call cut off mid-input is never run
                break;
            }
            "pause_turn" => continue,
            _ => break,
        }
    }

    // Only a turn that ends on an assistant message is valid history.
    if messages.last().map(|m| m["role"] == "assistant").unwrap_or(false) {
        let mut c = CONV.lock();
        c.messages = messages;
        c.last = Instant::now();
    }
    Ok(())
}
