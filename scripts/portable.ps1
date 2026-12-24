# Build only from known release files. An existing install may contain private data.
param(
    [string]$VoiceDir = '',
    [string]$OutFile = '',
    [string]$Exe = ''
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
if (!$Exe) { $Exe = Join-Path $root 'target\release\holmbar.exe' }
if (!$OutFile) { $OutFile = Join-Path $root 'dist\Holmbar-portable-x64.zip' }
$OutFile = [IO.Path]::GetFullPath($OutFile)
$files = [ordered]@{'holmbar.exe' = $Exe}
if ($VoiceDir) {
    foreach ($dll in 'onnxruntime.dll','sherpa-onnx-c-api.dll') {
        $files["voice/$dll"] = Join-Path $VoiceDir $dll
    }
    $whisper = Join-Path $VoiceDir 'whisper'
    if (Test-Path -LiteralPath $whisper -PathType Container) {
        foreach ($item in 'eva-whisper.exe','ggml-small-q5_1.bin','ggml-large-v3-turbo-q5_0.bin','whisper-model-license.txt','whisper-cpp-license.txt') {
            $files["voice/whisper/$item"] = Join-Path $whisper $item
        }
        $files['Test-Eva.cmd'] = Join-Path $PSScriptRoot 'whisper\Test-Eva.cmd'
    }
    foreach ($model in 'asr','kws') {
        $dir = Join-Path $VoiceDir $model
        $files["voice/$model/tokens.txt"] = Join-Path $dir 'tokens.txt'
        foreach ($part in 'encoder','decoder','joiner') {
            $matchesForPart = Get-ChildItem -LiteralPath $dir -File -Filter "$part*.onnx"
            if (!$matchesForPart) { throw "Missing $model $part" }
            foreach ($file in $matchesForPart) {
                $files["voice/$model/$($file.Name)"] = $file.FullName
            }
        }
    }
}
foreach ($file in $files.Values) {
    if (!(Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing $file" }
}
Add-Type -AssemblyName System.IO.Compression.FileSystem
[IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($OutFile)) | Out-Null
$tmp = "$OutFile.$([guid]::NewGuid()).tmp"
$zip = [IO.Compression.ZipFile]::Open($tmp, 'Create')
try {
    foreach ($entry in $files.GetEnumerator()) {
        [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $entry.Value, "Holmbar/$($entry.Key)", 'Fastest') | Out-Null
    }
} finally { $zip.Dispose() }
Move-Item -LiteralPath $tmp -Destination $OutFile -Force
