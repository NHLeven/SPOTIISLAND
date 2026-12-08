$ErrorActionPreference = "Stop"

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoRoot = Resolve-Path (Join-Path $scriptDir "..")
$outDir = Join-Path $repoRoot "dist\SpotiIsland-win-x64"

if (Test-Path $outDir) {
    Remove-Item -Path $outDir -Recurse -Force
}

Write-Host "Đang publish SpotiIsland.exe (self-contained win-x64)..." -ForegroundColor Cyan

& dotnet publish (Join-Path $repoRoot "src\SpotiIsland.App\SpotiIsland.App.csproj") `
    -c Release `
    -r win-x64 `
    --self-contained true `
    -p:PublishSingleFile=true `
    -p:IncludeNativeLibrariesForSelfExtract=true `
    -p:EnableCompressionInSingleFile=true `
    -p:DebugType=None `
    -p:DebugSymbols=false `
    -o $outDir

if ($LASTEXITCODE -ne 0) {
    throw "Build/publish thất bại với mã lỗi $LASTEXITCODE"
}

Copy-Item (Join-Path $repoRoot "spicetify-extension\spoti-island-bridge.js") $outDir -Force
Copy-Item (Join-Path $repoRoot "scripts\install-spicetify-bridge.ps1") $outDir -Force
Copy-Item (Join-Path $repoRoot "scripts\uninstall-spicetify-bridge.ps1") $outDir -Force
Copy-Item (Join-Path $repoRoot "README.md") $outDir -Force

Write-Host "Hoàn tất! Bộ chạy nằm tại: $outDir" -ForegroundColor Green
