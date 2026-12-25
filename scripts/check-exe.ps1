# Fails when the release executable needs the Visual C++ runtime, which Windows does not ship,
# or contains the profile path of the user who built it.
# usage: powershell -ExecutionPolicy Bypass -File scripts\check-exe.ps1 -Path target\release\isolmass.exe [-ProfilePath DIR]
param(
    [Parameter(Mandatory = $true)][string]$Path,
    [string]$ProfilePath
)
$ErrorActionPreference = 'Stop'

$bytes = [IO.File]::ReadAllBytes((Resolve-Path -LiteralPath $Path).ProviderPath)
# Latin-1 turns every byte into one character, so a string is found by its encoded bytes.
$latin1 = [Text.Encoding]::GetEncoding(28591)
$text = $latin1.GetString($bytes)
foreach ($library in 'VCRUNTIME140', 'MSVCP140', 'api-ms-win-crt-') {
    if ($text.IndexOf($library, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
        Write-Host "[ERROR] $Path depends on $library; check .cargo\config.toml and RUSTFLAGS" -ForegroundColor Red
        exit 1
    }
}
if ($ProfilePath) {
    foreach ($encoding in [Text.Encoding]::UTF8, [Text.Encoding]::Unicode) {
        $encoded = $latin1.GetString($encoding.GetBytes($ProfilePath))
        if ($text.IndexOf($encoded, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
            Write-Host "[ERROR] $Path contains the profile path of the build user" -ForegroundColor Red
            exit 1
        }
    }
}
Write-Host "[INFO] $Path needs no Visual C++ runtime"
