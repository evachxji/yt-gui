$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location -LiteralPath $root

cargo build --release
if ($LASTEXITCODE -ne 0) {
    throw "Cargo build failed with exit code $LASTEXITCODE"
}

$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Path $dist -Force | Out-Null

Copy-Item -LiteralPath (Join-Path $root 'yt-dlp.exe') -Destination (Join-Path $dist 'yt-dlp.exe') -Force
Copy-Item -LiteralPath (Join-Path $root 'ffmpeg.exe') -Destination (Join-Path $dist 'ffmpeg.exe') -Force
Copy-Item -LiteralPath (Join-Path $root 'node\node.exe') -Destination (Join-Path $dist 'node.exe') -Force
Copy-Item -LiteralPath (Join-Path $root 'target\release\yt-downloader.exe') -Destination (Join-Path $dist 'YT-Downloader.exe') -Force

Get-ChildItem -LiteralPath $dist -File | Select-Object Name, Length, LastWriteTime
