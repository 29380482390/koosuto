# Builds a 100% portable Windows .zip package for Koosuto (no installer needed).
# Pass -IncludeFlareSolverr to bundle FlareSolverr (omitted by default to avoid antivirus false positives).
param(
  [switch]$IncludeFlareSolverr
)
$ErrorActionPreference = "Stop"

$RootDir = Split-Path -Parent $PSScriptRoot
Set-Location $RootDir

Write-Host "==> Building Koosuto Windows release (MSVC)..."
npm run tauri -- build --no-bundle

$StageDir = Join-Path $RootDir "release\koosuto-windows-portable"
if (Test-Path $StageDir) { Remove-Item -Recurse -Force $StageDir }
New-Item -ItemType Directory -Force -Path (Join-Path $StageDir "data") | Out-Null

Copy-Item (Join-Path $RootDir "src-tauri\target\release\koosuto.exe") (Join-Path $StageDir "koosuto.exe")
$WebViewLoader = Join-Path $RootDir "src-tauri\target\release\WebView2Loader.dll"
if (Test-Path $WebViewLoader) {
  Copy-Item $WebViewLoader (Join-Path $StageDir "WebView2Loader.dll")
}

if ($IncludeFlareSolverr) {
  Write-Host "==> Bundling FlareSolverr (Windows x64)..."
  $FlareVersion = "3.5.2"
  $FlareUrl = "https://github.com/FlareSolverr/FlareSolverr/releases/download/v$FlareVersion/flaresolverr_windows_x64.zip"
  $FlareSha = "309abd7c821546325ae6c509b40d969c5e39034be2314d21b3f5e0517feda7a7"
  $CacheDir = Join-Path $RootDir ".cache\flaresolverr"
  New-Item -ItemType Directory -Force -Path $CacheDir | Out-Null
  $FlareZip = Join-Path $CacheDir "flaresolverr_windows_x64.zip"
  if (-not (Test-Path $FlareZip)) {
    Write-Host "  Downloading FlareSolverr $FlareVersion..."
    Invoke-WebRequest -Uri $FlareUrl -OutFile "$FlareZip.part" -UseBasicParsing
    Move-Item -Force "$FlareZip.part" $FlareZip
  }
  $hash = (Get-FileHash -Algorithm SHA256 $FlareZip).Hash.ToLower()
  if ($hash -ne $FlareSha) { throw "FlareSolverr archive checksum mismatch: $hash" }
  $FlareDest = Join-Path $StageDir "data\engine\flaresolverr-windows-x86_64"
  if (Test-Path $FlareDest) { Remove-Item -Recurse -Force $FlareDest }
  $FlareTmp = Join-Path $CacheDir "extract-tmp"
  if (Test-Path $FlareTmp) { Remove-Item -Recurse -Force $FlareTmp }
  Expand-Archive -Path $FlareZip -DestinationPath $FlareTmp -Force
  New-Item -ItemType Directory -Force -Path $FlareDest | Out-Null
  Copy-Item -Recurse -Force (Join-Path $FlareTmp "flaresolverr\*") $FlareDest
  Remove-Item -Recurse -Force $FlareTmp
  Set-Content -Path (Join-Path $FlareDest "version.txt") -Value $FlareVersion
}

$ZipPath = Join-Path $RootDir "release\koosuto-windows-x64-portable.zip"
if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
Compress-Archive -Path $StageDir -DestinationPath $ZipPath

Write-Host "==> Portable Windows package created: $ZipPath"
