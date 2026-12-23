# Bundles the sherpa-onnx runtime DLLs and default offline voice models next
# to holmbar.exe for self-contained distribution (no Python, Rust or separate
# sherpa-onnx install required on user PCs).
#
# Expected source layout under -SourceDir:
#   sherpa-onnx-c-api.dll   (Apache 2.0)
#   onnxruntime.dll         (MIT)
#   silero_vad.onnx         (optional, MIT)
#   kws\encoder*.onnx, decoder*.onnx, joiner*.onnx, tokens.txt, keywords.txt
#   asr\encoder*.onnx, decoder*.onnx, joiner*.onnx, tokens.txt
#   tts\                    (optional future VITS/Piper model + tokens.txt)
param(
    [Parameter(Mandatory = $true)][string]$SourceDir,
    [string]$TargetDir = ''
)
$ErrorActionPreference = 'Stop'

# Resolve script directory reliably (PSScriptRoot can be empty inside param() defaults).
$scriptDir = $PSScriptRoot
if ([string]::IsNullOrEmpty($scriptDir) -and $MyInvocation.MyCommand.Path) {
    $scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
}
if ([string]::IsNullOrEmpty($scriptDir)) {
    $scriptDir = Join-Path (Get-Location).Path 'scripts'
}
$projectRoot = Split-Path -Parent $scriptDir

if ([string]::IsNullOrWhiteSpace($TargetDir)) {
    $TargetDir = Join-Path $projectRoot 'app\voice'
}

if (-not (Test-Path -LiteralPath $SourceDir)) {
    throw "SourceDir not found: $SourceDir"
}

$required = @(
    'sherpa-onnx-c-api.dll',
    'onnxruntime.dll',
    'kws\tokens.txt',
    'kws\keywords.txt',
    'asr\tokens.txt'
)
foreach ($rel in $required) {
    $path = Join-Path $SourceDir $rel
    if (-not (Test-Path $path)) {
        throw "Missing required voice asset: $path"
    }
}

New-Item -ItemType Directory -Force $TargetDir | Out-Null
foreach ($sub in @('kws', 'asr')) {
    $dst = Join-Path $TargetDir $sub
    New-Item -ItemType Directory -Force $dst | Out-Null
    Copy-Item -Force -Recurse (Join-Path $SourceDir "$sub\*") $dst
}
foreach ($file in @('sherpa-onnx-c-api.dll', 'onnxruntime.dll', 'silero_vad.onnx')) {
    $src = Join-Path $SourceDir $file
    if (Test-Path $src) {
        Copy-Item -Force $src $TargetDir
    }
}
$ttsSrc = Join-Path $SourceDir 'tts'
if (Test-Path $ttsSrc) {
    $ttsDst = Join-Path $TargetDir 'tts'
    New-Item -ItemType Directory -Force $ttsDst | Out-Null
    Copy-Item -Force -Recurse (Join-Path $ttsSrc '*') $ttsDst
}

Write-Host "Bundled sherpa-onnx voice assets into: $TargetDir"
Write-Host "Verify licenses before public release: sherpa-onnx (Apache 2.0), onnxruntime (MIT), silero_vad (MIT)."
