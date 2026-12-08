$ErrorActionPreference = "Stop"

Write-Host "=== Gỡ bỏ SpotiIsland Bridge khỏi Spicetify ===" -ForegroundColor Cyan

if (Get-Command spicetify -ErrorAction SilentlyContinue) {
    & spicetify config extensions spoti-island-bridge.js-
    & spicetify apply

    $rawDir = (& spicetify config-dir 2>$null | Out-String).Trim()
    $configDir = if ($rawDir) { $rawDir } else { Join-Path $env:APPDATA "spicetify" }
} else {
    $configDir = Join-Path $env:APPDATA "spicetify"
}

$extPath = Join-Path (Join-Path $configDir "Extensions") "spoti-island-bridge.js"
if (Test-Path $extPath) {
    Remove-Item -Path $extPath -Force
    Write-Host "Đã xóa: $extPath" -ForegroundColor Green
}

Write-Host "Đã gỡ bỏ SpotiIsland Bridge xong." -ForegroundColor Green
