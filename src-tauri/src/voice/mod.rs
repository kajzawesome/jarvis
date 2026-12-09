//! Voice controller. The mic is always open while Jarvis runs; everything is
//! transcribed locally, but only speech addressed to Jarvis ("Jarvis, ...",
//! "... Jarvis?") - or anything said in the few seconds after a reply - is
//! sent to Claude. Saying "Jarvis, stop" while it talks cuts it off.
pub mod listen;
pub mod models;
pub mod speak;

use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

#[derive(Default)]
struct Shared {
    state: String,
    detail: String,
    device: String,
    awake_until: Option<Instant>,
    last_heard: String,
    last_reply: String,
    reply_buf: String,
}

static SHARED: Lazy<Mutex<Shared>> = Lazy::new(|| Mutex::new(Shared { state: "loading".into(), ..Default::default() }));
static READY: AtomicBool = AtomicBool::new(false);
static THINKING: AtomicBool = AtomicBool::new(false);
/// True while Jarvis is saying its short "Yes?" after a bare wake word -
/// whatever the user says over it is the actual request, not echo.
static ACKING: AtomicBool = AtomicBool::new(false);
/// Whether the reply being spoken earns a follow-up window. Only requests
/// that used the wake word (or were typed) do: a follow-up answered without
/// the wake word does not re-open it, so a phone call or room chatter can't
/// keep Jarvis awake indefinitely.
static OPEN_WINDOW: AtomicBool = AtomicBool::new(true);

/// Back to passive listening if nothing is in flight (e.g. speech that
/// flipped us to "hearing" turned out to be noise / not for Jarvis).
fn settle() {
    if speak::SPEAKING.load(Ordering::SeqCst) || THINKING.load(Ordering::SeqCst) {
        return;
    }
    let state = SHARED.lock().state.clone();
    if state == "hearing" || state == "awake" {
        set_state(if awake() { "awake" } else { idle_state() });
    }
}

fn app() -> Option<&'static AppHandle> {
    crate::nodes::app()
}

fn emit(event: &str, payload: Value) {
    if let Some(a) = app() {
        let _ = a.emit(event, payload);
    }
}

fn set_state(state: &str) {
    let detail = {
        let mut s = SHARED.lock();
        if s.state != state {
            log::info!("voice: {} -> {state}", s.state);
        }
        s.state = state.to_string();
        s.detail.clone()
    };
    emit("voice-state", json!({ "state": state, "detail": detail }));
}

pub fn set_detail(detail: &str) {
    let state = {
        let mut s = SHARED.lock();
        s.detail = detail.to_string();
        s.state.clone()
    };
    emit("voice-state", json!({ "state": state, "detail": detail }));
}

pub(crate) fn set_device_label(d: String) {
    SHARED.lock().device = d;
}

pub fn listening_enabled() -> bool {
    READY.load(Ordering::Relaxed) && !crate::config::get().voice.muted
}

fn awake() -> bool {
    SHARED.lock().awake_until.map(|t| Instant::now() < t).unwrap_or(false)
}

/// Close the follow-up window right away so normal talk stops reaching Jarvis.
fn end_conversation() {
    ACKING.store(false, Ordering::SeqCst);
    OPEN_WINDOW.store(false, Ordering::SeqCst);
    SHARED.lock().awake_until = None;
    log::info!("conversation ended by user");
    set_state(idle_state());
}

fn idle_state() -> &'static str {
    if crate::config::get().voice.muted { "muted" } else { "listening" }
}

// ------------------------------------------------------------ public API

pub fn status() -> Value {
    let s = SHARED.lock();
    let cfg = crate::config::get();
    json!({
        "state": s.state, "detail": s.detail, "muted": cfg.voice.muted, "enabled": cfg.voice.enabled,
        "device": s.device, "wakeWords": cfg.voice.wake_words, "engine": speak::engine_name(),
        "sttModel": cfg.voice.whisper_model, "aiModel": cfg.ai.model,
        "lastHeard": s.last_heard, "lastReply": s.last_reply,
        "hasAnthropicKey": crate::util::env("ANTHROPIC_API_KEY").is_some(),
        "aiBackend": crate::ai::backend_name(),
        "aiReady": crate::ai::available(),
        "hasElevenLabsKey": crate::util::env("ELEVENLABS_API_KEY").is_some(),
    })
}

pub fn set_muted(muted: bool) {
    crate::config::update(|c| c.voice.muted = muted);
    if muted {
        stop_speaking();
        SHARED.lock().awake_until = None;
    }
    if READY.load(Ordering::Relaxed) {
        set_state(idle_state());
    }
    crate::windows::refresh_tray();
}

pub fn stop_speaking() {
    speak::stop();
    THINKING.store(false, Ordering::SeqCst);
}

/// Spoken + shown, without going through Claude (timers, alerts, tests).
pub fn announce(text: &str) {
    let gen = speak::GEN.load(Ordering::SeqCst);
    emit("voice-reply", json!({ "text": text, "done": true, "fresh": true }));
    SHARED.lock().last_reply = text.to_string();
    speak::say(text, gen);
}

/// Typed command from the overlay input or the voice tile - same path as speech.
pub fn submit_text(text: String) {
    let t = text.trim().to_string();
    if !t.is_empty() {
        OPEN_WINDOW.store(true, Ordering::SeqCst);
        dispatch(t, false);
    }
}

// ------------------------------------------------------------ pipeline callbacks

pub(crate) fn emit_level(rms: f32) {
    emit("voice-level", json!(rms));
}

pub(crate) fn on_speech_activity(active: bool) {
    if active && awake() && !speak::SPEAKING.load(Ordering::Relaxed) && !THINKING.load(Ordering::Relaxed) {
        set_state("hearing");
    }
}

pub(crate) fn on_speaking_sentence(_text: &str) {
    set_state("speaking");
}

pub(crate) fn on_speech_finished() {
    ACKING.store(false, Ordering::SeqCst);
    if THINKING.load(Ordering::SeqCst) {
        return; // more sentences are on the way
    }
    if !OPEN_WINDOW.load(Ordering::SeqCst) {
        SHARED.lock().awake_until = None;
        set_state(idle_state());
        return;
    }
    let secs = crate::config::get().voice.followup_secs;
    SHARED.lock().awake_until = Some(Instant::now() + Duration::from_secs(secs));
    set_state("awake");
    // drop back to passive listening once the follow-up window closes
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(secs) + Duration::from_millis(200)).await;
        let still = { matches!(SHARED.lock().state.as_str(), "awake" | "hearing") };
        if still && !awake() && !speak::SPEAKING.load(Ordering::SeqCst) && !THINKING.load(Ordering::SeqCst) {
            set_state(idle_state());
        }
    });
}

static WAKE_RE: Lazy<Mutex<(Vec<String>, regex::Regex)>> = Lazy::new(|| Mutex::new((vec![], regex::Regex::new("$^").unwrap())));

fn wake_regex() -> regex::Regex {
    let words = crate::config::get().voice.wake_words;
    let mut cache = WAKE_RE.lock();
    if cache.0 != words {
        // Whisper's usual spellings of "Jarvis" are folded in.
        let mut alts: Vec<String> = words.iter().map(|w| regex::escape(&w.to_lowercase())).collect();
        if words.iter().any(|w| w.eq_ignore_ascii_case("jarvis")) {
            alts.extend(["jarvis'?s?", "jarvas", "jervis", "javis", "jarvys"].map(String::from));
        }
        let pat = format!(r"(?i)\b(?:(?:hey|hi|ok|okay|yo)[\s,]+)?(?:{})\b[\s,.!?:;-]*", alts.join("|"));
        *cache = (words, regex::Regex::new(&pat).unwrap());
    }
    cache.1.clone()
}

/// Whisper's stock hallucinations on noise/breath.
fn is_junk(t: &str) -> bool {
    let l = t.to_lowercase();
    let l = l.trim_matches(|c: char| !c.is_alphanumeric());
    l.is_empty()
        || ["you", "thank you", "thanks for watching", "bye", "uh", "um", "hmm", "blank_audio", "music", "silence"].contains(&l)
        || t.starts_with('[') || t.starts_with('(')
}

pub(crate) fn on_transcript(text: String) {
    if !listening_enabled() || is_junk(&text) {
        settle();
        return;
    }
    SHARED.lock().last_heard = text.clone();
    let re = wake_regex();
    let addressed = re.is_match(&text);
    let command = re.replace_all(&text, " ").trim().trim_matches(|c: char| c == ',' || c == '.' || c == ' ').to_string();

    let busy = speak::SPEAKING.load(Ordering::SeqCst) || THINKING.load(Ordering::SeqCst);
    if busy && !addressed && ACKING.load(Ordering::SeqCst) {
        // The user didn't wait for "Yes?" to finish.
        stop_speaking();
        OPEN_WINDOW.store(true, Ordering::SeqCst);
        emit("voice-transcript", json!({ "text": text, "accepted": true }));
        dispatch(text, true);
        return;
    }
    if busy {
        // While talking the mic also hears Jarvis itself - only react when
        // explicitly addressed (barge-in).
        if !addressed {
            // ...except a short "thanks" / "bye" / "stop": the user wants
            // out now (e.g. back to a call), not after the reply finishes.
            if command.split_whitespace().count() <= 5 && is_stop_phrase(&command) {
                stop_speaking();
                end_conversation();
                emit("voice-transcript", json!({ "text": text, "accepted": true }));
            }
            return;
        }
        stop_speaking();
        if command.is_empty() || is_stop_phrase(&command) {
            end_conversation();
            emit("voice-transcript", json!({ "text": text, "accepted": true }));
            return;
        }
    }

    if addressed {
        emit("voice-transcript", json!({ "text": text, "accepted": true }));
        if command.split_whitespace().count() == 0 {
            // just "Jarvis" - acknowledge and open the follow-up window
            let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
            let ack = ["Yes?", "At your service.", "Listening.", "Go ahead."][nanos as usize % 4];
            THINKING.store(false, Ordering::SeqCst);
            ACKING.store(true, Ordering::SeqCst);
            announce(ack);
            return;
        }
        OPEN_WINDOW.store(true, Ordering::SeqCst);
        dispatch(command, true);
    } else if awake() {
        emit("voice-transcript", json!({ "text": text, "accepted": true }));
        OPEN_WINDOW.store(false, Ordering::SeqCst);
        dispatch(text, true);
    } else {
        settle();
    }
}

fn is_stop_phrase(t: &str) -> bool {
    let l = t.to_lowercase().replace('\u{2019}', "'");
    let l = l.trim_matches(|c: char| !c.is_alphanumeric());
    if ["stop", "cancel", "never mind", "nevermind", "that's all", "that is all", "quiet", "shut up", "enough", "thanks", "thank you", "be quiet",
        "bye", "goodbye", "good bye", "bye bye", "later", "see ya", "see you", "peace", "peace out", "dismissed", "go away", "i'm done", "we're done",
        "done", "that's enough", "good night", "goodnight", "thanks bye", "ok bye", "okay bye", "cheers"]
        .contains(&l)
    {
        return true;
    }
    // Conversation closers: "No, I'm good." / "No thanks, that's it." /
    // "No, I don't need anything else." (a bare "no" or "okay" is not one -
    // it may be an answer to a question).
    static CLOSING: Lazy<regex::Regex> = Lazy::new(|| {
        regex::Regex::new(concat!(
            r"^(?:(?:no|nope|nah|okay|ok|alright|great|perfect|cool)[\s,.!]*)?",
            r"(?:thanks|thank you|no thanks|that's it|that is it|that's all|i'm good|i am good|all good|nothing(?: else)?|",
            r"i don't need anything(?: else)?|i do not need anything(?: else)?|that will be all|that'll be all|",
            r"bye|goodbye|good bye|bye bye|see ya|see you(?: later)?|later|peace(?: out)?|i'm done|we're done|that's enough|good night|goodnight|cheers)",
            r"(?:[\s,.!]*(?:thanks|thank you|bye|goodbye|jarvis|buddy|man|sir))*$"
        ))
        .unwrap()
    });
    l.split_whitespace().count() <= 8 && CLOSING.is_match(l)
}

fn dispatch(command: String, spoken: bool) {
    ACKING.store(false, Ordering::SeqCst);
    SHARED.lock().awake_until = None;
    if is_stop_phrase(&command) {
        stop_speaking();
        end_conversation();
        return;
    }
    let lower = command.to_lowercase();
    if ["stop listening", "mute", "mute yourself", "go to sleep", "mute the microphone"].iter().any(|p| lower.trim_end_matches('.') == *p) {
        announce("Going quiet. Press Control Alt M when you need me.");
        set_muted(true);
        return;
    }
    let gen = speak::stop(); // new request supersedes anything still talking
    THINKING.store(true, Ordering::SeqCst);
    SHARED.lock().reply_buf.clear();
    set_state("thinking");
    if let Some(a) = app() {
        crate::windows::show_overlay(a, false);
    }
    emit("voice-request", json!({ "text": command, "spoken": spoken }));
    tauri::async_runtime::spawn(async move {
        let result = crate::ai::ask(&command, gen, |chunk| {
            if gen != speak::GEN.load(Ordering::SeqCst) {
                return;
            }
            emit("voice-reply", json!({ "text": chunk, "done": false }));
            SHARED.lock().reply_buf.push_str(chunk);
        }, |sentence| {
            if gen == speak::GEN.load(Ordering::SeqCst) {
                speak::say(sentence, gen);
            }
        })
        .await;
        let current = gen == speak::GEN.load(Ordering::SeqCst);
        THINKING.store(false, Ordering::SeqCst);
        if !current {
            return;
        }
        match result {
            Ok(()) => {
                let reply = { SHARED.lock().reply_buf.clone() };
                SHARED.lock().last_reply = reply;
                emit("voice-reply", json!({ "text": "", "done": true }));
                if !speak::SPEAKING.load(Ordering::SeqCst) {
                    on_speech_finished();
                }
            }
            Err(e) => {
                log::error!("ai: {e:#}");
                emit("voice-reply", json!({ "text": format!("{e}"), "done": true, "error": true }));
                let msg = format!("{e:#}").to_lowercase();
                let spoken = if msg.contains("usage limit") || msg.contains("rate limit") || msg.contains("limit reached") {
                    "You've hit your Claude usage limit for now. I'll be able to answer again once it resets."
                } else if msg.contains("claude code") {
                    "I couldn't reach Claude Code. Make sure it's installed and signed in."
                } else if msg.contains("credit balance") {
                    "My Anthropic account is out of credit. Top it up in the Anthropic console and I'll be right back."
                } else if msg.contains("401") || msg.contains("authentication") || msg.contains("no anthropic") {
                    "I don't have a working Anthropic key. Add one in Settings."
                } else {
                    "Sorry, I couldn't reach my brain just now."
                };
                speak::say(spoken, gen);
                set_state(idle_state());
            }
        }
    });
}

// ------------------------------------------------------------ startup

pub fn start(app: AppHandle) {
    if let Err(e) = speak::start() {
        log::error!("tts: {e}");
    }
    let cfg = crate::config::get().voice;
    if !cfg.enabled {
        set_state("disabled");
        return;
    }
    tauri::async_runtime::spawn(async move {
        let progress = |msg: String| set_detail(&msg);
        set_state("loading");
        if let Err(e) = models::ensure_stt(&cfg.whisper_model, &progress).await {
            set_detail(&format!("Speech model download failed: {e}"));
            set_state("error");
            return;
        }
        set_detail("Starting microphone…");
        let (dev, model, thr) = (cfg.input_device.clone(), cfg.whisper_model.clone(), cfg.vad_threshold);
        let started = tauri::async_runtime::spawn_blocking(move || listen::start(dev, model, thr)).await;
        match started {
            Ok(Ok(())) => {
                READY.store(true, Ordering::SeqCst);
                set_detail("");
                set_state(idle_state());
                let _ = app.emit("toast", json!({ "title": "JARVIS ONLINE", "body": "Say \"Jarvis\" followed by anything." }));
            }
            Ok(Err(e)) => {
                set_detail(&format!("Microphone/speech engine failed: {e}"));
                set_state("error");
            }
            Err(e) => {
                set_detail(&format!("Speech engine crashed: {e}"));
                set_state("error");
            }
        }
        // Offline voice in the background (also the fallback if ElevenLabs is down).
        let voice = crate::config::get().voice.piper_voice;
        match models::ensure_piper(&voice, &|_m: String| {}).await {
            Ok(()) => speak::PIPER_READY.store(true, Ordering::SeqCst),
            Err(e) => log::warn!("offline voice download failed: {e}"),
        }
    });
}
