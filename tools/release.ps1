# Выпуск релиза одной командой — но только если проверки прошли.
#
# Правило проекта (2026-12-16): тяжёлый OCR-тест tools/test_ui.py (378 GUI-прогонов)
# запускается ТОЛЬКО ПО КОМАНДЕ пользователя. По умолчанию release.ps1 его не
# гоняет: быстрая проверка check_all.py — всегда, OCR — только с ключом -WithUi.
# Использование:
#   tools/release.ps1 -NotesFile docs/release-notes.md
#   tools/release.ps1 -NotesFile docs/release-notes.md -WithUi   # + OCR-прогон
# Версия берётся из Cargo.toml, тег — v<версия>. Архив кладётся в Downloads,
# sha256 печатается и подставляется в примечания (плейсхолдер ЗАМЕНИТЬ).
param(
    # Путь к примечаниям релиза. Без него берётся заглушка со ссылкой на
    # CHANGELOG (и с плейсхолдером sha256). Раньше параметр не был объявлен,
    # и `-NotesFile` молча игнорировался: релиз уходил с заглушкой.
    [string]$NotesFile = "",
    # Тяжёлый OCR-прогон (tools/test_ui.py). Только по явной команде: -WithUi.
    [switch]$WithUi
)

$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

$py = if ($env:SHATMAT_PYTHON) { $env:SHATMAT_PYTHON } else { "python" }
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "target" }

Write-Host "== проверки =="
& $py tools/check_all.py
if ($LASTEXITCODE -ne 0) { throw "проверки не пройдены — релиз отменён" }

if ($WithUi) {
    Write-Host "== тяжёлый UI-тест: кнопки, текст, языки (378 запусков, OCR) =="
    & $py tools/test_ui.py
    if ($LASTEXITCODE -ne 0) { throw "UI-тест не пройден — релиз отменён" }
} else {
    Write-Host "== UI-тест (OCR) пропущен: запускается только по команде (-WithUi или python tools/test_ui.py) =="
}

$ver = (Select-String -Path Cargo.toml -Pattern '^version = "(.*)"').Matches[0].Groups[1].Value
if (-not $ver) { throw "не удалось прочитать версию из Cargo.toml" }
$tag = "v$ver"
Write-Host "== сборка $tag =="
cargo build --release --offline
if ($LASTEXITCODE -ne 0) { throw "сборка не удалась" }

if (-not $NotesFile) {
    $NotesFile = Join-Path ([IO.Path]::GetTempPath()) "release-$ver.md"
    "## $tag`n`n- см. docs/CHANGELOG.md`n`n**sha256** ``ЗАМЕНИТЬ``" | Set-Content $NotesFile -Encoding utf8
}

$exe = Join-Path $target "release\shatmat.exe"
$stage = Join-Path ([IO.Path]::GetTempPath()) "shatmat-stage-$ver"
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory $stage | Out-Null
Get-ChildItem "." -Force | Where-Object {
    $_.Name -notin @("logs", "dist", "target", "shots", ".agents", "Cargo.lock", ".git", "settings.cfg", "keys.bin", "machine.txt", "AGENTS.md")
} | ForEach-Object { Copy-Item $_.FullName $stage -Recurse -Force }
Copy-Item $exe (Join-Path $stage "shatmat.exe") -Force

$zipDir = Join-Path $env:USERPROFILE "Downloads"
$zip = Join-Path $zipDir "shatmat-$ver-win64.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $zip -CompressionLevel Optimal
Remove-Item $stage -Recurse -Force

$sha = (Get-FileHash $zip -Algorithm SHA256).Hash
Write-Host "zip: $zip"
Write-Host "sha256: $sha"
$body = Get-Content $NotesFile -Raw -Encoding utf8
$body = $body.Replace("ЗАМЕНИТЬ", $sha)
Set-Content $NotesFile -Value $body -Encoding utf8 -NoNewline

gh release create $tag $zip --title $tag --notes-file $NotesFile --latest
if ($LASTEXITCODE -ne 0) { throw "gh release create не удался" }
Write-Host "готово: $tag"
