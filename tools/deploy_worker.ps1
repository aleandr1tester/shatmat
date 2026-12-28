# Деплой релея ShatMat: Cloudflare Worker + Durable Object «Room».
#
# Обычный `wrangler deploy` на этой машине падает на заливке скрипта
# (ECONNRESET в undici); тот же multipart-запрос через curl проходит.
# Поэтому здесь: сборка бандла через `wrangler deploy --dry-run`, а заливка —
# curl по Cloudflare API. Токен берётся из конфига wrangler (после
# `wrangler login`), в репозиторий не попадает.
#
# Использование:  powershell -File tools\deploy_worker.ps1
# После деплоя адрес: https://shatmat-relay.<сабдомен>.workers.dev
param(
    [string]$WorkerDir = (Join-Path $PSScriptRoot "..\worker"),
    [string]$AccountId = "792b066cd583f5922b28e37aec8f3ec1",
    [string]$ScriptName = "shatmat-relay"
)
# Не Stop: npx пишет npm notice в stderr, и PowerShell 5.1 превращает это
# в исключение при перенаправлении; ошибки ловим проверками ниже.
$ErrorActionPreference = "Continue"
Set-Location $WorkerDir

$cfg = Join-Path $env:APPDATA "xdg.config\.wrangler\config\default.toml"
if (-not (Test-Path $cfg)) { throw "Нет $cfg — сначала выполните: cd worker; npx wrangler login" }
$tok = ((Get-Content $cfg | Where-Object { $_ -match '^oauth_token = ' }) -replace '^oauth_token = "', '' -replace '"$', '')
if (-not $tok) { throw "В $cfg нет oauth_token — выполните npx wrangler login" }

# TEMP внутри проекта: workerd/esbuild не всегда могут писать в системный TEMP.
$env:TEMP = Join-Path (Get-Location) ".tmp"
$env:TMP = $env:TEMP
New-Item -ItemType Directory -Force $env:TEMP | Out-Null

Write-Host "Сборка бандла (wrangler deploy --dry-run)..."
& npx wrangler deploy --dry-run --outdir dist 2>&1 | Select-Object -Last 4 | Out-String -Width 140 | Write-Host
if (-not (Test-Path "dist\index.js")) { throw "Сборка не дала dist\index.js" }

# metadata: то же, что wrangler шлёт в multipart (main_module, bindings, migrations).
$meta = @{
    main_module        = "index.js"
    bindings           = @(@{ type = "durable_object_namespace"; name = "ROOM"; class_name = "Room" })
    compatibility_date = "2026-12-27"
    migrations         = @{ new_tag = "v1"; steps = @(@{ new_sqlite_classes = @("Room") }) }
    observability      = @{ enabled = $true }
} | ConvertTo-Json -Depth 8 -Compress
Set-Content "dist\metadata.json" $meta -Encoding ASCII -NoNewline

Write-Host "Заливка через Cloudflare API (curl)..."
function Invoke-Upload([string]$metaPath) {
    $r = & curl.exe -s --max-time 90 -X PUT `
        -H "Authorization: Bearer $tok" `
        -F "metadata=<$metaPath" `
        -F "index.js=@dist/index.js;type=application/javascript+module" `
        "https://api.cloudflare.com/client/v4/accounts/$AccountId/workers/scripts/$ScriptName"
    return $r
}
$resp = Invoke-Upload "dist/metadata.json"
$json = $resp | ConvertFrom-Json
if (-not $json.success -and $json.errors -and $json.errors[0].code -eq 10079) {
    # Миграция v1 уже применена (повторный деплой): Cloudflare ждёт пустой
    # список миграций. Заливаем без поля migrations — как делает wrangler.
    Write-Host "Миграция v1 уже применена — заливаю без migrations..."
    $metaNoMig = @{
        main_module        = "index.js"
        bindings           = @(@{ type = "durable_object_namespace"; name = "ROOM"; class_name = "Room" })
        compatibility_date = "2026-12-27"
        observability      = @{ enabled = $true }
    } | ConvertTo-Json -Depth 8 -Compress
    Set-Content "dist\metadata-nomig.json" $metaNoMig -Encoding ASCII -NoNewline
    $resp = Invoke-Upload "dist/metadata-nomig.json"
    $json = $resp | ConvertFrom-Json
}
if (-not $json.success) {
    Write-Host $resp
    throw "Деплой не удался"
}
Write-Host "Задеплоено: $ScriptName, тег $($json.result.tag), миграция $($json.result.migration_tag)"

# Включить workers.dev для скрипта (иначе адрес отдаёт 404/таймаут).
Set-Content "dist\subdomain.json" '{"enabled":true,"previews_enabled":false}' -Encoding ASCII -NoNewline
$sub = & curl.exe -s --max-time 30 -X POST -H "Authorization: Bearer $tok" -H "Content-Type: application/json" `
    -d "@dist/subdomain.json" `
    "https://api.cloudflare.com/client/v4/accounts/$AccountId/workers/scripts/$ScriptName/subdomain"
$subj = $sub | ConvertFrom-Json
if (-not $subj.success) { Write-Host "Предупреждение: не удалось включить workers.dev: $sub" }

$domain = & curl.exe -s --max-time 30 -H "Authorization: Bearer $tok" `
    "https://api.cloudflare.com/client/v4/accounts/$AccountId/workers/subdomain" | ConvertFrom-Json
$hostName = "$ScriptName.$($domain.result.subdomain).workers.dev"
Write-Host "Адрес: https://$hostName"

# Свой домен (Custom Domain) — если зона уже есть в аккаунте. Привязка
# идемпотентна: повторный запуск ничего не меняет.
$RelayHost = "shatmat.ohyena.ru"
$ZoneName = "ohyena.ru"
$z = & curl.exe -s --max-time 30 -H "Authorization: Bearer $tok" `
    "https://api.cloudflare.com/client/v4/zones?name=$ZoneName" | ConvertFrom-Json
if ($z.success -and $z.result.Count -ge 1) {
    $zid = $z.result[0].id
    $doms = & curl.exe -s --max-time 30 -H "Authorization: Bearer $tok" `
        "https://api.cloudflare.com/client/v4/accounts/$AccountId/workers/domains" | ConvertFrom-Json
    $has = $false
    if ($doms.success) {
        foreach ($d in $doms.result) { if ($d.hostname -eq $RelayHost) { $has = $true } }
    }
    if (-not $has) {
        $dbody = @{ environment = "production"; hostname = $RelayHost; service = $ScriptName; zone_id = $zid } | ConvertTo-Json -Compress
        Set-Content "dist\domain.json" $dbody -Encoding ASCII -NoNewline
        $r = & curl.exe -s --max-time 40 -X PUT -H "Authorization: Bearer $tok" -H "Content-Type: application/json" `
            -d "@dist/domain.json" "https://api.cloudflare.com/client/v4/accounts/$AccountId/workers/domains"
        Write-Host "Custom domain привязан: $RelayHost"
    } else {
        Write-Host "Custom domain уже привязан: $RelayHost"
    }
    Write-Host "Свой адрес: https://$RelayHost (зона $ZoneName: $($z.result[0].status))"
} else {
    Write-Host "Зона $ZoneName не найдена в аккаунте — свой домен пропущен"
}
