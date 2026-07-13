#!/usr/bin/env bash
# 下载语音模型到 models/（体积较大，不随源码提供；打包前执行一次即可）
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
MODELS_DIR="$PROJECT_DIR/models"
MODEL_NAME="sherpa-onnx-vits-zh-ll"
MODEL_DIR="$MODELS_DIR/$MODEL_NAME"
ARCHIVE_NAME="${MODEL_NAME}.tar.bz2"
# GitHub Release 稳定地址（勿用 release-assets 带签名临时链）
DOWNLOAD_URL="https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/${ARCHIVE_NAME}"

if [[ -f "$MODEL_DIR/model.onnx" ]]; then
    echo "模型已存在：$MODEL_DIR"
    exit 0
fi

mkdir -p "$MODELS_DIR"
TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/fastread-vits.XXXXXX")"
cleanup() { rm -rf "$TMP_DIR"; }
trap cleanup EXIT

ARCHIVE_PATH="$TMP_DIR/$ARCHIVE_NAME"
echo "下载：$DOWNLOAD_URL"
if command -v curl >/dev/null 2>&1; then
    curl -fL --progress-bar -o "$ARCHIVE_PATH" "$DOWNLOAD_URL"
elif command -v wget >/dev/null 2>&1; then
    wget -O "$ARCHIVE_PATH" "$DOWNLOAD_URL"
else
    echo "需要 curl 或 wget" >&2
    exit 1
fi

echo "解压到 $MODELS_DIR"
tar -xjf "$ARCHIVE_PATH" -C "$MODELS_DIR"

if [[ ! -f "$MODEL_DIR/model.onnx" ]]; then
    echo "解压失败：未找到 $MODEL_DIR/model.onnx" >&2
    exit 1
fi

echo "完成：$MODEL_DIR"
