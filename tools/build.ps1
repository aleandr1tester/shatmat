# Сборка с проверками ПЕРЕД компиляцией.
# Только быстрые проверки: тяжёлый tools/test_ui.py гоняется перед релизом
# (tools/release.ps1), а не на каждую правку.
# Словари, README, CODE_MAP, глоссарий, модалки и картинки сайта проверяет
# build.rs (автоматически при cargo build). Здесь — быстрый внешний прогон
# тех же проверок плюс отчёт, чтобы успеть до компиляции.
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

$py = if ($env:SHATMAT_PYTHON) { $env:SHATMAT_PYTHON } else { "python" }
& $py tools/check_all.py --no-layout
if ($LASTEXITCODE -ne 0) { throw "проверки перед сборкой не пройдены" }

if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = $env:CARGO_TARGET_DIR }
cargo build --release --offline
