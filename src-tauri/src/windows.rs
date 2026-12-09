//! Windows: one small frameless window per enabled widget, pinned to the
//! desktop layer (behind normal apps, survives Win+D - same trick as
//! a-miras/desktop-widgets: make the window an "owned" window of Progman),
//! plus the Jarvis voice overlay, pop-up widgets, settings and the tray.
use crate::config;
use crate::nodes;
use once_cell::sync::{Lazy, OnceCell};
use parking_lot::Mutex;
use serde_json::json;
use std::collections::HashMap;
use std::time::Duration;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent, Wry};

const COL_PX: f64 = 110.0;
const ROW_PX: f64 = 72.0;

pub fn widget_label(id: &str) -> String {
    format!("w-{id}")
}

// ------------------------------------------------------------ desktop pinning

#[cfg(windows)]
fn send_to_bottom(win: &WebviewWindow) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, HWND_BOTTOM, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE};
    if let Ok(h) = win.hwnd() {
        unsafe {
            let _ = SetWindowPos(HWND(h.0), Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE);
        }
    }
}

#[cfg(windows)]
fn pin_to_desktop(win: &WebviewWindow) {
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SetWindowLongPtrW, GWLP_HWNDPARENT};
    if let Ok(h) = win.hwnd() {
        unsafe {
            if let Ok(progman) = FindWindowW(w!("Progman"), PCWSTR::null()) {
                SetWindowLongPtrW(HWND(h.0), GWLP_HWNDPARENT, progman.0 as isize);
            }
        }
    }
    send_to_bottom(win);
}

#[cfg(not(windows))]
fn send_to_bottom(_: &WebviewWindow) {}
#[cfg(not(windows))]
fn pin_to_desktop(_: &WebviewWindow) {}

// ------------------------------------------------------------ widgets

static SAVE_PENDING: Lazy<Mutex<HashMap<String, (Option<(f64, f64)>, Option<(f64, f64)>)>>> = Lazy::new(|| Mutex::new(HashMap::new()));

/// Moves/resizes fire continuously while dragging - batch them up and write
/// the config once things settle.
fn queue_bounds_save(id: &str, pos: Option<(f64, f64)>, size: Option<(f64, f64)>) {
    let first = {
        let mut p = SAVE_PENDING.lock();
        let first = p.is_empty();
        let e = p.entry(id.to_string()).or_insert((None, None));
        if pos.is_some() {
            e.0 = pos;
        }
        if size.is_some() {
            e.1 = size;
        }
        first
    };
    if first {
        tauri::async_runtime::spawn(async {
            tokio::time::sleep(Duration::from_millis(600)).await;
            let pending: Vec<_> = SAVE_PENDING.lock().drain().collect();
            config::update(|c| {
                for (id, (pos, size)) in pending {
                    let w = c.widgets.entry(id).or_default();
                    if let Some((x, y)) = pos {
                        w.x = Some(x);
                        w.y = Some(y);
                    }
                    if let Some((wd, ht)) = size {
                        w.width = Some(wd);
                        w.height = Some(ht);
                    }
                }
            });
        });
    }
}

fn default_position(app: &AppHandle, index: usize, w: f64) -> (f64, f64) {
    // Stack down the right edge of the primary monitor, then wrap left.
    let (mx, my, mw, mh, scale) = app
        .primary_monitor()
        .ok()
        .flatten()
        .map(|m| (m.position().x as f64, m.position().y as f64, m.size().width as f64, m.size().height as f64, m.scale_factor()))
        .unwrap_or((0.0, 0.0, 1920.0, 1080.0, 1.0));
    let (mx, my, mw, mh) = (mx / scale, my / scale, mw / scale, mh / scale);
    let per_col = ((mh - 80.0) / 260.0).max(1.0) as usize;
    let col = index / per_col;
    let row = index % per_col;
    (mx + mw - 28.0 - w - col as f64 * (w + 16.0), my + 28.0 + row as f64 * 260.0)
}

pub fn create_widget(app: &AppHandle, id: &str) -> tauri::Result<()> {
    let label = widget_label(id);
    if app.get_webview_window(&label).is_some() {
        return Ok(());
    }
    let Some(m) = nodes::manifest(id) else { return Ok(()) };
    let cfg = config::get();
    let st = cfg.widgets.get(id).cloned().unwrap_or_default();
    let w = st.width.unwrap_or((m.default_size.w * COL_PX).max(220.0));
    let h = st.height.unwrap_or((m.default_size.h * ROW_PX).max(140.0));
    let (x, y) = match (st.x, st.y) {
        (Some(x), Some(y)) if on_some_monitor(app, x, y) => (x, y),
        _ => default_position(app, cfg.widgets.values().filter(|w| w.enabled).count(), w),
    };
    let win = WebviewWindowBuilder::new(app, &label, WebviewUrl::App(format!("widget.html?node={id}").into()))
        .title(&m.label)
        .inner_size(w, h)
        .position(x, y)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .skip_taskbar(true)
        .resizable(true)
        .focused(false)
        .visible(!cfg.widgets_hidden)
        .build()?;
    pin_to_desktop(&win);

    let id_owned = id.to_string();
    let win2 = win.clone();
    win.on_window_event(move |e| match e {
        WindowEvent::Moved(p) => {
            let s = win2.scale_factor().unwrap_or(1.0);
            queue_bounds_save(&id_owned, Some((p.x as f64 / s, p.y as f64 / s)), None);
        }
        WindowEvent::Resized(sz) => {
            let s = win2.scale_factor().unwrap_or(1.0);
            if sz.width > 0 && sz.height > 0 {
                queue_bounds_save(&id_owned, None, Some((sz.width as f64 / s, sz.height as f64 / s)));
            }
        }
        // Clicking a widget brings it forward - push it back to the desktop layer.
        WindowEvent::Focused(false) => send_to_bottom(&win2),
        WindowEvent::Destroyed => nodes::stop_polling(&id_owned),
        _ => {}
    });
    nodes::start_polling(app, id);
    Ok(())
}

fn on_some_monitor(app: &AppHandle, x: f64, y: f64) -> bool {
    app.available_monitors()
        .map(|ms| {
            ms.iter().any(|m| {
                let s = m.scale_factor();
                let (mx, my) = (m.position().x as f64 / s, m.position().y as f64 / s);
                let (mw, mh) = (m.size().width as f64 / s, m.size().height as f64 / s);
                x + 40.0 > mx && y + 40.0 > my && x < mx + mw - 40.0 && y < my + mh - 40.0
            })
        })
        .unwrap_or(true)
}

pub fn close_widget(app: &AppHandle, id: &str) {
    if let Some(w) = app.get_webview_window(&widget_label(id)) {
        let _ = w.close();
    }
    nodes::stop_polling(id);
}

pub fn set_widget_enabled(app: &AppHandle, id: &str, enabled: bool) {
    config::update(|c| c.widgets.entry(id.to_string()).or_default().enabled = enabled);
    if enabled {
        let _ = create_widget(app, id);
    } else {
        close_widget(app, id);
    }
    let _ = app.emit("settings-changed", json!({}));
}

pub fn set_widgets_hidden(app: &AppHandle, hidden: bool) {
    config::update(|c| c.widgets_hidden = hidden);
    for (label, w) in app.webview_windows() {
        if label.starts_with("w-") {
            let _ = if hidden { w.hide() } else { w.show() };
            if !hidden {
                send_to_bottom(&w);
            }
        }
    }
    refresh_tray();
}

pub fn set_locked(app: &AppHandle, locked: bool) {
    config::update(|c| c.locked = locked);
    let _ = app.emit("widgets-locked", locked);
    refresh_tray();
}

/// First launch of the Rust app: carry over which tiles were on screen in
/// the Electron grid's active preset, roughly where they were.
fn migrate_layout(app: &AppHandle) {
    let path = crate::util::home().join("dashboard").join("layouts.json");
    let Ok(l) = crate::util::read_json(&path) else { return };
    let active = l["activePreset"].as_str().unwrap_or("Default");
    let Some(screens) = l["presets"][active].as_object() else { return };
    let mut monitors: Vec<_> = app.available_monitors().unwrap_or_default();
    monitors.sort_by_key(|m| m.position().x);
    config::update(|c| {
        for (screen, items) in screens {
            let Some(m) = monitors.get(screen.parse::<usize>().unwrap_or(0)).or(monitors.first()) else { continue };
            let s = m.scale_factor();
            let wa = m.work_area();
            let (mx, my, mw, mh) =
                (wa.position.x as f64 / s, wa.position.y as f64 / s, wa.size.width as f64 / s, wa.size.height as f64 / s);
            let col = mw / 12.0;
            // The old grid used 70px rows + 8px gaps and simply clipped what
            // didn't fit; squeeze rows so the whole saved layout is on screen.
            let rows = items.as_array().into_iter().flatten().map(|it| it["y"].as_f64().unwrap_or(0.0) + it["h"].as_f64().unwrap_or(1.0)).fold(1.0, f64::max);
            let row = ((mh - 52.0) / rows).min(78.0);
            for it in items.as_array().into_iter().flatten() {
                let Some(id) = it["id"].as_str() else { continue };
                let g = |k: &str| it[k].as_f64().unwrap_or(0.0);
                let w = c.widgets.entry(id.to_string()).or_default();
                w.enabled = true;
                w.x = Some(mx + g("x") * col + 8.0);
                w.y = Some(my + 44.0 + g("y") * row);
                w.width = Some((g("w") * col - 12.0).max(200.0));
                w.height = Some((g("h") * row - 12.0).max(100.0));
            }
        }
    });
}

pub fn open_initial_widgets(app: &AppHandle) {
    if config::get().widgets.is_empty() {
        migrate_layout(app);
    }
    if config::get().widgets.is_empty() {
        // brand-new install: a sensible starter set
        for id in ["voice-control", "pc-stats", "weather", "world-clock", "google-calendar", "spotify"] {
            config::update(|c| c.widgets.entry(id.to_string()).or_default().enabled = true);
        }
    }
    for (id, w) in config::get().widgets {
        if w.enabled {
            if let Err(e) = create_widget(app, &id) {
                log::error!("widget {id}: {e}");
            }
        }
    }
}

// ------------------------------------------------------------ overlay + popups

pub fn create_overlay(app: &AppHandle) -> tauri::Result<()> {
    let (w, h) = (620.0, 460.0);
    let (x, y) = app
        .primary_monitor()
        .ok()
        .flatten()
        .map(|m| {
            let s = m.scale_factor();
            (m.position().x as f64 / s + (m.size().width as f64 / s - w) / 2.0, m.position().y as f64 / s + 24.0)
        })
        .unwrap_or((650.0, 24.0));
    WebviewWindowBuilder::new(app, "overlay", WebviewUrl::App("overlay.html".into()))
        .title("Jarvis")
        .inner_size(w, h)
        .position(x, y)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .visible(false)
        .build()?;
    Ok(())
}

/// Show the voice HUD. `input` = also focus the type-a-command box.
pub fn show_overlay(app: &AppHandle, input: bool) {
    if let Some(w) = app.get_webview_window("overlay") {
        let _ = w.set_ignore_cursor_events(false);
        let _ = w.show();
        if input {
            let _ = w.set_focus();
        }
        let _ = app.emit_to("overlay", "overlay-open", json!({ "input": input }));
    }
}

pub fn hide_overlay(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("overlay") {
        let _ = w.hide();
    }
}

/// "Show me the weather" - pop the real widget up front for a few seconds.
/// How long a voice-summoned widget popup stays up.
const POPUP_SECS: u64 = 15;

/// Close popup-{id} POPUP_SECS after the *latest* show: re-showing an open
/// popup restarts its countdown instead of leaving an older timer to cut it
/// short (or none at all).
fn schedule_popup_close(app: &AppHandle, id: &str) {
    static GENS: Lazy<parking_lot::Mutex<std::collections::HashMap<String, u64>>> = Lazy::new(Default::default);
    let gen = {
        let mut g = GENS.lock();
        let e = g.entry(id.to_string()).or_insert(0);
        *e += 1;
        *e
    };
    let app2 = app.clone();
    let id2 = id.to_string();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(POPUP_SECS)).await;
        if GENS.lock().get(&id2).copied() != Some(gen) {
            return; // shown again since - that show owns the close
        }
        if let Some(w) = app2.get_webview_window(&format!("popup-{id2}")) {
            let _ = w.close();
        }
        if app2.get_webview_window(&widget_label(&id2)).is_none() {
            nodes::stop_polling(&id2);
        }
    });
}

pub fn show_popup(app: &AppHandle, id: &str) {
    let label = format!("popup-{id}");
    if let Some(w) = app.get_webview_window(&label) {
        let _ = w.show();
        schedule_popup_close(app, id);
        return;
    }
    let Some(m) = nodes::manifest(id) else { return };
    let (w, h) = ((m.default_size.w * COL_PX).clamp(300.0, 620.0), (m.default_size.h * ROW_PX).clamp(200.0, 640.0));
    // Beside the voice overlay, never on top of its reply bubble: right of
    // it if that fits on the monitor, else left, else below it.
    let (x, y) = app
        .get_webview_window("overlay")
        .and_then(|o| {
            let s = o.scale_factor().ok()?;
            let p = o.outer_position().ok()?;
            let sz = o.outer_size().ok()?;
            let (ox, oy, ow, oh) = (p.x as f64 / s, p.y as f64 / s, sz.width as f64 / s, sz.height as f64 / s);
            let m = o.current_monitor().ok()??;
            let (mx, my) = (m.position().x as f64 / s, m.position().y as f64 / s);
            let (mw, mh) = (m.size().width as f64 / s, m.size().height as f64 / s);
            let gap = 12.0;
            let y = (oy + 60.0).min(my + mh - h - 56.0).max(my + 8.0);
            if ox + ow + gap + w <= mx + mw - 8.0 {
                Some((ox + ow + gap, y))
            } else if ox - gap - w >= mx + 8.0 {
                Some((ox - gap - w, y))
            } else {
                Some((ox + (ow - w) / 2.0, (oy + oh + gap).min(my + mh - h - 56.0)))
            }
        })
        .unwrap_or((700.0, 520.0));
    let built = WebviewWindowBuilder::new(app, &label, WebviewUrl::App(format!("widget.html?node={id}&popup=1").into()))
        .title(&m.label)
        .inner_size(w, h)
        .position(x, y)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        .build();
    match built {
        Ok(_) => {
            nodes::start_polling(app, id);
            schedule_popup_close(app, id);
        }
        Err(e) => log::warn!("popup {id}: {e}"),
    }
}

pub fn open_settings(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("settings") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
        return;
    }
    let _ = WebviewWindowBuilder::new(app, "settings", WebviewUrl::App("settings.html".into()))
        .title("Jarvis Settings")
        .inner_size(780.0, 860.0)
        .min_inner_size(560.0, 500.0)
        .center()
        .build();
}

// ------------------------------------------------------------ tray

struct TrayItems {
    visible: CheckMenuItem<Wry>,
    locked: CheckMenuItem<Wry>,
    muted: CheckMenuItem<Wry>,
}

static TRAY: OnceCell<TrayItems> = OnceCell::new();

pub fn refresh_tray() {
    if let Some(t) = TRAY.get() {
        let c = config::get();
        let _ = t.visible.set_checked(!c.widgets_hidden);
        let _ = t.locked.set_checked(c.locked);
        let _ = t.muted.set_checked(c.voice.muted);
    }
}

pub fn create_tray(app: &AppHandle) -> tauri::Result<()> {
    let c = config::get();
    let ask = MenuItem::with_id(app, "ask", "Ask Jarvis…\tCtrl+Alt+Space", true, None::<&str>)?;
    let visible = CheckMenuItem::with_id(app, "visible", "Show widgets\tCtrl+Alt+J", true, !c.widgets_hidden, None::<&str>)?;
    let locked = CheckMenuItem::with_id(app, "locked", "Lock widget positions", true, c.locked, None::<&str>)?;
    let muted = CheckMenuItem::with_id(app, "muted", "Mute microphone\tCtrl+Alt+M", true, c.voice.muted, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "Settings…", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Jarvis", true, None::<&str>)?;
    let sep = || PredefinedMenuItem::separator(app);
    let menu = Menu::with_items(app, &[&ask, &sep()?, &visible, &locked, &muted, &sep()?, &settings, &quit])?;
    let _ = TRAY.set(TrayItems { visible, locked, muted });

    TrayIconBuilder::with_id("jarvis")
        .icon(app.default_window_icon().cloned().expect("icon"))
        .tooltip("J.A.R.V.I.S.")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id().as_ref() {
            "ask" => show_overlay(app, true),
            "visible" => set_widgets_hidden(app, !config::get().widgets_hidden),
            "locked" => set_locked(app, !config::get().locked),
            "muted" => crate::voice::set_muted(!config::get().voice.muted),
            "settings" => open_settings(app),
            "quit" => {
                log::info!("quit from tray");
                self::quit(app)
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show_overlay(tray.app_handle(), true);
            }
        })
        .build(app)?;
    Ok(())
}

/// Clean shutdown: stop the Claude Code child first so it never outlives Jarvis.
pub fn quit(app: &AppHandle) {
    crate::ai::claude_cli::shutdown();
    app.exit(0);
}
