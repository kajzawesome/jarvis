//! Persistent app settings (jarvis.config.json in the Jarvis folder,
//! gitignored - widget positions are per-machine). Secrets stay in .env.
use crate::util::home;
use once_cell::sync::Lazy;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct WidgetState {
    pub enabled: bool,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub width: Option<f64>,
    pub height: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceConfig {
    /// Master switch: when false the mic stream is never opened.
    pub enabled: bool,
    /// Mic is open but nothing is acted on (tray / Ctrl+Alt+M).
    pub muted: bool,
    /// Substring of the input device name; empty = Windows default mic.
    pub input_device: String,
    pub wake_words: Vec<String>,
    /// After Jarvis answers, keep listening without the wake word this long.
    pub followup_secs: u64,
    /// "base.en" (fast) or "small.en" (more accurate, slower on CPU).
    pub whisper_model: String,
    /// "auto" = ElevenLabs when ELEVENLABS_API_KEY is set, else Piper.
    pub tts: String,
    pub piper_voice: String,
    pub piper_speed: f32,
    pub vad_threshold: f32,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            muted: false,
            input_device: String::new(),
            wake_words: vec!["jarvis".into()],
            followup_secs: 8,
            whisper_model: "base.en".into(),
            tts: "auto".into(),
            piper_voice: "en_GB-alan-medium".into(),
            piper_speed: 1.05,
            vad_threshold: 0.5,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AiConfig {
    pub model: String,
    pub effort: String,
    /// Forget the conversation after this many idle seconds.
    pub session_idle_secs: u64,
    /// "auto" | "claude-code" (Claude subscription via the Claude Code CLI) | "api" (ANTHROPIC_API_KEY).
    pub backend: String,
    /// Path to claude.exe; empty = find it automatically.
    pub claude_path: String,
}

impl Default for AiConfig {
    fn default() -> Self {
        // Haiku carried over from the Electron version's choice (it was on
        // claude-haiku-4-5); current-generation Haiku keeps voice replies fast.
        Self { model: "claude-haiku-5-5".into(), effort: "low".into(), session_idle_secs: 300, backend: "auto".into(), claude_path: String::new() }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub theme: String,
    pub mode: String,
    pub locked: bool,
    pub widgets_hidden: bool,
    pub autostart: bool,
    pub briefing_time: String,
    pub last_briefing_date: Option<String>,
    pub widgets: BTreeMap<String, WidgetState>,
    pub voice: VoiceConfig,
    pub ai: AiConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: "green".into(),
            mode: "dark".into(),
            locked: false,
            widgets_hidden: false,
            autostart: false,
            briefing_time: "08:00".into(),
            last_briefing_date: None,
            widgets: BTreeMap::new(),
            voice: VoiceConfig::default(),
            ai: AiConfig::default(),
        }
    }
}

fn path() -> PathBuf {
    home().join("jarvis.config.json")
}

static CONFIG: Lazy<RwLock<Config>> = Lazy::new(|| RwLock::new(load()));

fn load() -> Config {
    if let Ok(text) = std::fs::read_to_string(path()) {
        if let Ok(cfg) = serde_json::from_str::<Config>(&text) {
            return cfg;
        }
    }
    // First run of the Rust app: carry over theme/briefing settings from the
    // old Electron dashboard/config.json if it's still around.
    let mut cfg = Config::default();
    if let Ok(v) = crate::util::read_json(&home().join("dashboard").join("config.json")) {
        if let Some(t) = v.get("theme").and_then(|x| x.as_str()) {
            cfg.theme = t.into();
        }
        if let Some(m) = v.get("mode").and_then(|x| x.as_str()) {
            cfg.mode = m.into();
        }
        if let Some(b) = v.get("briefingTime").and_then(|x| x.as_str()) {
            cfg.briefing_time = b.into();
        }
        cfg.last_briefing_date = v.get("lastBriefingDate").and_then(|x| x.as_str()).map(String::from);
    }
    cfg
}

pub fn get() -> Config {
    CONFIG.read().clone()
}

pub fn update(f: impl FnOnce(&mut Config)) -> Config {
    let mut guard = CONFIG.write();
    f(&mut guard);
    let snapshot = guard.clone();
    drop(guard);
    if let Ok(text) = serde_json::to_string_pretty(&snapshot) {
        let _ = std::fs::write(path(), text);
    }
    snapshot
}
