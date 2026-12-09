# voice-control

Two independent ways to talk to Jarvis:

1. **Push-to-talk, free/local** — click **SPEAK A COMMAND**, say one of the fixed phrases listed on the tile, it runs immediately. No API key, no cost, nothing sent to a third-party AI.
2. **Hands-free wake word, AI-routed** — click **ENABLE WAKE WORD**, then say "hey Jarvis" followed by anything in natural phrasing (not an exact command list) — e.g. "hey Jarvis, how's the weather" or "hey Jarvis, is my stream live". This routes through [dashboard/ai-router.js](../dashboard/ai-router.js) (Claude, needs `ANTHROPIC_API_KEY` in `.env`) and answers via the [popout overlay](../dashboard/overlay/) — `Control+Alt+Space` — with a real spoken reply (Chromium's built-in TTS) and, for anything with its own tile (weather, pc-stats, etc.), that tile popped open right there too. Without a key, this path just no-ops silently on the overlay side (shows "needs ANTHROPIC_API_KEY") rather than falling back to path 1's commands — the two are separate registries by design (see below).

The AI-routed path can also **write**, not just read: "add a task to fix the login bug", "add a deadline for my capstone Friday", "put an interview on my calendar Tuesday at 2pm" all create real entries (quick-capture's task list, productivity's deadlines, a real Google Calendar event) — see the `add_task`/`add_deadline`/`add_calendar_event` tools in `ai-router.js`. It also remembers the last few exchanges within one open popout session, so a follow-up like "what about tomorrow" after a weather question works without repeating context - closing the popout (Escape, click away, or the hotkey again) clears that memory for the next time.

There's also a **proactive morning briefing**: once a day (default 8:00 AM local, configurable via `briefingTime` in `dashboard/config.json`), the popout surfaces on its own with a short spoken summary of upcoming deadlines, today's calendar, weather, and recent GitHub activity - then auto-hides itself after ~25s without stealing keyboard focus from whatever you're doing. You can also ask for it anytime ("hey Jarvis, give me my briefing").

## Status: 🟡 built, needs live mic verification

## ⚠️ Important caveat

This uses the browser's built-in `SpeechRecognition` API (Chromium/Electron's implementation of the Web Speech API). Electron's support for this has historically been inconsistent — some versions need an internet connection (routes audio to Google's speech service), and it isn't always enabled in every Electron build. **I couldn't test this end-to-end myself** (no way to speak into a microphone from here) — the tile will show "Speech recognition isn't available in this Electron build" if the API genuinely doesn't exist in this Electron version, but if it exists and just doesn't work well in practice (bad accuracy, doesn't pick up audio, etc.), you'll need to tell me what actually happens when you try it.

**If it doesn't work at all**, the realistic fallback is a real local speech-to-text engine (e.g. `whisper.cpp` or `vosk` running locally, no cloud dependency) wired in instead of the browser API — a bigger lift, not started.

## Commands (see `COMMANDS` in `collector.js` for the exact list + patterns)

- "focus mode" / "focus layout" — switch to the `focus` preset
- "default layout" — switch to the `default` preset
- "start timer" / "pause timer" — pomodoro controls
- "run speed test" — triggers the network speed test
- "cpu usage" — reports current CPU load
- "turn rgb red/green/blue/white/off" — sets all detected OpenRGB devices to a color

## Adding more commands

Each entry in `COMMANDS` (in `collector.js`) is `{ patterns: [RegExp, ...], description, run(transcript) }` — patterns are tried in order, first match wins, `run()` does the actual work (usually calling another node's `collector.js` directly — see `loadSibling()`) and returns a short string that gets toasted back to you so you know it registered. Add a new entry there for any other action you want voice-controlled; no other wiring needed, the widget just reads the list to render both the recognizer's command matching and the on-tile reference list.

## Design choice: two separate registries, not one

The wake-word/AI path and the push-to-talk/regex path are deliberately independent rather than one unified system: `dashboard/ai-router.js` owns its own `TOOLS` list (Claude tool-calling schemas), this file's `COMMANDS` array stays exactly as it was. That means the free path keeps working with zero cost/config even if `ai-router.js` changes or the API key is missing/invalid — nothing about wake-word AI routing can break the original fixed-command path. Both ultimately call the same underlying node `collector.js` functions (`loadSibling()` here, `loadCollector()`/`loadNode()` in `ai-router.js`), just via two different front doors.

Wake-word detection itself is done by watching continuous `SpeechRecognition` transcripts for "jarvis" (see `WAKE_RE`/`startWakeRecognizer()`) rather than a dedicated wake-word model (openWakeWord, Porcupine, etc.) — reuses the same Web Speech API this file already depended on instead of adding an ONNX runtime + model files as a new dependency. If wake-word accuracy turns out to be poor in practice, that's the natural next upgrade.
