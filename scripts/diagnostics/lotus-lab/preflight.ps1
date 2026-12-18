#requires -Version 5.1
# Read-only preflight for the disposable LOTUSLAB guest.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = 'C:\LotusLab'

function Assert-PlainFile($path) {
    $item = Get-Item -LiteralPath $path -Force
    if ($item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Expected an ordinary file at $path"
    }
}

function Test-Registration($actual, $file, $windowsDirectory) {
    $relative = "%SystemRoot%\System32\$file"
    $absolute = Join-Path (Join-Path $windowsDirectory 'System32') $file
    return ($actual -is [string] -and ($actual -ieq $relative -or $actual -ieq $absolute))
}

function Get-RegistrationFailures($classes, $file, $windowsDirectory, $readRegistration) {
    foreach ($class in $classes) {
        $actual = & $readRegistration $class.Id
        if (!(Test-Registration $actual $file $windowsDirectory)) { $class.Name }
    }
}

$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
if ([Environment]::MachineName -ne 'LOTUSLAB' -or $identity.Name -ne 'LOTUSLAB\Tester' -or
    $PSScriptRoot -ne $root -or ![Environment]::Is64BitProcess -or
    $env:LOCALAPPDATA -ne [Environment]::GetFolderPath('LocalApplicationData')) {
    throw 'Requires LOTUSLAB\Tester, local profile and 64-bit PowerShell in C:\LotusLab.'
}
if ((Get-Item -LiteralPath $root -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {
    throw 'Linked lab directory refused.'
}
Assert-PlainFile "$root\guest-only"
Assert-PlainFile "$root\lotus-shell.exe"

$version = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
Write-Output "Windows build $($version.CurrentBuild).$($version.UBR)"
try {
    $packages = @(Get-AppxPackage -Name 'Microsoft.ScreenSketch' -ErrorAction Stop)
    if ($packages.Count -eq 0) { Write-Output 'ScreenSketch: missing' }
    else { Write-Output "ScreenSketch: $(($packages.Version | ForEach-Object { $_.ToString() }) -join ', ')" }
} catch { Write-Output 'ScreenSketch: lookup failed' }

$groups = @(
    @{ File = 'twinui.dll'; Hash = '7517676F7CB1024E86B61F5ECCA2C9489F841EE695F6FCD5B0932D49C71DE2B4'; Classes = @(
        @{ Name = 'MESSAGES'; Id = '0363215c-3b87-4c3d-8300-ff3fd3e02b91' },
        @{ Name = 'MONITORS'; Id = '205447d9-4af1-4f97-a773-e10ff2e44ead' },
        @{ Name = 'HOOKS'; Id = 'f94cdf40-02d6-4e79-89f7-b5357f3b1a39' },
        @{ Name = 'SETTINGS'; Id = 'a919ea73-490e-4d5c-9ba7-97cbc73119fe' },
        @{ Name = 'NOTIFICATIONS'; Id = 'a894ca92-2e31-4af2-bc7e-41079a8e5be9' },
        @{ Name = 'slot 24'; Id = '0f7650ee-9afa-47b4-9be7-f74d9d3c41d7' },
        @{ Name = 'slot 27'; Id = '1add3454-9cd8-449b-8777-341dac8a3b0a' },
        @{ Name = 'slot 29'; Id = '4bb24bc2-abfd-433d-935f-5950b42a4b3f' }
    ) },
    @{ File = 'twinui.pcshell.dll'; Hash = '72D8178D3F27C65B7365EC23ECDAAB80DE6F6D3B70B36B4048344DB7050B9506'; Classes = @(
        @{ Name = 'ACRYLIC'; Id = '85d88658-cfdb-4f51-ad06-4dac60cb5afb' },
        @{ Name = 'ENVIRONMENT'; Id = '8f70ded9-9e4e-4cd1-8547-c83666d055e3' },
        @{ Name = 'slot 94'; Id = 'f580a09b-ea6e-4d83-9a03-add6cb756ab3' }
    ) },
    @{ File = 'Windows.ImmersiveShell.ServiceProvider.dll'; Hash = 'F0D9730171F5E07A8386A3E4A8987D0F296D0891D5B980BEC987893DE88ED4D0'; Classes = @(
        @{ Name = 'CONTROLLER'; Id = '23650f94-13b8-4f39-b2c3-817e6564a756' }
        @{ Name = 'slot 21'; Id = '4075b76f-fcdc-43b6-b0b9-5a005b38b335' }
    ) }
)

$windowsDirectory = [Environment]::GetFolderPath('Windows')
$classesRoot = [Microsoft.Win32.RegistryKey]::OpenBaseKey(
    [Microsoft.Win32.RegistryHive]::ClassesRoot, [Microsoft.Win32.RegistryView]::Registry64)
try {
    $readRegistration = {
        param($id)
        $key = $classesRoot.OpenSubKey("CLSID\{$id}\InprocServer32")
        if ($null -eq $key) { return $null }
        try { return $key.GetValue('', $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames) }
        finally { $key.Dispose() }
    }
    foreach ($group in $groups) {
        try {
            $path = Join-Path (Join-Path $windowsDirectory 'System32') $group.File
            $hashState = if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -eq $group.Hash) { 'match' } else { 'MISMATCH' }
        } catch { $hashState = 'unavailable' }
        Write-Output "$($group.File) SHA256: $hashState"
        try {
            $failures = @(Get-RegistrationFailures $group.Classes $group.File $windowsDirectory $readRegistration)
            $state = if ($failures.Count -eq 0) { 'match' } else { 'MISMATCH: ' + ($failures -join ', ') }
        } catch { $state = 'lookup failed' }
        Write-Output "  InprocServer32: $state"
    }
} finally { $classesRoot.Dispose() }
