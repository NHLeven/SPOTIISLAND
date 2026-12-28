$ErrorActionPreference = "Stop"

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoRoot = Resolve-Path (Join-Path $scriptDir "..")
$manifestPath = Join-Path $repoRoot "Cargo.toml"
$outDir = Join-Path $repoRoot "dist\SpotiIsland-win-x64"

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "Không tìm thấy 'cargo'. Hãy cài Rust toolchain từ https://rustup.rs trước khi build."
}

if (Test-Path $outDir) {
    Remove-Item -Path $outDir -Recurse -Force
}
New-Item -ItemType Directory -Path $outDir -Force | Out-Null

Write-Host "Đang biên dịch SpotiIsland.exe (native Rust release win-x64)..." -ForegroundColor Cyan

& cargo build --release --manifest-path $manifestPath -p spotiisland-app

if ($LASTEXITCODE -ne 0) {
    throw "Biên dịch Rust thất bại với mã lỗi $LASTEXITCODE"
}

$exePath = Join-Path $repoRoot "target\release\SpotiIsland.exe"
if (-not (Test-Path $exePath)) {
    throw "Không tìm thấy file biên dịch tại: $exePath"
}

Copy-Item $exePath (Join-Path $outDir "SpotiIsland.exe") -Force
Copy-Item (Join-Path $repoRoot "spicetify-extension\spoti-island-bridge.js") $outDir -Force
Copy-Item (Join-Path $repoRoot "scripts\install-spicetify-bridge.ps1") $outDir -Force
Copy-Item (Join-Path $repoRoot "scripts\uninstall-spicetify-bridge.ps1") $outDir -Force
Copy-Item (Join-Path $repoRoot "README.md") $outDir -Force

Write-Host "Hoàn tất! Bộ chạy nằm tại: $outDir" -ForegroundColor Green
