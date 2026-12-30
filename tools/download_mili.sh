#!/usr/bin/env bash
# 固定权重版本，逐文件校验后发布到模型资源目录
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
MODEL_DIR="$SCRIPT_DIR/../models/mili-tts"
REVISION="5e3e9c79d4d21f04d1265e3c804919a327c05246"
BASE_URL="https://huggingface.co/kevinzhow/mili-tts/resolve/$REVISION"
mkdir -p "$MODEL_DIR"
TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/fastread-mili.XXXXXX")"
trap 'rm -rf "$TMP_DIR"' EXIT

checksum() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d ' ' -f 1
    else
        shasum -a 256 "$1" | cut -d ' ' -f 1
    fi
}

while read -r hash remote; do
    name="${remote##*/}"
    if [[ -f "$MODEL_DIR/$name" ]] && [[ "$(checksum "$MODEL_DIR/$name")" == "$hash" ]]; then
        printf '模型已校验：%s\n' "$name"
        continue
    fi
    printf '下载：%s\n' "$name"
    curl -fL --retry 3 --connect-timeout 20 --max-time 300 "$BASE_URL/$remote" -o "$TMP_DIR/$name"
    if [[ "$(checksum "$TMP_DIR/$name")" != "$hash" ]]; then
        printf '模型校验失败：%s\n' "$name" >&2
        exit 1
    fi
    mv "$TMP_DIR/$name" "$MODEL_DIR/$name"
done < "$SCRIPT_DIR/mili-models.sha256"

printf '离线语音模型已就绪：%s\n' "$MODEL_DIR"
