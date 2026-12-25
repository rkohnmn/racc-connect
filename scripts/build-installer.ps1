param([string]$CompilerPath)
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

$metadata = & cargo metadata --no-deps --format-version 1 --locked --offline
if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed.' }
$workspace = $metadata | ConvertFrom-Json
$version = ($workspace.packages | Where-Object name -EQ 'racc-app' | Select-Object -First 1).version
if (-not $version -or ($env:RACC_VERSION -and $env:RACC_VERSION -ne $version)) {
    throw 'Installer version must match the locked workspace. Clear any stale RACC_VERSION override.'
}
if (-not $CompilerPath) {
    $candidate = Get-Command ISCC.exe -CommandType Application -ErrorAction SilentlyContinue
    $paths = @(
        (Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Inno Setup 6\ISCC.exe'),
        (Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'Inno Setup 6\ISCC.exe'),
        (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe')
    )
    if ($candidate) { $paths += $candidate.Source }
    $CompilerPath = $paths | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
}
if (-not $CompilerPath -or -not (Test-Path -LiteralPath $CompilerPath -PathType Leaf)) {
    throw 'Inno Setup 6 not found. Pass -CompilerPath to ISCC.exe.'
}
python scripts/package_artifacts.py --version $version --platform windows-x64 --verify-only
if ($LASTEXITCODE -ne 0) { throw 'Stage verification failed. Rebuild with scripts/build-release.ps1.' }

# Compile into a unique directory so an earlier installer cannot mask a failed build.
$dist = Join-Path (Get-Location) 'dist'
$pending = New-Item -ItemType Directory -Path (Join-Path $dist ([Guid]::NewGuid().ToString('N')))
$name = "racc-connect-$version-setup-windows-x64.exe"
$installer = Join-Path $pending.FullName $name
& $CompilerPath "/DAppVersion=$version" "/O$($pending.FullName)" 'packaging\windows\racc-connect.iss'
if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed with exit code $LASTEXITCODE." }
if (-not (Test-Path -LiteralPath $installer -PathType Leaf)) { throw "Missing installer artifact: $installer" }
python scripts/write_sha256.py $installer
if ($LASTEXITCODE -ne 0) { throw 'Could not write installer checksum.' }
Move-Item -LiteralPath $installer -Destination $dist -Force
Move-Item -LiteralPath "$installer.sha256" -Destination $dist -Force
Remove-Item -LiteralPath $pending.FullName
Write-Output "Created $dist\$name and its SHA-256 sidecar."
