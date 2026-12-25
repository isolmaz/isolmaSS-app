# Completes a signed package: builds the portable ZIP and writes SHA256SUMS.txt, the SHA-256 list of
# the three assets of a GitHub release. package.bat runs it after it verified the signature.
# usage: powershell -ExecutionPolicy Bypass -File scripts\release-assets.ps1 -Directory target\release
param([Parameter(Mandatory = $true)][string]$Directory)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$folder = (Resolve-Path -LiteralPath $Directory).ProviderPath

Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
$portable = Join-Path $folder 'isolmass-portable-windows-x64.zip'
if (Test-Path -LiteralPath $portable) { Remove-Item -LiteralPath $portable }
$archive = [IO.Compression.ZipFile]::Open($portable, 'Create')
try {
    foreach ($file in "$folder\isolmass.exe", "$root\LICENSE", "$root\THIRD_PARTY_NOTICES.md") {
        [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
            $archive, $file, (Split-Path -Leaf $file), 'Optimal')
    }
} finally {
    $archive.Dispose()
}

$sha = [Security.Cryptography.SHA256]::Create()
$sums = foreach ($name in 'isolmass-setup.exe', 'isolmass-setup.exe.sig', 'isolmass-portable-windows-x64.zip') {
    $digest = $sha.ComputeHash([IO.File]::ReadAllBytes("$folder\$name"))
    [BitConverter]::ToString($digest).Replace('-', '').ToLowerInvariant() + "  $name"
}
$sha.Dispose()
[IO.File]::WriteAllText("$folder\SHA256SUMS.txt", ($sums -join "`n") + "`n")
Write-Host "[INFO] Release assets in ${folder}, SHA-256 in SHA256SUMS.txt:"
$sums | ForEach-Object { Write-Host "  $_" }
