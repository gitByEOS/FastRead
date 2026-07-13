#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
TAURI_DIR="$PROJECT_DIR/src-tauri"

cd "$PROJECT_DIR"

if [[ ! -d node_modules ]]; then
    npm install
fi

cd "$TAURI_DIR"
cargo fmt --check
cargo check
cargo test

cd "$PROJECT_DIR"
npm run build

echo "检查通过"
