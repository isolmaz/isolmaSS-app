# Installs, updates, repairs and removes isolmaSS with installers compiled from installer.nsi and
# checks exit codes, files, registry values and running processes after each step.
# The `installer` job in .github/workflows/ci.yml runs it. It replaces and finally removes the
# current user's installation, so it refuses to run elsewhere unless -Force is given.
# usage: powershell -ExecutionPolicy Bypass -File scripts\installer-test.ps1 -Executable target\release\isolmass.exe [-Force]
# It reads messages of the installer and expects English Windows.
#Requires -PSEdition Desktop
param(
    [Parameter(Mandatory = $true)][string]$Executable,
    [switch]$Force
)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -and -not $Force) {
    Write-Host '[ERROR] This test replaces and removes the isolmaSS installation of the current user. Outside CI it needs -Force.' -ForegroundColor Red
    exit 1
}

$source = (Resolve-Path -LiteralPath $Executable).ProviderPath
$version = (Get-Item -LiteralPath $source).VersionInfo.FileVersion
$nsisScript = Join-Path (Split-Path -Parent $PSScriptRoot) 'installer.nsi'
$makensis = & (Join-Path $PSScriptRoot 'makensis.ps1')
if (-not $makensis) { exit 1 }

$work = Join-Path $env:TEMP "isolmass-installer-test-$PID"
$app = Join-Path $env:LOCALAPPDATA 'isolmaSS'
$installed = Join-Path $app 'isolmass.exe'
$backup = Join-Path $app 'isolmass.previous.exe'
$stale = Join-Path $app 'isolmass.stale.exe'
$settings = Join-Path $env:APPDATA 'isolmaSS\settings.json'
$temporary = Join-Path $env:TEMP 'isolmaSS'
$startMenu = Join-Path ([Environment]::GetFolderPath('Programs')) 'isolmaSS'
$windowsKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion'
$uninstallKey = "$windowsKey\Uninstall\isolmaSS"
$pathKey = "$windowsKey\App Paths\isolmass.exe"
$runKey = "$windowsKey\Run"

Add-Type -Namespace InstallerTest -Name Native -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
public static extern IntPtr FindWindowW(string className, string title);
[DllImport("user32.dll")]
public static extern bool PostMessageW(IntPtr window, uint message, IntPtr wParam, IntPtr lParam);
[DllImport("user32.dll")]
public static extern IntPtr GetDlgItem(IntPtr dialog, int id);
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
public static extern IntPtr SendMessageW(IntPtr window, uint message, IntPtr wParam, System.Text.StringBuilder lParam);
'@

function Step([string]$name) { Write-Host "==> $name" }

function Assert([bool]$condition, [string]$fact) {
    if (-not $condition) { throw "Not true: $fact" }
    Write-Host "  ok: $fact"
}

function Wait-Until([scriptblock]$condition, [string]$fact, [int]$seconds = 30) {
    $deadline = (Get-Date).AddSeconds($seconds)
    while (-not (& $condition)) {
        if ((Get-Date) -ge $deadline) { throw "Not true after $seconds seconds: $fact" }
        Start-Sleep -Milliseconds 200
    }
    Write-Host "  ok: $fact"
}

function New-Setup([string]$name, [string]$productVersion, [string]$executablePath) {
    $output = Join-Path $work "$name.exe"
    & $makensis /V2 "/DPRODUCT_VERSION=$productVersion" "/DPRODUCT_EXE_SOURCE=$executablePath" "/DPRODUCT_OUTPUT=$output" $nsisScript | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "makensis failed for the $name installer" }
    $output
}

$started = New-Object 'System.Collections.Generic.List[System.Diagnostics.Process]'
function Start-Program([string]$path, [string]$arguments) {
    $process = [Diagnostics.Process]::Start($path, $arguments)
    $started.Add($process)
    $process
}

# Waits for the process alone: an installer leaves the app that it started running.
function Wait-Exit([Diagnostics.Process]$process, [int]$code, [string]$what) {
    if (-not $process.WaitForExit(120000)) { throw "$what did not end within 2 minutes" }
    if ($process.ExitCode -ne $code) { throw "$what ended with exit code $($process.ExitCode) instead of $code" }
    Write-Host "  ok: $what ends with exit code $code"
}

function Install([string]$setup, [int]$code = 0) {
    Wait-Exit (Start-Program $setup '/S') $code 'silent setup'
}

function Get-App {
    Get-Process -Name isolmass -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $installed }
}

function Get-Tray { [InstallerTest.Native]::FindWindowW('isolmaSS_TrayClass', [NullString]::Value) }

function Close-App {
    $wmClose = 0x10
    [void][InstallerTest.Native]::PostMessageW((Get-Tray), $wmClose, [IntPtr]::Zero, [IntPtr]::Zero)
}

function Get-Digest([string]$path) { (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash }

function Assert-Installed {
    Assert ((Get-Digest $installed) -eq $digest) 'isolmass.exe is the tested executable'
    $expected = 'uninstall.exe', 'LICENSE', 'THIRD_PARTY_NOTICES.md', 'isolmaSS.url' | ForEach-Object { "$app\$_" }
    $expected += 'isolmaSS.lnk', 'Uninstall.lnk', 'Website.lnk' | ForEach-Object { "$startMenu\$_" }
    $missing = @($expected | Where-Object { -not (Test-Path -LiteralPath $_) })
    Assert ($missing.Count -eq 0) "support files and shortcuts exist $missing"
    Assert (-not (Test-Path -LiteralPath $backup)) 'no backup is left'
    Assert (-not (Test-Path -LiteralPath "$app\isolmass.new.exe")) 'no staged executable is left'
    $entry = Get-ItemProperty -LiteralPath $uninstallKey
    Assert ($entry.DisplayName -ceq 'isolmaSS') 'the registered name has no version'
    Assert ($entry.DisplayVersion -eq $version) "the registered version is $version"
    Assert ($entry.UninstallString -eq "`"$app\uninstall.exe`"") 'the uninstaller is registered'
    Assert ($entry.EstimatedSize -gt 0) 'the size is registered'
    Assert ((Get-Item -LiteralPath $pathKey).GetValue('') -eq $installed) 'the application path is registered'
}

function Assert-Restarted([int]$previousId) {
    $running = @(Get-App)
    Assert ($running.Count -eq 1) 'exactly one app process runs'
    Assert ($running[0].Id -ne $previousId) 'the app was started again'
}

# Starts a silent update as the app does; the app quits right after that.
function Start-Update([string]$setup) {
    $update = Start-Program $setup "/S /UPDATE /WAITPID=$((Get-App).Id)"
    Start-Sleep -Seconds 2
    Assert (-not $update.HasExited) 'the update waits for the app'
    Close-App
    $update
}

# Returns the text of the message box that a failed silent update shows, and answers it.
function Read-FailureMessage([Diagnostics.Process]$setup) {
    Wait-Until { $setup.Refresh(); $setup.MainWindowHandle -ne [IntPtr]::Zero } 'the failed update shows a message' 60
    $textControl = [InstallerTest.Native]::GetDlgItem($setup.MainWindowHandle, 0xFFFF)
    $wmGetText = 0x0D
    $text = New-Object Text.StringBuilder 2048
    [void][InstallerTest.Native]::SendMessageW($textControl, $wmGetText, [IntPtr]$text.Capacity, $text)
    [void]$setup.CloseMainWindow()
    $text.ToString()
}

try {
    New-Item -ItemType Directory -Path $work | Out-Null
    # Without automatic checks the started app stays off the network.
    if (-not (Test-Path -LiteralPath $settings)) {
        New-Item -ItemType Directory -Force -Path (Split-Path -Parent $settings) | Out-Null
        [IO.File]::WriteAllText($settings, '{"check_updates_automatically":false}')
    }

    Step 'Compile the installers'
    # Fails the startup check. Without arguments it runs on, like an old copy with an open pin.
    $standIn = Join-Path $work 'stand-in.exe'
    Add-Type -OutputType WindowsApplication -OutputAssembly $standIn -TypeDefinition @'
public static class StandIn {
    public static int Main(string[] arguments) {
        if (arguments.Length > 0) { return 3; }
        System.Threading.Thread.Sleep(System.Threading.Timeout.Infinite);
        return 0;
    }
}
'@
    $current = New-Setup 'current' $version $source
    $broken = New-Setup 'broken' '999.0.0' $standIn
    $older = New-Setup 'older' '0.0.1' $source
    $digest = Get-Digest $source
    $standInDigest = Get-Digest $standIn

    Step 'Install'
    Install $current
    Assert-Installed
    Assert (@(Get-App).Count -eq 0) 'a first silent installation does not start the app'

    Step 'Ignore libraries planted beside the executable'
    $planted = "$app\version.dll", "$app\winhttp.dll"
    foreach ($path in $planted) { [IO.File]::WriteAllText($path, 'not a library') }
    Wait-Exit (Start-Program $installed '--health-check') 0 'the startup check'
    Remove-Item -LiteralPath $planted

    Step 'Install again'
    Install $current
    Assert-Installed
    Assert (@(Get-App).Count -eq 0) 'an app that did not run is not started'

    Step 'Install again while the app runs'
    $running = Start-Program $installed ''
    Wait-Until { (Get-Tray) -ne [IntPtr]::Zero } 'the app has its tray window'
    Install $current
    Assert-Installed
    Assert-Restarted $running.Id

    Step 'Update'
    $previousId = (Get-App).Id
    Wait-Exit (Start-Update $current) 0 'the update'
    Assert-Installed
    Assert-Restarted $previousId

    Step 'Update that cannot wait for the app'
    $previousId = (Get-App).Id
    $update = Start-Program $current '/S /UPDATE /WAITPID=none'
    $message = Read-FailureMessage $update
    Assert ($message -match 'could not be updated' -and $message -match 'process identifier is invalid') "the message names the reason: $message"
    Wait-Exit $update 2 'the update'
    Assert-Installed
    Assert ((Get-App).Id -eq $previousId) 'the app keeps running'

    Step 'Update to a version that fails its startup check'
    $previousId = (Get-App).Id
    $update = Start-Update $broken
    $message = Read-FailureMessage $update
    Assert ($message -match 'failed its startup check' -and $message -match 'previous version was restored') "the message names reason and result: $message"
    Wait-Exit $update 8 'the update'
    Assert-Installed
    Wait-Until { (Get-Tray) -ne [IntPtr]::Zero } 'the restored app has its tray window'
    Assert-Restarted $previousId
    Close-App
    Wait-Until { @(Get-App).Count -eq 0 } 'the app quits'

    Step 'Refuse an older version'
    Install $older 10
    Assert-Installed

    Step 'Recover: working executable beside a backup'
    Copy-Item -LiteralPath $standIn -Destination $backup
    Install $current
    Assert-Installed
    Assert (-not (Test-Path -LiteralPath $stale)) 'the backup was deleted'

    Step 'Recover: the backup still runs'
    Copy-Item -LiteralPath $standIn -Destination $backup
    $pinned = Start-Program $backup ''
    Install $current
    Assert-Installed
    Assert ((Get-Digest $stale) -eq $standInDigest) 'the running copy was set aside'
    $pinned.Kill()
    $pinned.WaitForExit()
    Install $current
    Assert-Installed
    Assert (-not (Test-Path -LiteralPath $stale)) 'the next setup deletes the copy'

    Step 'Keep both copies when the installed executable does not work'
    Copy-Item -LiteralPath $source -Destination $backup
    Copy-Item -LiteralPath $standIn -Destination $installed -Force
    Install $current 4
    Assert ((Get-Digest $installed) -eq $standInDigest) 'the installed executable is unchanged'
    Assert ((Get-Digest $backup) -eq $digest) 'the backup is unchanged'

    Step 'Recover: only the backup is left'
    Remove-Item -LiteralPath $installed
    Install $current
    Assert-Installed

    Step 'Uninstall'
    [void](Start-Program $installed '')
    Wait-Until { (Get-Tray) -ne [IntPtr]::Zero } 'the app has its tray window'
    foreach ($folder in "$temporary\upload", "$temporary\drag") {
        New-Item -ItemType Directory -Force -Path $folder | Out-Null
        [IO.File]::WriteAllText("$folder\leftover.png", 'test')
    }
    if (-not (Test-Path -LiteralPath $runKey)) { New-Item -Path $runKey | Out-Null }
    Set-ItemProperty -LiteralPath $runKey -Name isolmaSS -Value $installed
    # The uninstaller runs a copy of itself with _?= and ends. Doing the same here gives access to
    # the exit code of that copy.
    $uninstaller = Join-Path $work 'uninstall.exe'
    Copy-Item -LiteralPath "$app\uninstall.exe" -Destination $uninstaller
    Wait-Exit (Start-Program $uninstaller "/S _?=$app") 0 'the uninstaller'
    Assert (@(Get-App).Count -eq 0) 'the app was closed'
    $removed = @($installed, $startMenu, "$temporary\upload", "$temporary\drag", $uninstallKey, $pathKey)
    $removed += 'uninstall.exe', 'LICENSE', 'THIRD_PARTY_NOTICES.md', 'isolmaSS.url' | ForEach-Object { "$app\$_" }
    $left = @($removed | Where-Object { Test-Path -LiteralPath $_ })
    Assert ($left.Count -eq 0) "program files, shortcuts, temporary copies and registry keys are gone $left"
    Assert ($null -eq (Get-Item -LiteralPath $runKey).GetValue('isolmaSS')) 'the startup entry is gone'
    Assert (Test-Path -LiteralPath $settings) 'settings are kept by a silent uninstall'
    Write-Host 'Installer test passed.' -ForegroundColor Green
} catch {
    $log = Join-Path $app 'logs\diagnostic.log'
    if (Test-Path -LiteralPath $log) {
        Write-Host '--- end of diagnostic.log'
        Get-Content -LiteralPath $log -Tail 40 | Out-Host
    }
    throw
} finally {
    @($started | Where-Object { -not $_.HasExited }) + @(Get-App) |
        ForEach-Object { Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue }
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}
