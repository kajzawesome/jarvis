# example-node

The starting point for building a new node — a small, real, working example (not a disabled/half-built stub) that demonstrates the full contract: `node.json` manifest, a Rust module, [src-tauri/src/nodes/example_node.rs](../src-tauri/src/nodes/example_node.rs) (data + an action), `widget.js` (render + a button), and this README.

## Status: 🟢 active — genuinely works, safe to leave on your dashboard

Shows the current time (updates every 5s) and a click counter with a button, so you can see the whole refresh → render → action → re-render cycle live. Turn it on in Settings, resize its window (the time display scales with size), click the button a few times.

## Using this as a template

1. **Copy the whole folder** to `Jarvis/your-node-name/`.
2. Edit **`node.json`** — change `id` (must be unique, matches the folder convention but doesn't have to match the folder name exactly), `label` (what shows in the tile header/palette), and `defaultSize`.
3. **Copy `src-tauri/src/nodes/example_node.rs`** to `your_node_name.rs` and replace `collect()` with whatever your node fetches. It must return `payload(id, state, metrics)`. `action(name, args)` handles every `collector.<name>(...)` call your widget.js makes. Need a credential? Use `crate::util::env("KEY")` to read the root `.env`. Need to keep your own data? Copy the `read_json`/`write_json` pattern from `down_tracker.rs`.
4. **Register the module** in [src-tauri/src/nodes/mod.rs](../src-tauri/src/nodes/mod.rs). Add `pub mod your_node_name;` and a `"your-node-id" => your_node_name,` line to the `nodes!` table, then rebuild.
5. Edit **`widget.js`**. Replace the HTML in `render()`, and use the shared classes (`.stat-block`, `.stat-hero`, `.row`, `.status-pill`, `.hud-btn`, `.btn-row`, `.fit-zone`; see [ui/hud.css](../ui/hud.css)) instead of your own colors and fonts, so it follows the theme. `require('./collector.js')` still works: it returns a proxy that sends each call to your Rust `action()`.
6. Restart Jarvis and turn the node on in Settings.

A top-level folder with a `node.json` is discovered on launch, as long as its id has a Rust module in the `nodes!` table.

See the root [README.md](../README.md)'s "Adding a new node" section for the full contract in one place, or look at a real node for a specific pattern: [pc-stats/](../pc-stats/) (simple polling), [down-tracker/](../down-tracker/) (in-tile form + toasts), [twitch/](../twitch/) or [google-calendar/](../google-calendar/) (OAuth-with-a-local-callback-server), [down-tracker/](../down-tracker/) (in-tile add form + persisted JSON data).
