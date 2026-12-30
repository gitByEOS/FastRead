#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
TAURI_CONF="$PROJECT_DIR/src-tauri/tauri.conf.json"

read_app_meta() {
    python3 - "$TAURI_CONF" "$PROJECT_DIR/src-tauri/Cargo.toml" <<'PY'
import json
import sys
import tomllib

with open(sys.argv[1], encoding="utf-8") as config_file:
    config = json.load(config_file)
with open(sys.argv[2], "rb") as manifest_file:
    manifest = tomllib.load(manifest_file)

print(config["productName"])
print(manifest["package"]["version"])
PY
}

# macOS 自带 bash 3.2 无 mapfile
{
    IFS= read -r APP_NAME
    IFS= read -r APP_VERSION
} < <(read_app_meta)

BUNDLE_ROOT="$PROJECT_DIR/src-tauri/target/release/bundle"
APP_PATH="$BUNDLE_ROOT/macos/$APP_NAME.app"
INSTALL_DIR="$HOME/Applications"
INSTALL_APP_PATH="$INSTALL_DIR/$APP_NAME.app"
DIST_DIR="$PROJECT_DIR/dist"
PACKAGE_DIR="$DIST_DIR/$APP_NAME v$APP_VERSION"
INSTALL_GUIDE_PATH="$PACKAGE_DIR/安装说明.txt"
PACKAGE_FILE="$APP_NAME-$APP_VERSION-macos.zip"
PACKAGE_PATH="$DIST_DIR/$PACKAGE_FILE"

source "$SCRIPT_DIR/process.sh"

cd "$PROJECT_DIR"

bash "$SCRIPT_DIR/download_mili.sh"

if [[ ! -d node_modules ]]; then
    npm install
fi

stop_running_app "$APP_PATH" "$INSTALL_APP_PATH"

npm run tauri build

if [[ ! -d "$APP_PATH" ]]; then
    echo "构建失败：未生成 App $APP_PATH" >&2
    exit 1
fi

codesign --force --sign - "$APP_PATH" >/dev/null

mkdir -p "$INSTALL_DIR"
if [[ -d "$INSTALL_APP_PATH" ]]; then
    rm -r "$INSTALL_APP_PATH"
fi
cp -R "$APP_PATH" "$INSTALL_APP_PATH"
codesign --force --sign - "$INSTALL_APP_PATH" >/dev/null

mkdir -p "$DIST_DIR"
rm -rf "$PACKAGE_DIR"
mkdir -p "$PACKAGE_DIR"
cp -R "$APP_PATH" "$PACKAGE_DIR/$APP_NAME.app"
cat >"$INSTALL_GUIDE_PATH" <<GUIDE
$APP_NAME v$APP_VERSION 安装与使用说明

【安装】
1. 解压 zip 后，将 "$APP_NAME.app" 拖入「应用程序」
2. 如果提示 App 已损坏或无法打开，打开「终端」执行：
   xattr -dr com.apple.quarantine "/Applications/$APP_NAME.app"
3. 双击启动 "$APP_NAME.app"

【第一次使用】
在其他软件里用快捷键朗读选中文字，需要开启辅助功能：
1. 点击窗口中的「更多」，在「系统权限」中点击「打开系统设置」
2. 进入隐私与安全性 → 辅助功能，开启 "$APP_NAME" 的权限
3. 授权后如仍无效，请退出再重新打开一次

【怎么用】
- 选中文字后按快捷键朗读（默认 Ctrl + 反引号（\`），可在窗口内修改）
- 菜单栏图标：
  · 显示窗口 / 隐藏窗口
  · 开始朗读（读取当前剪贴板内容）
  · 停止朗读（朗读进行中时出现）
  · 退出
- 也可在窗口内粘贴或输入文字，再点「朗读」

如果没有拖入「应用程序」，请把上面命令里的路径改成实际 App 位置。
GUIDE
rm -f "$PACKAGE_PATH"
python3 - "$PACKAGE_DIR" "$PACKAGE_PATH" <<'PY'
import os
import sys
import zipfile

source_path = sys.argv[1]
package_path = sys.argv[2]
archive_root = os.path.dirname(source_path)

with zipfile.ZipFile(package_path, "w", compression=zipfile.ZIP_DEFLATED) as package:
    for current_dir, dirs, files in os.walk(source_path):
        dirs[:] = sorted(name for name in dirs if not name.startswith("._"))
        files = sorted(name for name in files if name != ".DS_Store" and not name.startswith("._"))

        relative_dir = os.path.relpath(current_dir, archive_root)
        directory_info = zipfile.ZipInfo(relative_dir.rstrip("/") + "/")
        directory_info.external_attr = (os.stat(current_dir).st_mode & 0xFFFF) << 16
        package.writestr(directory_info, b"")

        for file_name in files:
            file_path = os.path.join(current_dir, file_name)
            archive_name = os.path.relpath(file_path, archive_root)
            package.write(file_path, archive_name)
PY

echo "构建完成：$APP_PATH"
echo "已安装：$INSTALL_APP_PATH"
echo "发布包：$PACKAGE_PATH"
echo "运行命令：tools/run.sh"
