#!/usr/bin/env bash

# 构建/运行前结束旧实例，避免占用 bundle 或重复托盘
stop_running_app() {
    local source_app_path="$1"
    local install_app_path="$2"

    pkill -f "$source_app_path/Contents/MacOS/edge-tts-app" 2>/dev/null || true
    pkill -f "$install_app_path/Contents/MacOS/edge-tts-app" 2>/dev/null || true
}
