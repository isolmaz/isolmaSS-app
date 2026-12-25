# Chooses which tests CI runs for a change. Used by the `plan` job in .github/workflows/ci.yml.
# usage in CI:  pwsh scripts/ci-test-plan.ps1 -Base <base sha> -Head <head sha>
# manual test:  pwsh scripts/ci-test-plan.ps1 -Files src/overlay/render.rs,cloudflare/worker.mjs
# Without a base commit (a push to main) it chooses everything. For a pull request it chooses the
# changed modules and every module whose source refers to one of them. Modules without tests get no job.
# Prints the plan and, when GITHUB_OUTPUT is set, writes the outputs `filters` (JSON array of cargo
# test filters; `all` is the complete, unfiltered run), `has_tests` and `worker` (true/false).
param(
    [string]$Base = '',
    [string]$Head = 'HEAD',
    [string[]]$Files
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

# The source text of each module: src/<module>.rs and src/<module>/. main.rs is the crate root.
$sources = [ordered]@{}
foreach ($file in Get-ChildItem -Path (Join-Path $root 'src') -Filter '*.rs' -File | Sort-Object Name) {
    if ($file.BaseName -eq 'main') { continue }
    $paths = @($file.FullName)
    $folder = Join-Path $file.DirectoryName $file.BaseName
    if (Test-Path -LiteralPath $folder) {
        $paths += @(Get-ChildItem -LiteralPath $folder -Filter '*.rs' -File -Recurse | ForEach-Object { $_.FullName })
    }
    $sources[$file.BaseName] = ($paths | ForEach-Object { [IO.File]::ReadAllText($_) }) -join "`n"
}
$tested = @($sources.Keys | Where-Object { $sources[$_].Contains('#[test]') })

# A change to one of these can affect every module.
$globalPatterns = @(
    '^Cargo\.toml$', '^Cargo\.lock$', '^\.cargo/', '^build\.rs$', '^rust-toolchain\.toml$',
    '^resources/', '^src/main\.rs$', '^\.github/workflows/', '^scripts/ci-test-plan\.ps1$'
)

$everything = $false
$changed = @()
if ($PSBoundParameters.ContainsKey('Files')) {
    $changed = @($Files | ForEach-Object { $_ -split ',' } | Where-Object { $_ })
} elseif ([string]::IsNullOrWhiteSpace($Base)) {
    $everything = $true
} else {
    $changed = @(git -C $root diff --name-only "$Base...$Head")
    if ($LASTEXITCODE -ne 0) {
        Write-Host "git diff $Base...$Head failed; testing everything."
        $everything = $true
        $changed = @()
    }
}
$changed = @($changed | ForEach-Object { $_.Trim().Replace('\', '/') } | Where-Object { $_ })

$worker = $false
$selected = [System.Collections.Generic.HashSet[string]]::new()
foreach ($file in $changed) {
    foreach ($pattern in $globalPatterns) {
        if ($file -match $pattern) { $everything = $true }
    }
    if ($file -like 'cloudflare/*') { $worker = $true }
    if ($file -match '^src/([^/]+?)(\.rs)?(/.*)?$') {
        $name = $Matches[1]
        # crate::<module>, alone or anywhere inside a `crate::{...}` list.
        $reference = "\bcrate::(?:$name\b|\{[^;]*\b$name\b)"
        foreach ($module in $sources.Keys) {
            if ($module -eq $name -or $sources[$module] -cmatch $reference) { [void]$selected.Add($module) }
        }
        # The translation coverage test scans every source file.
        if ($file -like '*.rs') { [void]$selected.Add('i18n') }
    } else {
        # Modules that embed the file (from src/<module>.rs or a nested submodule), such as the Worker source.
        $embedded = '"(?:\.\./)+' + [regex]::Escape($file) + '"'
        foreach ($module in $sources.Keys) {
            if ($sources[$module] -cmatch $embedded) { [void]$selected.Add($module) }
        }
    }
}

$modules = @($tested | Where-Object { $selected.Contains($_) })
if ($everything) { $worker = $true }
# Building takes most of a job's time, so one complete run beats many module jobs. It also
# includes the tests of main.rs, which no module filter matches.
if ($everything -or $modules.Count * 2 -gt $tested.Count) {
    $filters = @('all')
} else {
    $filters = @($modules | ForEach-Object { "${_}::" })
}

$json = '[' + (($filters | ForEach-Object { '"' + $_ + '"' }) -join ',') + ']'
$hasTests = if ($filters.Count -gt 0) { 'true' } else { 'false' }
$workerOut = if ($worker) { 'true' } else { 'false' }

Write-Host "changed files: $($changed.Count)$(if ($everything) { ' (everything)' })"
Write-Host "filters=$json"
Write-Host "has_tests=$hasTests"
Write-Host "worker=$workerOut"
if ($env:GITHUB_OUTPUT) {
    Add-Content -Path $env:GITHUB_OUTPUT -Value "filters=$json", "has_tests=$hasTests", "worker=$workerOut"
}
