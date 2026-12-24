# Fails when the release executable needs the Visual C++ runtime, which Windows does not ship,
# or contains the profile path of the user who built it.
# usage: powershell -ExecutionPolicy Bypass -File scripts\check-exe.ps1 -Path target\release\isolmass.exe [-ProfilePath DIR]
param(
    [Parameter(Mandatory = $true)][string]$Path,
    [string]$ProfilePath
)
$ErrorActionPreference = 'Stop'

$bytes = [IO.File]::ReadAllBytes((Resolve-Path -LiteralPath $Path).ProviderPath)
$text = [Text.Encoding]::GetEncoding(28591).GetString($bytes)
foreach ($library in 'VCRUNTIME140', 'MSVCP140', 'api-ms-win-crt-') {
    if ($text.IndexOf($library, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
        Write-Host "[ERROR] $Path depends on $library; check .cargo\config.toml and RUSTFLAGS" -ForegroundColor Red
        exit 1
    }
}
if ($ProfilePath -and $text.IndexOf($ProfilePath, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
    Write-Host "[ERROR] $Path contains the profile path of the build user" -ForegroundColor Red
    exit 1
}
Write-Host "[INFO] $Path needs no Visual C++ runtime"
