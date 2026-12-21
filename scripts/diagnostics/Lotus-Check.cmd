@echo off
setlocal DisableDelayedExpansion
title Lotus compatibility check
set "ps=%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe"
if exist "%SystemRoot%\Sysnative\WindowsPowerShell\v1.0\powershell.exe" set "ps=%SystemRoot%\Sysnative\WindowsPowerShell\v1.0\powershell.exe"
set "LOTUS_CHECK_FILE=%~f0"
"%ps%" -NoLogo -NoProfile -NonInteractive -Command "$ErrorActionPreference='Stop'; $body=([IO.File]::ReadAllText($env:LOTUS_CHECK_FILE) -split '(?m)^# PowerShell body\r?$',2)[1]; & ([scriptblock]::Create($body)); exit $LASTEXITCODE"
set "result=%errorlevel%"
echo.
if not "%~1"=="--no-pause" pause
exit /b %result%

# PowerShell body
# Keep the downloadable check self-contained. No profile, temp files or Lotus execution.
function Read-Value($hive, $path, $name) {
    $key = $hive.OpenSubKey($path)
    if (!$key) { return }
    try {
        if ($key.GetValueNames() -contains $name) {
            # Keep a present but unexpected type distinct from a missing policy.
            $value = $key.GetValue($name, $null, 'DoNotExpandEnvironmentNames')
            if ($value -is [string] -or $value -is [int]) { return $value }
            return [DBNull]::Value
        }
    } finally { $key.Dispose() }
}

function Test-Pin($path, $expected) {
    $name = [IO.Path]::GetFileName($path)
    try {
        $file = Get-Item -LiteralPath $path -Force
        if ($file.PSIsContainer -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            Write-Host "  $name - unexpected file type"
            return $false
        }
        $hash = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash
        if (!$hash) { throw 'No digest' }
        $match = $hash -eq $expected
        $status = if ($match) { 'verified' } else { 'different' }
        if ($name.EndsWith('.dll')) {
            $v = $file.VersionInfo
            $name += ' {0}.{1}.{2}.{3}' -f $v.FileMajorPart,$v.FileMinorPart,$v.FileBuildPart,$v.FilePrivatePart
        }
        Write-Host "  $name - $status"
        if (!$match) { Write-Host "    SHA256 $hash" }
        return $match
    } catch [System.Management.Automation.ItemNotFoundException] {
        Write-Host "  $name - missing"
    } catch {
        Write-Host "  $name - unreadable"
    }
    return $false
}

# Strict reference hashes only. Setup also verifies supported revision-only changes. Inspect the effective 64-bit HKCR view.
function Test-ControllerModule($name, $digest, $classes) {
    $path = Join-Path $system $name
    $fileOK = Test-Pin $path $digest
    $count = 0
    foreach ($id in $classes) {
        try {
            $dll = Read-Value ([Microsoft.Win32.Registry]::ClassesRoot) "CLSID\{$id}\InprocServer32" ''
            if ($dll -is [string] -and ($dll -eq $path -or $dll -eq "%SystemRoot%\System32\$name")) {
                $count++
                continue
            }
            Write-Host "    {$id} missing or unexpected server"
        } catch { Write-Host "    {$id} unreadable registration" }
    }
    Write-Host "    COM mappings $count/$($classes.Count)"
    return $fileOK -and $count -eq $classes.Count
}

function Test-Startup {
    $path = Join-Path $system 'Windows.ApplicationModel.dll'
    $fileOK = Test-Pin $path '1EEE4DE683C799D10A37AD87E787D9C93B498826643D41354DCA470AD02415BF'
    $count = 0
    foreach ($class in 'StartupTaskInternal','StartupTaskActivator') {
        $key = "SOFTWARE\Microsoft\WindowsRuntime\ActivatableClassId\Windows.ApplicationModel.Internal.$class"
        try {
            $type = Read-Value $machine $key 'ActivationType'
            $dll = Read-Value $machine $key 'DllPath'
            if ($type -is [int] -and $type -eq 0 -and $dll -is [string] -and $dll -eq $path) {
                $count++
                continue
            }
            Write-Host "    $class missing or unexpected activation mapping"
        } catch { Write-Host "    $class unreadable registration" }
    }
    Write-Host "    WinRT mappings $count/2"
    return $fileOK -and $count -eq 2
}

function Test-Payload($root) {
    # delivery.rs selects by receipt, never by highest directory or Setup version.
    $uninstall = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{EB208C8B-11C0-4B22-93A9-8113140647AA}_is1'
    $location = Read-Value $user $uninstall 'InstallLocation'
    if ($null -eq $location -and !(Test-Path -LiteralPath $root)) {
        Write-Host '  No default Lotus installation found.'
        return !$selected
    }
    if ($location -isnot [string] -or $location.TrimEnd('\') -ne $root -or
        ![IO.File]::Exists("$root\unins000.exe") -or ![IO.File]::Exists($launcher)) {
        Write-Host '  Default install registration, uninstaller or fixed launcher missing or different.'
        return $false
    }
    $folder = $root
    $setup = Read-Value $user $uninstall 'DisplayVersion'
    if ($setup -is [string] -and $setup -match '\A[0-9][0-9A-Za-z.+-]{0,95}\z') {
        Write-Host "  Setup record $setup (may differ from the sign-in selection)."
    }
    $v2 = $setup -is [string] -and $setup -match '\A2\.[0-9]+\.[0-9]+(?:[-+][0-9A-Za-z.+-]+)?\z'
    if (!$v2) {
        Write-Host '  Lotus 2 installation unconfirmed. Check the installed version before upgrading.'
    }
    $path = "$root\lotus-release.json"
    if (Test-Path -LiteralPath $path) {
        try {
            $file = Get-Item -LiteralPath $path -Force
            if ($file.Length -gt 65536 -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Unexpected receipt' }
            $receipt = [IO.File]::ReadAllText($path) | ConvertFrom-Json
            $version = $receipt.version
            # Only use a bounded, single version component from local metadata.
            $num = '(?:0|[1-9][0-9]*)'
            $part = "(?:$num|[0-9]*[a-zA-Z-][a-zA-Z0-9-]*)"
            if ($receipt -isnot [pscustomobject] -or $receipt.PSObject.Properties.Name -cnotcontains 'version' -or
                $receipt.PSObject.Properties.Name -cnotcontains 'restart_dock' -or
                $version -isnot [string] -or $version.Length -gt 96 -or
                $version -cnotmatch "\A$num\.$num\.$num(?:-$part(?:\.$part)*)?(?:\+[a-zA-Z0-9-]+(?:\.[a-zA-Z0-9-]+)*)?\z" -or
                $receipt.restart_dock -isnot [bool] -or
                ($null -ne $receipt.shell_pending -and $receipt.shell_pending -isnot [bool]) -or
                ($null -ne $receipt.previous_dock -and $receipt.previous_dock -isnot [string]) -or
                ($null -ne $receipt.settings_for_dock -and $receipt.settings_for_dock -isnot [string])) { throw 'Unexpected selection' }
            $folder = "$root\releases\$version"
            Write-Host "  Fixed launcher + sign-in receipt $version. Running dock and Settings may differ."
        } catch {
            Write-Host '  Release receipt unreadable or unexpected. Do not edit it or pick a release folder.'
            return $false
        }
    } else {
        Write-Host '  No release receipt. Checking the fixed installation.'
    }
    $complete = $true
    foreach ($name in 'lotus-shell.exe','lotus.exe','lotus-settings.exe') {
        if (![IO.File]::Exists("$folder\$name")) {
            Write-Host "  Selected files missing or inaccessible - $name"
            $complete = $false
        }
    }
    return $complete -and $v2
}

try {
    Write-Host 'Lotus 2 - Windows update check (26H2 x64, pre.10 reference)'
    Write-Host 'Read only. No downloads, repairs or desktop launches. Sign-in and features remain untested.'
    $os = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
    $arch = (Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment').PROCESSOR_ARCHITECTURE
    Write-Host "Windows $($os.DisplayVersion) $($os.EditionID) build $($os.CurrentBuildNumber).$($os.UBR) $arch"
    if ($arch -ne 'AMD64' -or ![Environment]::Is64BitProcess -or $os.InstallationType -ne 'Client' -or
        [int]$os.CurrentBuildNumber -lt 22000) {
        Write-Host 'Unsupported platform. This check requires x64 Windows 11.'
        exit 2
    }
    $listed = $os.EditionID -match '^(Professional(Education|Workstation)?|Education|Enterprise(S|SEval|Eval)?|IoTEnterpriseS?)N?$'
    if ($os.EditionID -like 'Core*') {
        Write-Host 'Home may ignore the custom shell policy. Microsoft does not list Home.'
    } elseif (!$listed) { Write-Host 'Custom shell policy support unknown for this edition.' }
    else { Write-Host 'Edition family listed for the Windows Custom User Interface policy.' }
    $target = $os.DisplayVersion -eq '26H2'
    if (!$target) { Write-Host 'Outside the 26H2 release target. Component results are informational.' }

    $system = [Environment]::SystemDirectory
    $machine = [Microsoft.Win32.Registry]::LocalMachine
    $user = [Microsoft.Win32.Registry]::CurrentUser
    Write-Host 'Desktop browser'
    $browser = Test-Pin "$system\shell32.dll" '896F4AEB5B662316C27D1CBBE11AF16FD9D7CBB8B0C92047DD90E9F20E986CE3'
    Write-Host 'Native controller'
    $twin = Test-ControllerModule 'twinui.dll' '06BDC47D3542466C2A78F6D84E6542EBD8E399D1EA6CDD2852A7A659B17228A8' @(
        '0363215c-3b87-4c3d-8300-ff3fd3e02b91','205447d9-4af1-4f97-a773-e10ff2e44ead',
        'f94cdf40-02d6-4e79-89f7-b5357f3b1a39','a919ea73-490e-4d5c-9ba7-97cbc73119fe','a894ca92-2e31-4af2-bc7e-41079a8e5be9')
    $pc = Test-ControllerModule 'twinui.pcshell.dll' '9F86CDEA28FAB3AB287EBC93EA70F4E9BFFFE44095B14FC29E973E48F857C00E' @(
        '85d88658-cfdb-4f51-ad06-4dac60cb5afb','8f70ded9-9e4e-4cd1-8547-c83666d055e3')
    $provider = Test-ControllerModule 'Windows.ImmersiveShell.ServiceProvider.dll' '113D14FAFEE870DABAB619350AB1E4A557212BDCF7DEDF6D597CE7E451219476' @(
        '23650f94-13b8-4f39-b2c3-817e6564a756','4075b76f-fcdc-43b6-b0b9-5a005b38b335')
    Write-Host 'Local symbols'
    $cache = Join-Path $env:LOCALAPPDATA 'Lotus\native-symbols'
    $desktopSymbols = Test-Pin "$cache\twinui.pcshell.pdb\21EBF8C7535EEFCFFBA43869628C0C281\twinui.pcshell.pdb" '4AD8DC221EEE815D5BC8AFB3AE02EFB6A24928245832DDE87ADBD82F762E2579'
    $providerSymbols = Test-Pin "$cache\Windows.ImmersiveShell.ServiceProvider.pdb\2A31853F6F12197771A606FD8E9F08571\Windows.ImmersiveShell.ServiceProvider.pdb" '16312B262383EDC41C11234E84B94D730936DF6A483FD2646BBD84CBB4AA020D'
    Write-Host 'Packaged startup (separate from desktop verification)'
    if (!(Test-Startup)) { Write-Host '  Unverified. Packaged startup may be skipped. Open affected apps manually.' }

    Write-Host 'Desktop selection'
    $root = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs\Lotus'
    $launcher = "$root\lotus-shell.exe"
    $policy = 'Software\Microsoft\Windows\CurrentVersion\Policies\System'
    $winlogon = 'Software\Microsoft\Windows NT\CurrentVersion\Winlogon'
    $choice = Read-Value $user $policy 'Shell'
    $selected = $choice -is [string] -and $choice -ceq ('"' + $launcher + '"')
    $foreign = !$selected -and $null -ne $choice
    $default = Read-Value $machine $winlogon 'Shell'
    $conflict = $null -ne (Read-Value $machine $policy 'Shell') -or
        $null -ne (Read-Value $user $winlogon 'Shell') -or $default -isnot [string] -or $default -ne 'explorer.exe'
    if ($foreign -or $conflict) {
        Write-Host '  Custom, managed or nonstandard shell configuration. Preserve it and consult its owner.'
    } elseif ($selected) {
        Write-Host '  Fixed Lotus launcher selected by policy. Permission and running version unknown.'
    } else { Write-Host '  Explorer defaults. No user shell policy.' }
    $payload = Test-Payload $root
    $command = '"' + $launcher + '"'
    $value = Read-Value $machine "$winlogon\ShellPrograms\$command" 'HandlesShellDesktopSwitchEvent'
    $missing = $null -eq $value
    $collision = !$missing -and !($value -is [int] -and $value -eq 1)
    if ($collision) { Write-Host '  Welcome registration conflict. Leave the existing value alone.' }
    elseif ($missing -and $selected) { Write-Host '  Welcome handoff missing for the selected command.' }
    elseif ($missing) { Write-Host '  Welcome handoff absent (expected before selection).' }
    else { Write-Host '  Welcome handoff registered for the fixed launcher.' }

    $modules = $browser -and $twin -and $pc -and $provider
    $symbols = $desktopSymbols -and $providerSymbols
    Write-Host ''
    if (!$modules) {
        Write-Host 'Outside this exact reference. Keep Explorer selected unless Lotus Setup verifies this build.'
    } elseif (!$symbols) {
        Write-Host 'Windows desktop files match. Matching Lotus Setup can fetch verified symbols during installation or update.'
    } else { Write-Host 'Desktop DLLs, COM mappings and cached symbols match this reference.' }
    $blocked = !$target -or !$listed -or !$modules -or !$payload -or $foreign -or $conflict -or $collision
    if ($blocked) { Write-Host 'Preflight blocked. Do not switch to Lotus based on this check.' }
    elseif (!$symbols) { Write-Host 'Symbol cache incomplete. Recheck after Setup.' }
    elseif ($selected -and $missing) { Write-Host 'Welcome handoff needs attention.' }
    else { Write-Host 'Static desktop checks passed. Sign-in remains untested.' }
    if (!$payload) { Write-Host 'Review the installation before signing out. Do not move or delete the fixed launcher.' }
    if ($selected -and !$conflict) {
        if ($missing -and !$blocked -and $symbols) {
            Write-Host 'In the current Lotus desktop use Desktop at sign-in > Repair if offered. This repairs Welcome only.'
        }
        if ([IO.File]::Exists($launcher)) {
            Write-Host 'To restore Explorer before signing out, use Lotus desktop choice and confirm restore with the same account.'
            Write-Host 'Task Manager > Run new task: "%LOCALAPPDATA%\Programs\Lotus\lotus-shell.exe" --choose-desktop'
        } else {
            Write-Host 'Launcher missing or inaccessible. Use Task Manager > explorer.exe and the missing-launcher steps in Lotus setup and recovery.txt.'
        }
    } elseif (!$foreign -and !$conflict -and ($blocked -or !$symbols)) {
        Write-Host 'Keep Explorer selected until the checks pass.'
    }
    if ($blocked) { exit 2 }
    if (!$symbols) { exit 3 }
    if ($selected -and $missing) { exit 4 }
    exit 0
} catch {
    Write-Host "Check incomplete at line $($_.InvocationInfo.ScriptLineNumber). Cannot verify the desktop. Preserve your current settings."
    exit 1
}
