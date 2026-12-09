//! Always-on capture: mic (cpal) -> 16 kHz mono -> Silero VAD -> Whisper.
//! Three threads so a slow transcription never drops audio:
//!   capture (owns the !Send cpal stream) -> process (resample + VAD +
//!   level meter) -> stt (Whisper) -> super::on_transcript().
use super::models;
use anyhow::{anyhow, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use sherpa_rs::silero_vad::{SileroVad, SileroVadConfig};
use sherpa_rs::whisper::{WhisperConfig, WhisperRecognizer};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const SR: u32 = 16_000;
const WINDOW: usize = 512;

/// Unix ms when the current Whisper call started, 0 when idle (for the memory watchdog).
pub static STT_BUSY_SINCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn input_device_names() -> Vec<String> {
    let host = cpal::default_host();
    host.input_devices().map(|it| it.filter_map(|d| d.name().ok()).collect()).unwrap_or_default()
}

fn pick_device(wanted: &str) -> Result<cpal::Device> {
    let host = cpal::default_host();
    if !wanted.is_empty() {
        let w = wanted.to_lowercase();
        if let Ok(mut devs) = host.input_devices() {
            if let Some(d) = devs.find(|d| d.name().map(|n| n.to_lowercase().contains(&w)).unwrap_or(false)) {
                return Ok(d);
            }
        }
        log::warn!("mic '{wanted}' not found, using default");
    }
    host.default_input_device().ok_or_else(|| anyhow!("no microphone found"))
}

/// Linear-interpolating resampler, stateful across chunks. Speech-band
/// content survives this fine for Whisper/VAD purposes.
struct Resampler {
    ratio: f64,
    /// fractional read position into `src`
    pos: f64,
    src: Vec<f32>,
}

impl Resampler {
    fn new(from: u32) -> Self {
        Self { ratio: from as f64 / SR as f64, pos: 0.0, src: Vec::new() }
    }

    fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if (self.ratio - 1.0).abs() < 1e-9 {
            out.extend_from_slice(input);
            return;
        }
        self.src.extend_from_slice(input);
        while self.pos + 1.0 < self.src.len() as f64 {
            let i = self.pos as usize;
            let frac = (self.pos - i as f64) as f32;
            let (a, b) = (self.src[i], self.src[i + 1]);
            out.push(a + (b - a) * frac);
            self.pos += self.ratio;
        }
        let consumed = (self.pos as usize).min(self.src.len());
        self.src.drain(..consumed);
        self.pos -= consumed as f64;
    }
}

/// Open `device` and stream 16-bit/float frames, downmixed to mono, as
/// (sample_rate, samples) chunks. `broken` is set if the device errors
/// (e.g. unplugged) so the capture loop can reopen.
fn open_mic(device: &cpal::Device, tx: mpsc::SyncSender<(u32, Vec<f32>)>, broken: std::sync::Arc<AtomicBool>) -> Result<cpal::Stream> {
    let supported = device.default_input_config()?;
    let rate = supported.sample_rate().0;
    let channels = supported.channels() as usize;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let to_mono = move |data: &[f32]| -> Vec<f32> {
        if channels <= 1 {
            return data.to_vec();
        }
        data.chunks(channels).map(|f| f.iter().sum::<f32>() / channels as f32).collect()
    };
    let err_fn = move |e| {
        log::warn!("mic stream error: {e}");
        broken.store(true, Ordering::SeqCst);
    };
    let stream = match format {
        cpal::SampleFormat::F32 => device.build_input_stream(&config, move |d: &[f32], _: &_| { let _ = tx.try_send((rate, to_mono(d))); }, err_fn, None)?,
        cpal::SampleFormat::I16 => device.build_input_stream(
            &config,
            move |d: &[i16], _: &_| {
                let f: Vec<f32> = d.iter().map(|s| *s as f32 / 32768.0).collect();
                let _ = tx.try_send((rate, to_mono(&f)));
            },
            err_fn,
            None,
        )?,
        cpal::SampleFormat::U16 => device.build_input_stream(
            &config,
            move |d: &[u16], _: &_| {
                let f: Vec<f32> = d.iter().map(|s| (*s as f32 - 32768.0) / 32768.0).collect();
                let _ = tx.try_send((rate, to_mono(&f)));
            },
            err_fn,
            None,
        )?,
        other => return Err(anyhow!("unsupported mic sample format {other:?}")),
    };
    stream.play()?;
    Ok(stream)
}

fn default_input_name() -> Option<String> {
    cpal::default_host().default_input_device().and_then(|d| d.name().ok())
}

pub fn start(device_name: String, whisper_model: String, vad_threshold: f32) -> Result<()> {
    // Bounded: if a stage stalls, drop audio instead of growing memory forever.
    let (audio_tx, audio_rx) = mpsc::sync_channel::<(u32, Vec<f32>)>(400);
    let (seg_tx, seg_rx) = mpsc::sync_channel::<Vec<f32>>(4);

    // --- capture thread: owns the (!Send) cpal stream. Follows the Windows
    // default mic unless a specific one is chosen in Settings, and reopens
    // when the device disappears or the default changes.
    let (ready_tx, ready_rx) = mpsc::channel::<Result<()>>();
    std::thread::Builder::new().name("jarvis-mic".into()).spawn(move || {
        let mut ready_tx = Some(ready_tx);
        let broken = std::sync::Arc::new(AtomicBool::new(false));
        loop {
            let opened = pick_device(&device_name).and_then(|d| {
                let label = d.name().unwrap_or_else(|_| "microphone".into());
                broken.store(false, Ordering::SeqCst);
                open_mic(&d, audio_tx.clone(), broken.clone()).map(|s| (s, label))
            });
            let (stream, label) = match opened {
                Ok(v) => v,
                Err(e) => {
                    if let Some(r) = ready_tx.take() {
                        let _ = r.send(Err(e));
                        return;
                    }
                    log::warn!("mic reopen failed: {e}");
                    std::thread::sleep(Duration::from_secs(3));
                    continue;
                }
            };
            log::info!("mic: {label}");
            super::set_device_label(label.clone());
            if let Some(r) = ready_tx.take() {
                let _ = r.send(Ok(()));
            }
            // A specific mic chosen in Settings is only reopened if it breaks.
            let follow_default = device_name.is_empty() || !label.to_lowercase().contains(&device_name.to_lowercase());
            loop {
                std::thread::sleep(Duration::from_secs(2));
                if broken.load(Ordering::SeqCst) {
                    break;
                }
                if follow_default {
                    if let Some(now) = default_input_name() {
                        if now != label {
                            log::info!("default mic changed to {now}");
                            break;
                        }
                    }
                }
            }
            drop(stream);
        }
    })?;
    ready_rx.recv_timeout(Duration::from_secs(10)).map_err(|_| anyhow!("mic did not start"))??;

    // --- process thread: resample, VAD, level meter
    let vad_cfg = SileroVadConfig {
        model: models::vad_path().to_string_lossy().into(),
        threshold: vad_threshold,
        min_silence_duration: 0.55, // end-of-utterance pause
        min_speech_duration: 0.25,
        max_speech_duration: 20.0,
        sample_rate: SR,
        window_size: WINDOW as i32,
        ..Default::default()
    };
    let mut vad = SileroVad::new(vad_cfg, 60.0).map_err(|e| anyhow!("VAD: {e}"))?;
    std::thread::Builder::new().name("jarvis-vad".into()).spawn(move || {
        let mut rs = Resampler::new(SR);
        let mut rate = SR;
        let mut buf: Vec<f32> = Vec::with_capacity(SR as usize);
        let mut last_level = Instant::now();
        let mut was_speech = false;
        while let Ok((chunk_rate, chunk)) = audio_rx.recv() {
            if chunk_rate != rate {
                rate = chunk_rate;
                rs = Resampler::new(rate);
            }
            if !super::listening_enabled() {
                buf.clear();
                if was_speech {
                    vad.clear();
                    was_speech = false;
                }
                continue;
            }
            rs.push(&chunk, &mut buf);
            while buf.len() >= WINDOW {
                let win: Vec<f32> = buf.drain(..WINDOW).collect();
                if last_level.elapsed() > Duration::from_millis(60) {
                    let rms = (win.iter().map(|s| s * s).sum::<f32>() / WINDOW as f32).sqrt();
                    super::emit_level(rms);
                    last_level = Instant::now();
                }
                vad.accept_waveform(win);
                let speech = vad.is_speech();
                if speech != was_speech {
                    was_speech = speech;
                    super::on_speech_activity(speech);
                }
                while !vad.is_empty() {
                    let seg = vad.front();
                    vad.pop();
                    if seg_tx.try_send(seg.samples).is_err() {
                        log::warn!("stt backlog full - dropped a speech segment");
                    }
                }
            }
        }
    })?;

    // --- STT thread
    let w = models::whisper_files(&whisper_model);
    let threads = std::thread::available_parallelism().map(|n| (n.get() / 2).clamp(2, 4) as i32).unwrap_or(4);
    let make = move || {
        WhisperRecognizer::new(WhisperConfig {
            encoder: w.encoder.to_string_lossy().into(),
            decoder: w.decoder.to_string_lossy().into(),
            tokens: w.tokens.to_string_lossy().into(),
            language: "en".into(),
            num_threads: Some(threads),
            ..Default::default()
        })
        .map_err(|e| anyhow!("Whisper: {e}"))
    };
    let mut whisper = make()?;
    std::thread::Builder::new().name("jarvis-stt".into()).spawn(move || {
        let mut done = 0u32;
        while let Ok(samples) = seg_rx.recv() {
            if samples.len() < (SR as f32 * 0.3) as usize || !super::listening_enabled() {
                continue;
            }
            // onnxruntime's arena keeps every buffer size it has ever seen;
            // a fresh recognizer now and then hands that memory back.
            done += 1;
            if done % 100 == 0 {
                drop(std::mem::replace(&mut whisper, match make() { Ok(w) => w, Err(e) => { log::warn!("{e}"); continue } }));
                log::info!("stt: recycled whisper after {done} transcriptions");
            }
            let t = Instant::now();
            STT_BUSY_SINCE.store(crate::util::unix_ms(), std::sync::atomic::Ordering::Relaxed);
            let text = whisper.transcribe(SR, &samples).text.trim().to_string();
            STT_BUSY_SINCE.store(0, std::sync::atomic::Ordering::Relaxed);
            log::info!("heard ({:.1}s audio, {} ms): {text}", samples.len() as f32 / SR as f32, t.elapsed().as_millis());
            if !text.is_empty() {
                super::on_transcript(text);
            }
        }
    })?;

    Ok(())
}
