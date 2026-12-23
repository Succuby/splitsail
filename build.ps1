# Builds dist\splitsail.exe.
#   .\build.ps1          release build
#   .\build.ps1 -Test    runs the tests first
param([switch]$Test)
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    if ($Test) {
        cargo test --workspace
        if ($LASTEXITCODE) { throw 'Tests failed' }
    }
    # Without this, the program carries the paths, and so the user name, of this PC.
    $cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME ".cargo" }
    # crt-static: runs on PCs without the Visual C++ runtime.
    $env:CARGO_ENCODED_RUSTFLAGS = @("-C", "target-feature=+crt-static", "--remap-path-prefix=$HOME=home", "--remap-path-prefix=$PSScriptRoot=splitsail", "--remap-path-prefix=$cargo=cargo") -join [char]0x1f
    cargo build --release -p splitsail
    if ($LASTEXITCODE) { throw 'Building failed' }
    $target = (cargo metadata --format-version 1 --no-deps | ConvertFrom-Json).target_directory
    New-Item -ItemType Directory -Force dist | Out-Null
    Copy-Item (Join-Path $target 'release\splitsail.exe') dist\splitsail.exe -Force
    Get-ChildItem dist | Select-Object Name, @{ n = 'MB'; e = { [math]::Round($_.Length / 1MB, 2) } }
}
finally {
    Remove-Item Env:CARGO_ENCODED_RUSTFLAGS -ErrorAction SilentlyContinue
    Pop-Location
}
