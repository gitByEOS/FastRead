// Edge TTS 桌面端：Tauri 应用入口
// 命令：tts_speak/tts_stop/get_config/set_config/register_shortcut/
//       check_accessibility/open_accessibility_settings/get_selection

mod config;
mod gec;
mod mili_tts;
mod player;
mod selection;
mod tts;

use config::{Config, ConfigState};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::image::Image;
use tauri::menu::MenuItem;
use tauri::path::BaseDirectory;
use tauri::{AppHandle, Emitter, Manager, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutEvent, ShortcutState};

/// 朗读状态推送载荷
#[derive(Clone, Serialize)]
struct StatusPayload {
    text: String,
    kind: &'static str, // "info" | "ok" | "err"
}

fn emit_status(app: &AppHandle, text: impl Into<String>, kind: &'static str) {
    let _ = app.emit(
        "tts-status",
        StatusPayload {
            text: text.into(),
            kind,
        },
    );
}

/// 应用共享状态
struct AppState {
    config: Arc<ConfigState>,
    stop_flag: Mutex<Option<Arc<AtomicBool>>>,
    tray_window: Mutex<Option<MenuItem<tauri::Wry>>>,
    tray_speak: Mutex<Option<MenuItem<tauri::Wry>>>,
}

fn refresh_tray_labels(app: &AppHandle) {
    let visible = app
        .get_webview_window("main")
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);
    let speaking = is_speaking(app);

    if let Ok(guard) = app.state::<AppState>().tray_window.lock() {
        if let Some(item) = guard.as_ref() {
            let _ = item.set_text(if visible {
                "隐藏窗口"
            } else {
                "显示窗口"
            });
        }
    }
    if let Ok(guard) = app.state::<AppState>().tray_speak.lock() {
        if let Some(item) = guard.as_ref() {
            let _ = item.set_text(if speaking {
                "停止朗读"
            } else {
                "开始朗读"
            });
        }
    }
}

/// Edge voice key → (voice 全名, pitch)
fn edge_voice_for_key(key: &str) -> (&'static str, &'static str) {
    match key {
        "xiaoyi" => ("zh-CN-XiaoyiNeural", "-10Hz"),
        _ => ("zh-CN-XiaoxiaoNeural", "-6Hz"),
    }
}

fn emit_speech_status(
    app: &AppHandle,
    flag: &Arc<AtomicBool>,
    text: impl Into<String>,
    kind: &'static str,
) {
    let state = app.state::<AppState>();
    let guard = state.stop_flag.lock().unwrap();
    if guard
        .as_ref()
        .is_some_and(|current| Arc::ptr_eq(current, flag))
        && !flag.load(Ordering::Relaxed)
    {
        emit_status(app, text, kind);
    }
}

fn finish_speech(app: &AppHandle, flag: &Arc<AtomicBool>, result: anyhow::Result<()>) {
    let state = app.state::<AppState>();
    let mut guard = state.stop_flag.lock().unwrap();
    if !guard
        .as_ref()
        .is_some_and(|current| Arc::ptr_eq(current, flag))
    {
        return;
    }
    match result {
        Ok(()) => emit_status(app, "朗读结束", "ok"),
        Err(error) => emit_status(app, format!("朗读失败：{error}"), "err"),
    }
    *guard = None;
    drop(guard);
    refresh_tray_labels(app);
}

fn is_speaking(app: &AppHandle) -> bool {
    app.state::<AppState>()
        .stop_flag
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|f| !f.load(Ordering::Relaxed))
}

fn speak_with_config(app: &AppHandle, text: String) {
    let cfg = app.state::<AppState>().config.get();
    run_speak(app.clone(), text, cfg.engine, cfg.voice, cfg.rate);
}

fn play_and_report(
    app: AppHandle,
    stop_flag: Arc<AtomicBool>,
    play: impl FnOnce() -> anyhow::Result<()> + Send + 'static,
) {
    let app3 = app.clone();
    let flag = stop_flag.clone();
    tauri::async_runtime::spawn(async move {
        let res = tokio::task::spawn_blocking(play).await;
        let result = res.map_err(anyhow::Error::from).and_then(|result| result);
        finish_speech(&app3, &flag, result);
    });
}

/// 启动一次朗读：按引擎合成 + 播放
fn run_speak(app: AppHandle, text: String, engine: String, voice: String, rate: f32) {
    let config = Config {
        engine: engine.clone(),
        voice: voice.clone(),
        rate,
        hotkey: String::new(),
    };
    if let Err(error) = config.validate() {
        emit_status(&app, error.to_string(), "err");
        return;
    }
    let state = app.state::<AppState>();
    let stop_flag = Arc::new(AtomicBool::new(false));
    if let Some(prev) = state.stop_flag.lock().unwrap().replace(stop_flag.clone()) {
        prev.store(true, Ordering::Relaxed);
    }
    refresh_tray_labels(&app);

    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        emit_speech_status(&app2, &stop_flag, "合成中…", "info");

        if engine == "edge" {
            let (edge_voice, pitch) = edge_voice_for_key(&voice);
            match tts::synthesize(&text, edge_voice, pitch, rate, stop_flag.clone()).await {
                Ok(mp3) => {
                    if stop_flag.load(Ordering::Relaxed) {
                        finish_speech(&app2, &stop_flag, Ok(()));
                        return;
                    }
                    emit_speech_status(&app2, &stop_flag, "朗读中", "ok");
                    let flag = stop_flag.clone();
                    play_and_report(app2, stop_flag, move || player::play_blocking(mp3, flag));
                }
                Err(e) => {
                    finish_speech(&app2, &stop_flag, Err(e));
                }
            }
            return;
        }

        // 离线语音按句合成，首句就绪后边播边合
        let flag = stop_flag.clone();
        let chunks = mili_tts::split_sentences(&text);
        if chunks.is_empty() {
            finish_speech(&app2, &flag, Err(anyhow::anyhow!("文本为空")));
            return;
        }
        eprintln!("[mili] 断句 {} 段", chunks.len());
        let app_started = app2.clone();
        let flag2 = flag.clone();
        play_and_report(app2, flag, move || {
            let iter = mili_tts::synthesize_chunks(&chunks, &voice, rate, &flag2);
            player::play_pcm_stream_blocking(iter, flag2.clone(), || {
                emit_speech_status(&app_started, &flag2, "朗读中", "ok");
            })
        });
    });
}

/// 全局快捷键触发：模拟复制选中文本 → 朗读
fn on_hotkey(app: &AppHandle) {
    match selection::get_selected_text() {
        Ok(Some(text)) => speak_with_config(app, text),
        Ok(None) => emit_status(app, "没有选中文字", "info"),
        Err(e) => emit_status(app, format!("无法朗读选中文字：{e}"), "err"),
    }
}

/// 托盘朗读：未朗读时读剪贴板开始；朗读中则停止
fn on_tray_speak(app: &AppHandle) {
    if is_speaking(app) {
        tts_stop(app.clone());
        return;
    }
    match selection::get_clipboard_text() {
        Ok(Some(text)) => speak_with_config(app, text),
        Ok(None) => emit_status(app, "剪贴板里没有文字，请先复制", "info"),
        Err(e) => emit_status(app, format!("无法读取剪贴板：{e}"), "err"),
    }
}

/// macOS：控制 Dock 图标显隐（隐藏窗口时一并取消 Dock 显示）
fn set_dock_visible(app: &AppHandle, visible: bool) {
    #[cfg(target_os = "macos")]
    {
        if let Err(e) = app.set_dock_visibility(visible) {
            eprintln!("[app] set_dock_visibility({visible}) 失败：{e}");
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, visible);
    }
}

/// 隐藏主窗口；macOS 同时从 Dock 移除
fn hide_main_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
    set_dock_visible(app, false);
    refresh_tray_labels(app);
}

/// 显示主窗口；macOS 恢复 Dock 图标
fn show_main_window(app: &AppHandle) {
    set_dock_visible(app, true);
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.set_focus();
    }
    refresh_tray_labels(app);
}

/// 托盘：隐藏 / 显示窗口
fn on_tray_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        if w.is_visible().unwrap_or(false) {
            hide_main_window(app);
        } else {
            show_main_window(app);
        }
    }
}

// ============ Tauri 命令 ============

#[tauri::command]
fn get_offline_voices() -> Vec<mili_tts::Voice> {
    mili_tts::VOICES.to_vec()
}

#[tauri::command]
fn tts_speak(app: AppHandle, text: String, engine: String, voice: String, rate: f32) {
    run_speak(app, text, engine, voice, rate);
}

#[tauri::command]
fn tts_stop(app: AppHandle) {
    let state = app.state::<AppState>();
    let mut guard = state.stop_flag.lock().unwrap();
    if let Some(flag) = guard.take() {
        flag.store(true, Ordering::Relaxed);
    }
    emit_status(&app, "已停止", "info");
    drop(guard);
    refresh_tray_labels(&app);
}

#[tauri::command]
fn get_config(state: tauri::State<AppState>) -> Config {
    state.config.get()
}

#[tauri::command]
fn set_config(state: tauri::State<AppState>, config: Config) -> Result<(), String> {
    state.config.set(config).map_err(|e| e.to_string())
}

#[tauri::command]
fn register_shortcut(app: AppHandle, combo: String) -> Result<(), String> {
    app.global_shortcut()
        .unregister_all()
        .map_err(|e| e.to_string())?;
    app.global_shortcut()
        .register(combo.as_str())
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(Serialize)]
struct AccessibilityInfo {
    granted: bool,
    is_macos: bool,
}

#[tauri::command]
fn check_accessibility() -> AccessibilityInfo {
    AccessibilityInfo {
        granted: selection::is_accessibility_granted(),
        is_macos: selection::is_macos(),
    }
}

#[tauri::command]
fn open_accessibility_settings() -> Result<(), String> {
    selection::open_accessibility_settings().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_selection() -> Result<Option<String>, String> {
    selection::get_selected_text().map_err(|e| e.to_string())
}

/// 快捷键事件分发
fn shortcut_handler(app: &AppHandle, _sc: &Shortcut, event: ShortcutEvent) {
    if event.state() == ShortcutState::Pressed {
        on_hotkey(app);
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let config_state = Arc::new(ConfigState::load().expect("配置加载失败"));
    let hotkey = {
        let h = config_state.hotkey();
        if h.is_empty() {
            "Control+R".to_string()
        } else {
            h
        }
    };

    let shortcut_builder = tauri_plugin_global_shortcut::Builder::<tauri::Wry>::new();
    let shortcut_builder = match shortcut_builder.with_shortcut(hotkey.as_str()) {
        Ok(b) => b,
        Err(_) => tauri_plugin_global_shortcut::Builder::new()
            .with_shortcut("Control+R")
            .expect("默认快捷键非法"),
    };
    let shortcut_plugin = shortcut_builder.with_handler(shortcut_handler).build();

    tauri::Builder::default()
        .plugin(shortcut_plugin)
        .manage(AppState {
            config: config_state,
            stop_flag: Mutex::new(None),
            tray_window: Mutex::new(None),
            tray_speak: Mutex::new(None),
        })
        .setup(|app| {
            let model_dir = if cfg!(debug_assertions) {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("..")
                    .join(mili_tts::MODEL_DIRECTORY)
            } else {
                app.path()
                    .resolve(mili_tts::MODEL_DIRECTORY, BaseDirectory::Resource)?
            };
            mili_tts::set_model_dir(model_dir)?;

            let window_item =
                MenuItem::with_id(app, "tray_window", "隐藏窗口", true, None::<&str>)?;
            let speak_item = MenuItem::with_id(app, "tray_speak", "开始朗读", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
            let menu = tauri::menu::MenuBuilder::new(app)
                .items(&[&window_item, &speak_item, &quit])
                .build()?;

            *app.state::<AppState>().tray_window.lock().unwrap() = Some(window_item);
            *app.state::<AppState>().tray_speak.lock().unwrap() = Some(speak_item);

            // mac 菜单栏约 18pt；专用 template 图标（黑/透明+留白），勿用 App 大图标
            let tray_icon = Image::from_bytes(include_bytes!("../icons/tray-icon@2x.png"))
                .expect("托盘图标加载失败");

            let mut tray = tauri::tray::TrayIconBuilder::new()
                .menu(&menu)
                .icon(tray_icon)
                .tooltip("FastRead")
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "tray_window" => on_tray_window(app),
                    "tray_speak" => on_tray_speak(app),
                    "quit" => app.exit(0),
                    _ => {}
                });
            #[cfg(target_os = "macos")]
            {
                tray = tray.icon_as_template(true);
            }
            tray.build(app)?;

            if let Some(w) = app.get_webview_window("main") {
                let handle = app.handle().clone();
                w.on_window_event(move |event| match event {
                    // 点关闭不退出：隐藏窗口 + 取消 Dock，仅托盘「退出」才结束进程
                    WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        hide_main_window(&handle);
                    }
                    WindowEvent::Destroyed | WindowEvent::Focused(_) => {
                        refresh_tray_labels(&handle);
                    }
                    _ => {}
                });
            }

            refresh_tray_labels(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            tts_speak,
            tts_stop,
            get_config,
            get_offline_voices,
            set_config,
            register_shortcut,
            check_accessibility,
            open_accessibility_settings,
            get_selection,
        ])
        .run(tauri::generate_context!())
        .expect("启动 Tauri 应用失败");
}
