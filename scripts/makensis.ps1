# Names the NSIS release that compiles installer.nsi and prints the path of its makensis.exe.
# THIRD_PARTY_NOTICES.md carries the notices of this release: change both together.
# usage: powershell -ExecutionPolicy Bypass -File scripts\makensis.ps1 [-Download DIR]
# Searches the MAKENSIS environment variable, PATH and %LOCALAPPDATA%\Programs\nsis-<version>.
# With -Download it unpacks the official archive into DIR instead, after checking its SHA-256.
param([string]$Download)
$ErrorActionPreference = 'Stop'

$version = '3.10'
$sha256 = 'fcdce3229717a2a148e7cda0ab5bdb667f39d8fb33ede1da8dabc336bd5ad110'

if ($Download) {
    $archive = Join-Path $Download "nsis-$version.zip"
    $url = "https://downloads.sourceforge.net/project/nsis/NSIS%203/$version/nsis-$version.zip"
    curl.exe --fail --silent --show-error --location --retry 5 --output $archive $url
    if ($LASTEXITCODE -ne 0) { throw "Could not download $url" }
    $actual = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash
    if ($actual -ne $sha256) { throw "Unexpected SHA-256 of ${archive}: $actual" }
    Expand-Archive -LiteralPath $archive -DestinationPath $Download -Force
    $candidates = @(Join-Path $Download "nsis-$version\makensis.exe")
} else {
    $candidates = @($env:MAKENSIS, 'makensis.exe', "$env:LOCALAPPDATA\Programs\nsis-$version\makensis.exe") |
        Where-Object { $_ }
}

foreach ($candidate in $candidates) {
    $command = Get-Command $candidate -CommandType Application -ErrorAction SilentlyContinue |
        Select-Object -First 1
    if ($command -and (& $command.Source /VERSION) -eq "v$version") {
        $command.Source
        exit 0
    }
}
# Callers read the path from standard output.
[Console]::Error.WriteLine("[ERROR] NSIS $version was not found. Set MAKENSIS to the full path of its makensis.exe, put it on PATH, or unpack it to %LOCALAPPDATA%\Programs\nsis-$version.")
exit 1
