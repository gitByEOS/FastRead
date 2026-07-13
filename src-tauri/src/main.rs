// 防止 Windows 发布时弹出控制台窗口
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    edge_tts_app_lib::run()
}
