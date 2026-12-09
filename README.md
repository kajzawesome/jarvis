# Jarvis

A personal command center in the spirit of Tony Stark's J.A.R.V.I.S. Small HUD widgets live on your Windows desktop, and a voice assistant is always listening. Say **"Jarvis, ..."**: it transcribes you locally, asks Claude, and answers out loud. It can check the weather or a forecast, look things up on the web, play Spotify, launch apps, read your calendar, report on your repos and PC, and more.

**Made by [KAJ Jacobs](https://github.com/kajzawesome).** Native Windows app in Rust ([Tauri 2](https://tauri.app)).

**Widget inspiration:** [a-miras/desktop-widgets](https://github.com/a-miras/desktop-widgets). Each widget is its own small transparent window pinned to the desktop layer, so it stays behind your apps and survives Win+D.

---

## Get it running

You need Windows 10 or 11.

1. **Install the build tools (one time):**
   - [Rust](https://rustup.rs)
   - [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with **Desktop development with C++** (includes the Windows SDK)
   - [LLVM](https://github.com/llvm/llvm-project/releases): the speech engine's bindings need `libclang`
   - WebView2 is already part of Windows.
2. **Give Jarvis a brain.** Pick one:
   - **Your Claude subscription (recommended, no API cost).** Install [Claude Code](https://claude.com/claude-code) (the CLI, or the VS Code/Cursor extension) and sign in. Jarvis finds it automatically and keeps one background session open. Usage counts against your plan's limits. That session can search the web and use Jarvis's own tools, but it has no access to your files or shell.
   - **An Anthropic API key**, pay per use: put `ANTHROPIC_API_KEY` in `.env`. This mode has no web access.
3. **Add your keys.** Copy [.env.example](.env.example) to `.env` and fill in what you want, or paste keys into **Settings → Keys** later. Every key is optional: a widget without its key shows "not configured". Each node's README says where its key comes from.
4. **Build**, in PowerShell from `src-tauri\`:
   ```powershell
   New-Item -ItemType Directory -Force target\release\deps | Out-Null   # first build only
   cmd /c ".\cargo-msvc.cmd build --release"                           # sets up MSVC + libclang, then runs cargo
   ```
5. **Create shortcuts:** `powershell -ExecutionPolicy Bypass -File scripts\create-desktop-shortcut.ps1`. This adds a **Jarvis** icon and a **Jarvis Start-Stop** icon (desktop and Start menu), and pins the tray icon next to the clock.
6. **Launch.** The first launch downloads the speech models (~250 MB: Whisper, Silero VAD, a Piper voice) into `models\`. After that, Jarvis is listening within a few seconds of starting.

Optional: `ELEVENLABS_API_KEY` gives a much better voice. Without it, Jarvis uses an offline Piper voice. To start Jarvis with Windows, tick **start with Windows** in Settings.

## Shortcuts

| Shortcut | What it does |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>J</kbd> | **Start or stop Jarvis.** Works even while it's closed. Handy before gaming or streaming. |
| <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Space</kbd> | Type to Jarvis instead of talking |
| <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>M</kbd> | Mute or unmute the mic |
| <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>J</kbd> | Hide or show every widget |
| Tray icon (arc reactor) | Ask, show/hide widgets, lock/unlock, mute, **Settings…**, Quit |

The start/stop hotkey comes from the Start-menu shortcut that `create-desktop-shortcut.ps1` makes. Windows can take a moment, or one sign-out, to register it.

## Talking to Jarvis

- **Wake word:** *"Jarvis, what's on my calendar today?"* Saying just "Jarvis" gets a "Yes?"; your next sentence goes through.
- **Follow-up window:** after a reply you can answer without the wake word. Room conversation or a phone call can't keep it awake: a reply to a follow-up doesn't open another one.
- **Hanging up:** "thanks", "bye", "that's all", "I'm done", "stop" and similar end the conversation at once, even mid-reply and without saying "Jarvis".
- **Things to try:**
  - "Will it rain this weekend?" / "Forecast for Chicago Friday"
  - "How's Nvidia doing and where's it headed?". For anything about the future, Jarvis looks it up live and gives where things stand, what it means, and a forecast. When it can't forecast, it gives takeaways to judge for yourself.
  - "Who won last night?". When it doesn't know, it says so, opens the search in your browser, and answers from what it finds.
  - "Play my gym playlist" / "skip" / "volume 40", "Open Discord" ("Done, sir.")
  - "What's on my calendar tomorrow?" / "Add dentist Tuesday at 3"
  - "Status of my Jarvis repo", "How's my PC doing?", "Give me my briefing"
- **Audio devices:** the mic and voice follow your Windows default devices. Swap headphones for speakers and Jarvis follows within a couple of seconds. Pick a fixed mic in Settings if you'd rather.
- **Privacy:** audio never leaves your PC. Speech is transcribed locally and only the text goes to Claude. ElevenLabs, if enabled, receives the reply text it speaks.

## Nodes

Every widget is a **node**: a folder with a manifest and a renderer, backed by a Rust module. Jarvis's voice can pop up any of them ("show me the weather") and read their data.

| Node | What it covers | Needs |
|---|---|---|
| [pc-stats](pc-stats/README.md) | CPU/GPU/RAM/disk/uptime, temps, fans | — |
| [weather](weather/README.md) | Current conditions + 16-day forecast by voice ([Open-Meteo](https://open-meteo.com)) | — |
| [weather-alerts](weather-alerts/README.md) | Severe weather alerts (US, NWS), toasts on new ones | — |
| [google-calendar](google-calendar/README.md) | Upcoming events; add events by voice | Google OAuth client |
| [spotify](spotify/README.md) | Now playing, playback controls, play a playlist/artist/song by voice | Spotify app + CONNECT (Premium for control) |
| [twitch](twitch/README.md) | Live status, viewers, followers/subs | Twitch app |
| [streamlabs](streamlabs/README.md) | Start/stop stream and recording | Streamlabs token |
| [github-activity](github-activity/README.md) | Recent activity, pushed/starred/pinned repos | username (+ token for pinned) |
| [dev-workspace](dev-workspace/README.md) | Open editor windows + git state of your VS Code projects | — |
| [docker-images](docker-images/README.md) | Containers and images, start the daemon | Docker |
| [router-network](router-network/README.md) | WAN status + online devices (ASUSWRT routers) | router login |
| [network-speed](network-speed/README.md) | Download/upload test (Cloudflare) | — |
| [down-tracker](down-tracker/README.md) | Uptime monitor for any HTTP/TCP target | — |
| [system-health](system-health/README.md) | Every node's status + Jarvis's own uptime | — |
| [productivity](productivity/README.md) | Deadlines + job-application tracker | — |
| [todo](todo/README.md) / [quick-capture](quick-capture/README.md) | Kanban task board / one-line task entry | — |
| [pomodoro](pomodoro/README.md) | 25/5 focus timer | — |
| [desktop-links](desktop-links/README.md) | App/folder/URL launcher tiles; "open ___" by voice | — |
| [clipboard-history](clipboard-history/README.md) | Rolling clipboard history | — |
| [rgb-control](rgb-control/README.md) | OpenRGB lighting | OpenRGB SDK server |
| [tech-news](tech-news/README.md) | Top Hacker News stories | — |
| [exchange-rate](exchange-rate/README.md) | Currency rate | — |
| [world-clock](world-clock/README.md) | Local + a second time zone | — |
| [voice-control](voice-control/README.md) | Voice pipeline status, mute/test/type | — |
| [connectors](connectors/README.md) | Planned integration hub (e.g. Discord) | — |
| [ai-agents](ai-agents/README.md) | Placeholder: status board for background agents | — |
| [example-node](example-node/README.md) | **Template**: copy it to build your own | — |

Voice-only extras (no widget):
- **repo status** for any git repo on your PC
- **"look at my screen"**: Jarvis reads the window you have open
- **web search and fetch**

## Make your own node

**Copy [example-node/](example-node/)**: its README walks through every step. In short:

1. **A folder** at the repo root with a `node.json`:
   ```json
   { "id": "my-node", "label": "MY NODE", "widget": "./widget.js", "refreshMs": 60000, "defaultSize": { "w": 4, "h": 3 } }
   ```
   `defaultSize` is in grid units (~110 px per column, ~72 px per row). `refreshMs` is how often the node is polled while its widget is open; `0` means once.
2. **A Rust module** `src-tauri/src/nodes/my_node.rs`:
   - `pub async fn collect() -> Value` returns `util::payload("my-node", "ok", json!({...}))`. Use states like `not_configured` or `error` when something's missing.
   - `pub async fn action(name: &str, args: &[Value]) -> Result<Value>` handles widget buttons.
   - Register both in the `nodes!` table in [nodes/mod.rs](src-tauri/src/nodes/mod.rs).
   - Read secrets with `util::env("MY_KEY")`, and add the key to `ENV_KEYS` in [commands.rs](src-tauri/src/commands.rs) so it appears in Settings → Keys.
3. **`widget.js`** exports `render(container, data)`, called with every new payload.
   - Use the shared HUD classes (`.stat-block`, `.row`, `.meter`, `.status-pill`, `.chip`, `.hud-btn`, ... in [ui/hud.css](ui/hud.css)) and it picks up the theme automatically.
   - Buttons call `require('./collector.js').doThing(arg)`, which runs your Rust `action("doThing", [arg])` and re-renders.
   - `window.jarvisToast(title, body)` shows an alert; `await window.jarvisPrompt(msg, default)` asks for text.
4. **Voice (optional):** any node already works with "show me ___" and "what's my ___". For real actions, add a tool in [ai/tools.rs](src-tauri/src/ai/tools.rs): a name, a description of when to use it, a JSON schema, and a match arm that runs it. The subscription brain and the API brain both pick it up.

Good examples: [pc-stats](pc-stats/) (simple polling), [down-tracker](down-tracker/) (in-tile form + toasts), [spotify](spotify/) and [twitch](twitch/) (OAuth with a local callback).

## How it fits together

```
Jarvis/
├── .env / .env.example     your keys (never committed)
├── jarvis.config.json      per-machine state: widget positions, theme, voice/AI settings (created on first run)
├── models/                 downloaded speech models (not in git)
├── src-tauri/src/
│   ├── lib.rs              startup: tray, overlay, widgets, voice, hotkeys, daily briefing, memory watchdog
│   ├── windows.rs          per-widget windows pinned to the desktop, overlay, popups, tray, settings
│   ├── voice/              mic → Silero VAD → Whisper → wake word → brain → ElevenLabs / Piper
│   ├── ai/                 Claude Code session + local MCP tool server, API client, tools, utilities
│   └── nodes/              one module per node: collect() + action(name, args)
├── ui/                     widget host, voice overlay (the orb), settings, shared HUD css/theme
├── scripts/                shortcuts, autostart helpers
└── <node>/                 one folder per node: node.json + widget.js + README.md
```

- **Widgets:** each is a frameless transparent window owned by the desktop. **Unlock** (tray or Settings) to drag and resize; positions are saved. Only open widgets are polled.
- **Look:** Settings has 9 accent colors plus light/dark mode, applied live. [ui/theme.js](ui/theme.js) derives every shade from one hex per accent.

## Credits

- **Created by [KAJ Jacobs](https://github.com/kajzawesome).**
- **[a-miras/desktop-widgets](https://github.com/a-miras/desktop-widgets)**: the inspiration and approach for the desktop-pinned widgets.
- [Tauri](https://tauri.app); [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) / [sherpa-rs](https://github.com/thewh1teagle/sherpa-rs) (Whisper, Silero VAD, Piper); [cpal](https://github.com/RustAudio/cpal) / [rodio](https://github.com/RustAudio/rodio) (audio); [Open-Meteo](https://open-meteo.com) (weather); [Claude Code](https://claude.com/claude-code) (the default brain).

## License

[MIT](LICENSE): use it, fork it, send a PR with a new node or a fix.
