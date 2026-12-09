//! Text-to-speech playback thread. Sentences arrive one at a time while
//! Claude is still streaming; each is synthesized and appended to a rodio
//! Sink straight away, so sentence N+1 is being fetched while N plays.
//!
//! Engines: ElevenLabs (streamed PCM, when ELEVENLABS_API_KEY is set and
//! tts != "piper") with local Piper as fallback / offline voice.
use super::models;
use anyhow::{anyhow, Result};
use futures_util::StreamExt;
use once_cell::sync::{Lazy, OnceCell};
use rodio::buffer::SamplesBuffer;
use rodio::{OutputStreamBuilder, Sink};
use sherpa_rs::tts::{VitsTts, VitsTtsConfig};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

struct Job {
    text: String,
    gen: u64,
}

static TX: OnceCell<mpsc::Sender<Job>> = OnceCell::new();
/// Bumped by stop(): queued/playing audio from older generations is dropped.
pub static GEN: AtomicU64 = AtomicU64::new(0);
pub static SPEAKING: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
static PIPER_FAILED: Lazy<parking_lot::Mutex<Option<String>>> = Lazy::new(|| parking_lot::Mutex::new(None));

fn default_output_name() -> Option<String> {
    use cpal::traits::{DeviceTrait, HostTrait};
    cpal::default_host().default_output_device().and_then(|d| d.name().ok())
}

pub fn engine_name() -> String {
    let cfg = crate::config::get().voice;
    if cfg.tts != "piper" && crate::util::env("ELEVENLABS_API_KEY").is_some() { "elevenlabs".into() } else { "piper".into() }
}

pub fn say(text: &str, gen: u64) {
    let text = clean(text);
    if text.is_empty() {
        return;
    }
    if let Some(tx) = TX.get() {
        let _ = tx.send(Job { text, gen });
    }
}

pub fn stop() -> u64 {
    STOP.store(true, Ordering::SeqCst);
    GEN.fetch_add(1, Ordering::SeqCst) + 1
}

/// Strip things that sound bad read aloud.
fn clean(t: &str) -> String {
    let re_url = regex::Regex::new(r"https?://\S+").unwrap();
    let t = re_url.replace_all(t, "the link");
    t.replace(['*', '#', '`', '_'], "").replace("  ", " ").trim().to_string()
}

pub fn start() -> Result<()> {
    let (tx, rx) = mpsc::channel::<Job>();
    TX.set(tx).map_err(|_| anyhow!("speaker already started"))?;
    std::thread::Builder::new().name("jarvis-tts".into()).spawn(move || {
        let mut stream = match OutputStreamBuilder::open_default_stream() {
            Ok(s) => s,
            Err(e) => {
                log::error!("no audio output: {e}");
                return;
            }
        };
        stream.log_on_drop(false);
        let mut sink = Sink::connect_new(stream.mixer());
        let mut piper: Option<VitsTts> = None;
        let mut active = false;
        // Follow the Windows default output (headphones <-> speakers) - only
        // switched while idle so a sentence is never cut off.
        let mut out_name = default_output_name();
        let mut last_check = std::time::Instant::now();
        loop {
            if !active && last_check.elapsed() > Duration::from_millis(1500) {
                last_check = std::time::Instant::now();
                let now = default_output_name();
                if now.is_some() && now != out_name {
                    match OutputStreamBuilder::open_default_stream() {
                        Ok(mut s) => {
                            s.log_on_drop(false);
                            sink = Sink::connect_new(s.mixer());
                            stream = s;
                            log::info!("speaker: {}", now.as_deref().unwrap_or("?"));
                            out_name = now;
                        }
                        Err(e) => log::warn!("speaker switch failed: {e}"),
                    }
                }
            }
            if STOP.swap(false, Ordering::SeqCst) {
                sink.stop();
                sink = Sink::connect_new(stream.mixer());
            }
            match rx.recv_timeout(Duration::from_millis(40)) {
                Ok(job) => {
                    if job.gen != GEN.load(Ordering::SeqCst) {
                        continue;
                    }
                    active = true;
                    SPEAKING.store(true, Ordering::SeqCst);
                    super::on_speaking_sentence(&job.text);
                    let mut spoken = false;
                    if engine_name() == "elevenlabs" {
                        match eleven_stream(&job.text, job.gen, &sink) {
                            Ok(()) => spoken = true,
                            Err(e) => log::warn!("ElevenLabs failed, falling back to Piper: {e}"),
                        }
                    }
                    if !spoken && job.gen == GEN.load(Ordering::SeqCst) {
                        if piper.is_none() {
                            piper = load_piper();
                        }
                        if let Some(p) = piper.as_mut() {
                            let speed = crate::config::get().voice.piper_speed.max(0.5);
                            match p.create(&job.text, 0, speed) {
                                Ok(a) => sink.append(SamplesBuffer::new(1, a.sample_rate, a.samples)),
                                Err(e) => log::error!("piper: {e}"),
                            }
                        }
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if active && sink.empty() {
                        active = false;
                        SPEAKING.store(false, Ordering::SeqCst);
                        super::on_speech_finished();
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    })?;
    Ok(())
}

/// Set once ensure_piper has fully downloaded *and unpacked* the voice.
/// Checking for the .onnx alone is not enough: tar creates it before it has
/// finished writing, and sherpa-onnx crashes (null handle) on a bad model.
pub static PIPER_READY: AtomicBool = AtomicBool::new(false);

fn load_piper() -> Option<VitsTts> {
    let voice = crate::config::get().voice.piper_voice;
    let f = models::piper_files(&voice);
    if !PIPER_READY.load(Ordering::SeqCst) || !(f.model.is_file() && f.tokens.is_file() && f.data_dir.is_dir()) {
        let mut failed = PIPER_FAILED.lock();
        if failed.is_none() {
            *failed = Some("offline voice not downloaded yet".into());
            super::set_detail("Offline voice is still downloading - replies are text-only for now.");
        }
        return None;
    }
    Some(VitsTts::new(VitsTtsConfig {
        model: f.model.to_string_lossy().into(),
        tokens: f.tokens.to_string_lossy().into(),
        data_dir: f.data_dir.to_string_lossy().into(),
        length_scale: 1.0,
        noise_scale: 0.667,
        noise_scale_w: 0.8,
        silence_scale: 0.2,
        onnx_config: sherpa_rs::OnnxConfig { provider: "cpu".into(), num_threads: 2, debug: false },
        ..Default::default()
    }))
}

/// ElevenLabs streaming endpoint, raw 24 kHz 16-bit PCM appended to the sink
/// as it arrives (first audio in ~300 ms with the flash model).
fn eleven_stream(text: &str, gen: u64, sink: &Sink) -> Result<()> {
    let key = crate::util::env("ELEVENLABS_API_KEY").ok_or_else(|| anyhow!("no key"))?;
    // "Daniel" - a calm British premade voice. Override with ELEVENLABS_VOICE_ID.
    let voice = crate::util::env("ELEVENLABS_VOICE_ID").unwrap_or_else(|| "onwK4e9ZLuTAKqWW03F9".into());
    let model = crate::util::env("ELEVENLABS_MODEL").unwrap_or_else(|| "eleven_flash_v2_5".into());
    tauri::async_runtime::block_on(async {
        let res = crate::util::HTTP
            .post(format!("https://api.elevenlabs.io/v1/text-to-speech/{voice}/stream?output_format=pcm_24000"))
            .header("xi-api-key", key)
            .json(&serde_json::json!({ "text": text, "model_id": model, "voice_settings": { "stability": 0.5, "similarity_boost": 0.8 } }))
            .send()
            .await?;
        if !res.status().is_success() {
            let s = res.status();
            let body = res.text().await.unwrap_or_default();
            return Err(anyhow!("HTTP {s}: {}", body.chars().take(200).collect::<String>()));
        }
        let mut stream = res.bytes_stream();
        let mut carry: Option<u8> = None;
        while let Some(chunk) = stream.next().await {
            if gen != GEN.load(Ordering::SeqCst) {
                return Ok(()); // interrupted
            }
            let chunk = chunk?;
            let mut bytes: Vec<u8> = Vec::with_capacity(chunk.len() + 1);
            if let Some(c) = carry.take() {
                bytes.push(c);
            }
            bytes.extend_from_slice(&chunk);
            if bytes.len() % 2 == 1 {
                carry = bytes.pop();
            }
            let samples: Vec<f32> = bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
            if !samples.is_empty() {
                sink.append(SamplesBuffer::new(1, 24_000, samples));
            }
        }
        Ok(())
    })
}
