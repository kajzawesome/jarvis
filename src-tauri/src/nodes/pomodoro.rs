//! 25/5 focus timer, in-memory (resets with the app, like before).
use crate::util::payload;
use anyhow::Result;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::time::Instant;

const WORK_SEC: i64 = 25 * 60;
const BREAK_SEC: i64 = 5 * 60;

struct State {
    work: bool,
    running: bool,
    remaining: i64,
    started: Option<Instant>,
}

static STATE: Lazy<Mutex<State>> = Lazy::new(|| Mutex::new(State { work: true, running: false, remaining: WORK_SEC, started: None }));

fn total(s: &State) -> i64 {
    if s.work { WORK_SEC } else { BREAK_SEC }
}

fn remaining(s: &State) -> i64 {
    match (s.running, s.started) {
        (true, Some(t)) => (s.remaining - t.elapsed().as_secs() as i64).max(0),
        _ => s.remaining,
    }
}

pub async fn collect() -> Value {
    let mut s = STATE.lock();
    let mut just_finished = false;
    if s.running && remaining(&s) <= 0 {
        just_finished = true;
        s.running = false;
        s.work = !s.work;
        s.remaining = total(&s);
        s.started = None;
        let msg = if s.work { "Break's over. Back to work." } else { "Focus block done. Take five." };
        super::toast("FOCUS TIMER", msg);
        crate::voice::announce(msg);
    }
    payload(
        "pomodoro",
        "ok",
        json!({ "mode": if s.work { "work" } else { "break" }, "running": s.running, "remainingSec": remaining(&s), "totalSec": total(&s), "justFinished": just_finished }),
    )
}

pub fn start() {
    let mut s = STATE.lock();
    if !s.running {
        s.running = true;
        s.started = Some(Instant::now());
    }
}

pub fn pause() {
    let mut s = STATE.lock();
    if s.running {
        s.remaining = remaining(&s);
        s.running = false;
        s.started = None;
    }
}

pub async fn action(name: &str, _args: &[Value]) -> Result<Value> {
    match name {
        "start" => start(),
        "pause" => pause(),
        "reset" => {
            let mut s = STATE.lock();
            s.running = false;
            s.started = None;
            s.remaining = total(&s);
        }
        "skip" => {
            let mut s = STATE.lock();
            s.work = !s.work;
            s.running = false;
            s.started = None;
            s.remaining = total(&s);
        }
        _ => return super::unknown_action(name),
    }
    Ok(Value::Null)
}
