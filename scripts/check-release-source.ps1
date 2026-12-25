# Fails unless the working tree is exactly the commit tagged v<Version>, so that a signed
# installer always has a published source. package.bat runs it before it builds a signed package.
# usage: powershell -ExecutionPolicy Bypass -File scripts\check-release-source.ps1 -Version 1.2.3
param([Parameter(Mandatory = $true)][string]$Version)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

$changes = @(git -C $root status --porcelain)
if ($LASTEXITCODE -ne 0) {
    Write-Host '[ERROR] git could not read the state of the working tree' -ForegroundColor Red
    exit 1
}
if ($changes) {
    Write-Host '[ERROR] A signed package needs a clean working tree. Commit or remove:' -ForegroundColor Red
    $changes | ForEach-Object { Write-Host "  $_" }
    exit 1
}
if (@(git -C $root tag --points-at HEAD) -cnotcontains "v$Version") {
    Write-Host "[ERROR] A signed package needs the tag v$Version on the checked-out commit" -ForegroundColor Red
    exit 1
}
Write-Host "[INFO] Source is the clean commit tagged v$Version"
