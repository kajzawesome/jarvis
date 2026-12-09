//! The voice tile: live status of the always-on listening pipeline.
use crate::util::payload;
use anyhow::Result;
use serde_json::Value;

pub async fn collect() -> Value {
    let s = crate::voice::status();
    let state = s["state"].as_str().unwrap_or("idle").to_string();
    payload("voice-control", &state, s)
}

pub async fn action(name: &str, args: &[Value]) -> Result<Value> {
    match name {
        "toggleMute" => {
            crate::voice::set_muted(!crate::config::get().voice.muted);
        }
        "ask" => crate::voice::submit_text(crate::util::arg_str(args, 0)),
        "stopSpeaking" => crate::voice::stop_speaking(),
        "testVoice" => crate::voice::announce("Good evening. All systems are online."),
        _ => return super::unknown_action(name),
    }
    Ok(Value::Null)
}
