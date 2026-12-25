param([switch]$DryRun)
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
if ($env:OS -ne 'Windows_NT' -or (rustc -vV) -notcontains 'host: x86_64-pc-windows-msvc' -or $env:CARGO_BUILD_TARGET) {
    throw 'Use native x86_64-pc-windows-msvc without a CARGO_BUILD_TARGET override.'
}

$metadata = & cargo metadata --no-deps --format-version 1 --locked --offline
if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed.' }
$workspace = $metadata | ConvertFrom-Json
$app = $workspace.packages | Where-Object name -EQ 'racc-app' | Select-Object -First 1
if ($null -eq $app) { throw 'Cargo metadata did not return racc-app.' }
$version = $app.version
$platform = 'windows-x64'

if ($DryRun) {
    python scripts/gen-notices.py --check
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    python scripts/package_artifacts.py --version $version --platform $platform --dry-run
    exit $LASTEXITCODE
}

& (Join-Path $PSScriptRoot 'check-features.ps1')
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
python scripts/gen-notices.py --check
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo build --release --locked --target-dir target -p racc-app -p racc-host-agent
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
python scripts/package_artifacts.py --version $version --platform $platform
exit $LASTEXITCODE
