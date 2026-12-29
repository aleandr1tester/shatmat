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

# --- Cache-busting для GitHub Pages (кэширует статику на 10 минут) ---
# В index.html/ai_worker.js и в сгенерированных JS прописываем ?v=<хеш wasm>,
# чтобы новая сборка подхватывалась сразу, а не через max-age=600.
$ErrorActionPreference = "Continue"
function Get-ShortHash([string]$file) {
    return (Get-FileHash $file -Algorithm SHA256).Hash.Substring(0, 8).ToLower()
}
function Set-TextFile([string]$file, [string]$text) {
    [IO.File]::WriteAllText((Join-Path (Get-Location) $file), $text, [Text.UTF8Encoding]::new($false))
}
$hashS = Get-ShortHash "docs\web\pkg\shatmat_bg.wasm"
$hashA = Get-ShortHash "docs\web\pkg\ai_worker_bg.wasm"

$f = "docs\web\pkg\shatmat.js"
if (Test-Path $f) {
    $t = [IO.File]::ReadAllText((Join-Path (Get-Location) $f), [Text.Encoding]::UTF8)
    $t = $t -replace "new URL\('shatmat_bg\.wasm(\?v=[0-9a-f]+)?', import\.meta\.url\)", "new URL('shatmat_bg.wasm?v=$hashS', import.meta.url)"
    Set-TextFile $f $t
}
$f = "docs\web\pkg\ai_worker.js"
if (Test-Path $f) {
    $t = [IO.File]::ReadAllText((Join-Path (Get-Location) $f), [Text.Encoding]::UTF8)
    $t = $t -replace "new URL\('ai_worker_bg\.wasm(\?v=[0-9a-f]+)?', import\.meta\.url\)", "new URL('ai_worker_bg.wasm?v=$hashA', import.meta.url)"
    Set-TextFile $f $t
}
$f = "docs\web\index.html"
$t = [IO.File]::ReadAllText((Join-Path (Get-Location) $f), [Text.Encoding]::UTF8)
$t = $t -replace '(\./pkg/shatmat\.js\?v=)[0-9a-f]{8}', ('${1}' + $hashS)
$t = $t -replace '(shatmat_bg\.wasm\?v=)[0-9a-f]{8}', ('${1}' + $hashS)
# Точный размер wasm — для прогресса загрузки (в index.html: const WASM_SIZE = N;)
$wasmBytes = (Get-Item "docs\web\pkg\shatmat_bg.wasm").Length
$t = $t -replace 'const WASM_SIZE = \d+;', "const WASM_SIZE = $wasmBytes;"
Set-TextFile $f $t
$f = "docs\web\ai_worker.js"
$t = [IO.File]::ReadAllText((Join-Path (Get-Location) $f), [Text.Encoding]::UTF8)
$t = $t -replace '(\./pkg/ai_worker\.js\?v=)[0-9a-f]{8}', ('${1}' + $hashA)
Set-TextFile $f $t
Write-Host "cache-busting: shatmat=$hashS ai_worker=$hashA"
Write-Host "готово: docs/web/ (index.html + ai_worker.js + pkg/)"
