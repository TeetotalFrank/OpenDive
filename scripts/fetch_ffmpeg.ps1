<#
.SYNOPSIS
    下载随程序附带的 ffmpeg，校验后放到指定目录。
.DESCRIPTION
    版本和 SHA-256 固定；升级时需同时修改 Version 与 Sha256，并更新 THIRD_PARTY_NOTICES.md。
    输出：ffmpeg.exe、FFMPEG-LICENSE.txt、FFMPEG-README.txt
.EXAMPLE
    .\scripts\fetch_ffmpeg.ps1 -OutDir target\release
#>
param(
    [string]$OutDir = "target\ffmpeg",
    [string]$Version = "8.0.1",
    [string]$Sha256 = "e2aaeaa0fdbc397d4794828086424d4aaa2102cef1fb6874f6ffd29c0b88b673",
    [string]$Url = "https://github.com/GyanD/codexffmpeg/releases/download/$Version/ffmpeg-$Version-essentials_build.zip",
    [int]$TimeoutSec = 300
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$work = Join-Path ([IO.Path]::GetTempPath()) ("ffmpeg-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $work | Out-Null
try {
    $zip = Join-Path $work "ffmpeg.zip"
    for ($attempt = 1; ; $attempt++) {
        try {
            Write-Host "下载 ffmpeg $Version（第 $attempt 次）：$Url"
            Invoke-WebRequest -Uri $Url -OutFile $zip -UseBasicParsing -TimeoutSec $TimeoutSec
            break
        } catch {
            if ($attempt -ge 3) { throw "下载 ffmpeg 失败：$($_.Exception.Message)" }
            Write-Warning "下载失败，稍后重试：$($_.Exception.Message)"
            Start-Sleep -Seconds (3 * $attempt)
        }
    }

    $actual = (Get-FileHash -Path $zip -Algorithm SHA256).Hash
    if ($actual -ne $Sha256) { throw "ffmpeg 校验失败：期望 $Sha256，实际 $actual" }

    $unpacked = Join-Path $work "unpacked"
    Expand-Archive -Path $zip -DestinationPath $unpacked
    $root = Get-ChildItem -Path $unpacked -Directory | Select-Object -First 1
    if ($null -eq $root) { throw "ffmpeg 压缩包结构不符合预期" }
    $files = [ordered]@{
        "bin\ffmpeg.exe" = "ffmpeg.exe"
        "LICENSE"        = "FFMPEG-LICENSE.txt"
        "README.txt"     = "FFMPEG-README.txt"
    }
    foreach ($name in $files.Keys) {
        if (-not (Test-Path (Join-Path $root.FullName $name))) { throw "ffmpeg 压缩包缺少 $name" }
    }

    # 确认程序用到的两种编码都可用，再放到输出目录
    $ffmpeg = Join-Path $root.FullName "bin\ffmpeg.exe"
    $source = @("-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=1280x720:rate=8")
    $checks = [ordered]@{
        "libx264" = @("-frames:v", "4", "-pix_fmt", "yuv420p", "-c:v", "libx264", "-profile:v", "baseline", "-f", "h264")
        "mjpeg"   = @("-frames:v", "1", "-c:v", "mjpeg", "-q:v", "4", "-f", "image2pipe")
    }
    foreach ($codec in $checks.Keys) {
        $sample = Join-Path $work "sample.$codec"
        $codecArgs = $checks[$codec]
        & $ffmpeg @source @codecArgs $sample
        if ($LASTEXITCODE -ne 0) { throw "ffmpeg 的 $codec 编码不可用（退出码 $LASTEXITCODE）" }
        if ((Get-Item $sample).Length -eq 0) { throw "ffmpeg 的 $codec 编码没有输出" }
    }

    New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
    foreach ($name in $files.Keys) {
        Copy-Item (Join-Path $root.FullName $name) (Join-Path $OutDir $files[$name]) -Force
    }
    Write-Host "ffmpeg $Version 已就绪：$OutDir"
} finally {
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
