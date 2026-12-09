//! Last 15 clipboard entries (text + image thumbnails), polled on a
//! background thread once the widget is first shown.
use crate::util::{arg_str, payload};
use anyhow::Result;
use base64::Engine;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::time::Duration;

const MAX: usize = 15;
const THUMB: u32 = 96;

static HISTORY: Lazy<Mutex<Vec<Value>>> = Lazy::new(|| Mutex::new(Vec::new()));
static STARTED: once_cell::sync::OnceCell<()> = once_cell::sync::OnceCell::new();

fn thumb_data_url(img: &arboard::ImageData) -> Option<String> {
    let buf = image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.to_vec())?;
    let t = image::imageops::thumbnail(&buf, THUMB, THUMB);
    let mut png = Vec::new();
    t.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
    Some(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png)))
}

fn start_polling() {
    STARTED.get_or_init(|| {
        std::thread::spawn(|| {
            let Ok(mut cb) = arboard::Clipboard::new() else { return };
            let mut last_text = cb.get_text().ok();
            let mut last_img_sig: Option<(usize, usize, u64)> = None;
            loop {
                std::thread::sleep(Duration::from_millis(1500));
                if let Ok(img) = cb.get_image() {
                    // cheap signature instead of comparing megabytes of pixels
                    let sum = img.bytes.iter().step_by(97).fold(0u64, |a, b| a.wrapping_mul(31).wrapping_add(*b as u64));
                    let sig = (img.width, img.height, sum);
                    if last_img_sig != Some(sig) {
                        let first = last_img_sig.is_none();
                        last_img_sig = Some(sig);
                        if !first {
                            if let Some(t) = thumb_data_url(&img) {
                                let mut h = HISTORY.lock();
                                h.insert(0, json!({ "type": "image", "thumb": t }));
                                h.truncate(MAX);
                            }
                        }
                    }
                    continue;
                }
                if let Ok(text) = cb.get_text() {
                    if !text.is_empty() && last_text.as_deref() != Some(text.as_str()) {
                        last_text = Some(text.clone());
                        let mut h = HISTORY.lock();
                        h.retain(|e| !(e["type"] == "text" && e["value"] == text.as_str()));
                        h.insert(0, json!({ "type": "text", "value": text }));
                        h.truncate(MAX);
                    }
                }
            }
        });
    });
}

pub async fn collect() -> Value {
    start_polling();
    payload("clipboard-history", "ok", json!({ "history": HISTORY.lock().clone() }))
}

pub async fn action(name: &str, args: &[Value]) -> Result<Value> {
    match name {
        "copyToClipboard" => {
            let text = arg_str(args, 0);
            arboard::Clipboard::new()?.set_text(text)?;
            Ok(Value::Null)
        }
        _ => super::unknown_action(name),
    }
}
