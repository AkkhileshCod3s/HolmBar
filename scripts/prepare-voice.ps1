# Build the local worker from pinned source. Only the worker is embedded.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$cache = Join-Path $root '.tmp'
New-Item -ItemType Directory -Path $cache -Force | Out-Null
function Get-VoiceSource([string]$file, [string]$url, [string]$sha) {
    $path = Join-Path $cache $file
    if (!(Test-Path -LiteralPath $path)) {
        Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile "$path.partial"
        if ((Get-FileHash -LiteralPath "$path.partial").Hash -ne $sha) { throw "Checksum mismatch for $file" }
        Move-Item -LiteralPath "$path.partial" -Destination $path -Force
    }
    if ((Get-FileHash -LiteralPath $path).Hash -ne $sha) { throw "Checksum mismatch for $file" }
}
Get-VoiceSource 'whisper-source.zip' 'https://codeload.github.com/ggml-org/whisper.cpp/zip/refs/tags/v1.9.6' 'B30A7EB598A85356D85EF31E1116B2DD22EDEEB45393262CC2EE40BA64745011'
Get-VoiceSource 'sherpa-204.h' 'https://raw.githubusercontent.com/k2-fsa/sherpa-onnx/v2.0.4/sherpa-onnx/c-api/c-api.h' '584FAB7E0A2E5EFC2655FCF181F5949BF2FB506FBEC0994C042CDF57B3ED277B'
$source = Join-Path $cache 'whisper.cpp-1.9.6'
if (!(Test-Path -LiteralPath "$source\CMakeLists.txt")) {
    Expand-Archive -LiteralPath "$cache\whisper-source.zip" -DestinationPath $cache -Force
}
$cmake = (Get-Command cmake.exe -ErrorAction SilentlyContinue).Source
if (!$cmake) {
    $cmake = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio\2022\BuildTools\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe'
}
$out = Join-Path $cache 'eva-whisper'
& $cmake -S "$PSScriptRoot\whisper" -B $out "-DSHERPA_HEADER_DIR=$cache" "-DWHISPER_SOURCE=$source" -A x64
if ($LASTEXITCODE) { throw 'Voice worker configuration failed' }
& $cmake --build $out --config Release --target eva-whisper --parallel 4
if ($LASTEXITCODE) { throw 'Voice worker build failed' }
