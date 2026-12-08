$ErrorActionPreference = "Stop"

Write-Host "=== Cài đặt SpotiIsland Bridge cho Spicetify ===" -ForegroundColor Cyan

if (-not (Get-Command spicetify -ErrorAction SilentlyContinue)) {
    Write-Host "Không tìm thấy 'spicetify' trên máy." -ForegroundColor Red
    Write-Host "Hãy cài Spotify bản chính thức từ spotify.com (không phải Microsoft Store) và cài Spicetify bằng PowerShell:" -ForegroundColor Yellow
    Write-Host "  iwr -useb https://raw.githubusercontent.com/spicetify/cli/main/install.ps1 | iex" -ForegroundColor White
    exit 1
}

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$candidates = @(
    (Join-Path $scriptDir "..\spicetify-extension\spoti-island-bridge.js"),
    (Join-Path $scriptDir "spoti-island-bridge.js")
)

$sourceFile = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $sourceFile) {
    Write-Host "Không tìm thấy file spoti-island-bridge.js!" -ForegroundColor Red
    exit 1
}

$configDir = $null
try {
    $rawDir = (& spicetify config-dir 2>$null | Out-String).Trim()
    if ($rawDir -and (Test-Path $rawDir)) {
        $configDir = $rawDir
    }
} catch {
    $configDir = $null
}

if (-not $configDir) {
    $configDir = Join-Path $env:APPDATA "spicetify"
}

$extensionsDir = Join-Path $configDir "Extensions"
if (-not (Test-Path $extensionsDir)) {
    New-Item -ItemType Directory -Path $extensionsDir -Force | Out-Null
}

$destFile = Join-Path $extensionsDir "spoti-island-bridge.js"
Copy-Item -Path $sourceFile -Destination $destFile -Force
Write-Host "Đã sao chép extension vào: $destFile" -ForegroundColor Green

& spicetify config extensions spoti-island-bridge.js
if ($LASTEXITCODE -ne 0) {
    throw "Lệnh 'spicetify config' thất bại với mã lỗi $LASTEXITCODE"
}

& spicetify apply
if ($LASTEXITCODE -ne 0) {
    Write-Host "Lưu ý: Nếu Spicetify báo chưa backup, hãy chạy 'spicetify backup apply' trước." -ForegroundColor Yellow
    throw "Lệnh 'spicetify apply' thất bại với mã lỗi $LASTEXITCODE"
}

Write-Host "Cài đặt thành công! Hãy chạy SpotiIsland.exe và mở Spotify Desktop để sử dụng." -ForegroundColor Green
