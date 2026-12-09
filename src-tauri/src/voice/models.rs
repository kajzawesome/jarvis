//! First-run download of the local speech models (sherpa-onnx releases) into
//! <jarvis>/models. Archives are .tar.bz2; Windows 10+ ships bsdtar as
//! tar.exe, which handles bzip2, so no extra decompression crates.
use anyhow::{anyhow, Result};
use futures_util::StreamExt;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;

const BASE: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download";

pub fn dir() -> PathBuf {
    crate::util::home().join("models")
}

pub struct WhisperFiles {
    pub encoder: PathBuf,
    pub decoder: PathBuf,
    pub tokens: PathBuf,
}

pub struct PiperFiles {
    pub model: PathBuf,
    pub tokens: PathBuf,
    pub data_dir: PathBuf,
}

pub fn vad_path() -> PathBuf {
    dir().join("silero_vad.onnx")
}

pub fn whisper_files(model: &str) -> WhisperFiles {
    let d = dir().join(format!("sherpa-onnx-whisper-{model}"));
    WhisperFiles {
        encoder: d.join(format!("{model}-encoder.int8.onnx")),
        decoder: d.join(format!("{model}-decoder.int8.onnx")),
        tokens: d.join(format!("{model}-tokens.txt")),
    }
}

pub fn piper_files(voice: &str) -> PiperFiles {
    let d = dir().join(format!("vits-piper-{voice}"));
    PiperFiles { model: d.join(format!("{voice}.onnx")), tokens: d.join("tokens.txt"), data_dir: d.join("espeak-ng-data") }
}

async fn download(url: &str, dest: &Path, label: &str, progress: &(dyn Fn(String) + Send + Sync)) -> Result<()> {
    let res = crate::util::HTTP.get(url).timeout(std::time::Duration::from_secs(3600)).send().await?;
    if !res.status().is_success() {
        return Err(anyhow!("download {url} failed: HTTP {}", res.status()));
    }
    let total = res.content_length().unwrap_or(0);
    let tmp = dest.with_extension("part");
    let mut file = tokio::fs::File::create(&tmp).await?;
    let mut got: u64 = 0;
    let mut last_pct = 101;
    let mut stream = res.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        file.write_all(&chunk).await?;
        got += chunk.len() as u64;
        if total > 0 {
            let pct = got * 100 / total;
            if pct != last_pct && pct % 5 == 0 {
                last_pct = pct;
                progress(format!("Downloading {label}… {pct}%"));
            }
        }
    }
    file.flush().await?;
    drop(file);
    tokio::fs::rename(&tmp, dest).await?;
    Ok(())
}

async fn fetch_archive(name: &str, label: &str, progress: &(dyn Fn(String) + Send + Sync)) -> Result<()> {
    std::fs::create_dir_all(dir())?;
    let archive = dir().join(format!("{name}.tar.bz2"));
    let url = if name.starts_with("vits-") { format!("{BASE}/tts-models/{name}.tar.bz2") } else { format!("{BASE}/asr-models/{name}.tar.bz2") };
    download(&url, &archive, label, progress).await?;
    progress(format!("Unpacking {label}…"));
    let d = dir();
    crate::util::run(
        "tar",
        &["-xjf", &archive.to_string_lossy(), "-C", &d.to_string_lossy()],
        None,
        600_000,
    )
    .await?;
    let _ = std::fs::remove_file(&archive);
    Ok(())
}

pub async fn ensure_stt(model: &str, progress: &(dyn Fn(String) + Send + Sync)) -> Result<()> {
    std::fs::create_dir_all(dir())?;
    if !vad_path().exists() {
        download(&format!("{BASE}/asr-models/silero_vad.onnx"), &vad_path(), "voice detector", progress).await?;
    }
    let w = whisper_files(model);
    if !(w.encoder.exists() && w.decoder.exists() && w.tokens.exists()) {
        fetch_archive(&format!("sherpa-onnx-whisper-{model}"), &format!("Whisper {model}"), progress).await?;
        // The archive also carries the fp32 weights; only int8 is used.
        let d = dir().join(format!("sherpa-onnx-whisper-{model}"));
        for f in [format!("{model}-encoder.onnx"), format!("{model}-decoder.onnx")] {
            let _ = std::fs::remove_file(d.join(f));
        }
        let _ = std::fs::remove_dir_all(d.join("test_wavs"));
    }
    Ok(())
}

pub async fn ensure_piper(voice: &str, progress: &(dyn Fn(String) + Send + Sync)) -> Result<()> {
    let p = piper_files(voice);
    if !(p.model.exists() && p.tokens.exists() && p.data_dir.exists()) {
        fetch_archive(&format!("vits-piper-{voice}"), "offline voice", progress).await?;
    }
    Ok(())
}
