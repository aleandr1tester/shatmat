# Сборка web-версии ShatMat (wasm32) в docs/web/pkg.
#
# Один раз:
#   rustup target add wasm32-unknown-unknown
#   wasm-bindgen 0.2.130 в PATH (версия = wasm-bindgen в Cargo.lock;
#   готовый бинарник: github.com/wasm-bindgen/wasm-bindgen/releases)
# Запуск:  tools/build_web.ps1
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)
if (-not $env:CARGO_TARGET_DIR) {
    $env:CARGO_TARGET_DIR = Join-Path $env:USERPROFILE "AppData\Local\shatmat-target"
}
cargo build --target wasm32-unknown-unknown --release --offline
$wasm = Join-Path $env:CARGO_TARGET_DIR "wasm32-unknown-unknown\release\shatmat.wasm"
if (-not (Test-Path $wasm)) { $wasm = "target\wasm32-unknown-unknown\release\shatmat.wasm" }
wasm-bindgen --target web --out-dir docs\web\pkg --out-name shatmat $wasm
# Web Worker для ИИ: отдельная wasm-сборка (те же game/ai) — src/bin/ai_worker.rs
$worker = $wasm -replace 'shatmat\.wasm$', 'ai_worker.wasm'
wasm-bindgen --target web --out-dir docs\web\pkg --out-name ai_worker $worker
Write-Host "готово: docs/web/ (index.html + ai_worker.js + pkg/)"
