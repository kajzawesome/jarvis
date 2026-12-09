//! J.A.R.V.I.S. - Tauri edition.
//!
//! Rust owns everything that used to be Node: data collection (nodes/),
//! the always-on voice pipeline (voice/), Claude (ai/), and the windows
//! (windows.rs). Each widget is a tiny HTML view that renders its node's
//! existing widget.js.
pub mod ai;
pub mod commands;
pub mod config;
pub mod nodes;
pub mod util;
pub mod voice;
pub mod windows;

use std::time::Duration;
use tauri::Manager;
use tauri_plugin_global_shortcut::{Code, Modifiers, ShortcutState};

fn briefing_loop(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        // give the mic / models a moment on login
        tokio::time::sleep(Duration::from_secs(90)).await;
        loop {
            let cfg = config::get();
            let now = chrono::Local::now();
            let today = now.format("%Y-%m-%d").to_string();
            let due = chrono::NaiveTime::parse_from_str(&cfg.briefing_time, "%H:%M").map(|t| now.time() >= t).unwrap_or(false);
            if due && cfg.last_briefing_date.as_deref() != Some(today.as_str()) && ai::available() {
                config::update(|c| c.last_briefing_date = Some(today.clone()));
                windows::show_overlay(&app, false);
                // Data goes in the message itself: the subscription backend has no tools to fetch it.
                let data = ai::tools::briefing_data().await;
                voice::submit_text(format!("Give me my morning briefing. Today's data: {data}"));
            }
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    });
}

/// Jarvis normally sits around 650 MB (speech models). Something in the
/// speech pipeline has twice grown until the PC crawled and the process
/// died; past LIMIT_MB, log what was running and restart cleanly instead.
fn memory_watchdog(app: tauri::AppHandle) {
    const LIMIT_MB: u64 = 2048;
    std::thread::Builder::new()
        .name("jarvis-memwatch".into())
        .spawn(move || {
            let pid = sysinfo::Pid::from_u32(std::process::id());
            let mut sys = sysinfo::System::new();
            let mut peak = 0u64;
            loop {
                std::thread::sleep(Duration::from_secs(10));
                sys.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
                let Some(p) = sys.process(pid) else { continue };
                let mb = p.virtual_memory().max(p.memory()) / (1024 * 1024);
                if mb > peak + 256 {
                    peak = mb;
                    log::info!("memory: {mb} MB");
                }
                if mb > LIMIT_MB {
                    let busy = voice::listen::STT_BUSY_SINCE.load(std::sync::atomic::Ordering::Relaxed);
                    let stt = if busy == 0 { "idle".to_string() } else { format!("busy {}s", util::unix_ms().saturating_sub(busy) / 1000) };
                    log::error!("memory watchdog: {mb} MB > {LIMIT_MB} MB (whisper {stt}) - restarting Jarvis");
                    app.restart();
                }
            }
        })
        .ok();
}

pub fn run() {
    let _ = env_logger_init();

    tauri::Builder::default()
        // A second launch: `jarvis.exe --toggle` / `--quit` (the Start/Stop
        // shortcut) shuts the running copy down; a plain launch opens Settings.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if args.iter().any(|a| a == "--toggle" || a == "--quit") {
                log::info!("quit requested by shortcut");
                windows::quit(app);
            } else {
                windows::open_settings(app);
            }
        }))
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, None))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_shortcuts(["ctrl+alt+j", "ctrl+alt+space", "ctrl+alt+m"])
                .expect("shortcuts")
                .with_handler(|app, sc, ev| {
                    if ev.state != ShortcutState::Pressed {
                        return;
                    }
                    let ca = Modifiers::CONTROL | Modifiers::ALT;
                    if sc.matches(ca, Code::KeyJ) {
                        windows::set_widgets_hidden(app, !config::get().widgets_hidden);
                    } else if sc.matches(ca, Code::Space) {
                        windows::show_overlay(app, true);
                    } else if sc.matches(ca, Code::KeyM) {
                        let muted = !config::get().voice.muted;
                        voice::set_muted(muted);
                        voice::announce(if muted { "Microphone muted." } else { "I'm listening." });
                    }
                })
                .build(),
        )
        .invoke_handler(tauri::generate_handler![
            commands::widget_source,
            commands::node_manifest,
            commands::node_data,
            commands::node_action,
            commands::open_external,
            commands::pick_path,
            commands::path_info,
            commands::toast,
            commands::get_settings,
            commands::set_env_key,
            commands::set_widget_enabled,
            commands::set_theme,
            commands::get_theme,
            commands::set_locked,
            commands::set_widgets_hidden,
            commands::update_config,
            commands::set_autostart,
            commands::voice_status,
            commands::voice_submit,
            commands::voice_stop,
            commands::voice_set_muted,
            commands::voice_test,
            commands::overlay_hide,
            commands::open_settings,
            commands::reset_conversation,
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            let _ = nodes::APP.set(handle.clone());
            log::info!("Jarvis home: {}", util::home().display());
            windows::create_tray(&handle)?;
            windows::create_overlay(&handle)?;
            windows::open_initial_widgets(&handle);
            voice::start(handle.clone());
            briefing_loop(handle.clone());
            memory_watchdog(handle.clone());
            if !ai::available() {
                windows::open_settings(&handle);
            }
            tauri::async_runtime::spawn(ai::prewarm());
            Ok(())
        })
        // Closing every window (e.g. settings) must not quit - Jarvis lives in the tray.
        .build(tauri::generate_context!())
        .expect("error while building Jarvis")
        .run(|app, event| {
            match &event {
                tauri::RunEvent::ExitRequested { api, code, .. } => {
                    if code.is_none() {
                        api.prevent_exit();
                    } else {
                        log::info!("exit requested (code {code:?})");
                    }
                }
                tauri::RunEvent::Exit => log::info!("exiting"),
                _ => {}
            }
            let _ = app.app_handle();
        });
}

/// Minimal stderr logger (RUST_LOG-style level via JARVIS_LOG, default info).
fn env_logger_init() -> Result<(), log::SetLoggerError> {
    struct L;
    impl log::Log for L {
        fn enabled(&self, m: &log::Metadata) -> bool {
            m.level() <= log::max_level() && !m.target().starts_with("tao") && !m.target().starts_with("wry")
        }
        fn log(&self, r: &log::Record) {
            if self.enabled(r.metadata()) {
                eprintln!("[{} {}] {}", chrono::Local::now().format("%H:%M:%S"), r.level(), r.args());
            }
        }
        fn flush(&self) {}
    }
    let level = match std::env::var("JARVIS_LOG").as_deref() {
        Ok("debug") => log::LevelFilter::Debug,
        Ok("warn") => log::LevelFilter::Warn,
        _ => log::LevelFilter::Info,
    };
    log::set_max_level(level);
    log::set_logger(&L)
}
