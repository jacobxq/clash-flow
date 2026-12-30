#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/../.."

echo "[1/4] Installing frontend dependencies..."
pnpm install --frozen-lockfile

echo "[2/4] Downloading mihomo core binary and geo assets..."
pnpm run prebuild

echo "[3/4] Building Clash-Flow web UI (dist-web/)..."
pnpm run web:server-build

echo "[4/4] Building headless server binary (clash-flow-web)..."
cargo build --release -p clash-flow-web

echo "Done! Binary: ./target/release/clash-flow-web | Web UI: ./dist-web/"
