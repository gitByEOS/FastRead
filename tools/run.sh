#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
TAURI_CONF="$PROJECT_DIR/src-tauri/tauri.conf.json"

APP_NAME=$(python3 - "$TAURI_CONF" <<'PY'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as config_file:
    print(json.load(config_file)["productName"])
PY
)

SOURCE_APP_PATH="$PROJECT_DIR/src-tauri/target/release/bundle/macos/$APP_NAME.app"
INSTALL_APP_PATH="$HOME/Applications/$APP_NAME.app"

source "$SCRIPT_DIR/process.sh"

if [[ ! -d "$INSTALL_APP_PATH" ]]; then
    echo "未安装：$INSTALL_APP_PATH" >&2
    echo "请先运行：tools/build.sh" >&2
    exit 1
fi

stop_running_app "$SOURCE_APP_PATH" "$INSTALL_APP_PATH"
open -n "$INSTALL_APP_PATH"
