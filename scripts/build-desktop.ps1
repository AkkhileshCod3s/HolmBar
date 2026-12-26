# Build a redistributable desktop binary without local Cargo registry paths.
param([switch]$Offline)
$ErrorActionPreference = 'Stop'
$previous = $env:CARGO_ENCODED_RUSTFLAGS
Push-Location (Split-Path $PSScriptRoot)
try {
    & "$PSScriptRoot\prepare-voice.ps1"
    # Explicit RUSTFLAGS override .cargo/config.toml. Keep the static CRT.
    $flags = @('-C', 'target-feature=+crt-static', "--remap-path-prefix=$env:USERPROFILE=/build", "--remap-path-prefix=$PWD=/holmbar")
    if ($env:CARGO_HOME) { $flags += "--remap-path-prefix=$env:CARGO_HOME=/cargo" }
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
    $options = @('build', '--release')
    if ($Offline) { $options += '--offline' }
    cargo @options
    if ($LASTEXITCODE -ne 0) { throw 'Desktop build failed' }
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $previous
    Pop-Location
}
