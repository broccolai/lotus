#Requires -Version 7
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidatePattern('\A[a-z][a-z0-9]*(?:-[a-z0-9]+)*\z', Options = 'None')]
    [string] $Product,
    [Parameter(Mandatory)]
    [ValidatePattern('\A(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?\z')]
    [string] $Version,
    [Parameter(Mandatory)] [string] $Script,
    [Parameter(Mandatory)] [string] $OutputDirectory,
    [Parameter(Mandatory)] [ValidateRange(1, [long]::MaxValue)] [long] $MaximumInstallerBytes,
    [string] $Compiler,
    [switch] $StableManifest,
    [string] $NotesFile
)

$ErrorActionPreference = 'Stop'

$numericVersion, $prerelease = $Version -split '-', 2
if ($prerelease -and ($prerelease -split '\.' -match '^0[0-9]+$')) {
    throw "Invalid release version: $Version"
}
if ($StableManifest -and $prerelease) {
    throw 'A stable manifest requires a stable version'
}
if ($NotesFile -and -not $StableManifest) {
    throw 'Release notes require a stable manifest'
}

$notes = ''
if ($NotesFile) {
    $notesPath = (Resolve-Path -LiteralPath $NotesFile).ProviderPath
    $utf8 = [Text.UTF8Encoding]::new($false, $true)
    # Allow the three-byte UTF-8 BOM before checking the decoded text.
    if ((Get-Item -LiteralPath $notesPath).Length -gt (16KB + 3)) {
        throw 'Release notes exceed 16 KiB'
    }
    $notes = [IO.File]::ReadAllText($notesPath, $utf8)
    if ($utf8.GetByteCount($notes) -gt 16KB) { throw 'Release notes exceed 16 KiB' }
}

if (-not $Compiler) {
    $Compiler = @(
        "${env:ProgramFiles(x86)}/Inno Setup 6/ISCC.exe"
        "$env:LOCALAPPDATA/Programs/Inno Setup 6/ISCC.exe"
    ) | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
}
if (-not $Compiler -or -not (Test-Path -LiteralPath $Compiler -PathType Leaf)) {
    throw 'Install Inno Setup 6 or pass -Compiler'
}

$compilerPath = (Resolve-Path -LiteralPath $Compiler).ProviderPath
$scriptPath = (Resolve-Path -LiteralPath $Script).ProviderPath
$outputPath = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
[IO.Directory]::CreateDirectory($outputPath) | Out-Null
$work = Join-Path $outputPath ".installer-$([guid]::NewGuid().ToString('N'))"
[IO.Directory]::CreateDirectory($work) | Out-Null

$installer = "$Product-v$Version-windows-x86_64-setup.exe"
$sidecar = "$installer.sha256"
$markerName = "$Product-health.pending"
$markerPath = Join-Path $work $markerName
$markerKey = 'LOTUS_FRAMEWORK_HEALTH_MARKER'
$versionKey = $Product.ToUpperInvariant().Replace('-', '_') + '_VERSION'
$versionInfoKey = $versionKey + '_INFO'
$savedVersion = [Environment]::GetEnvironmentVariable($versionKey)
$savedVersionInfo = [Environment]::GetEnvironmentVariable($versionInfoKey)
$savedMarker = [Environment]::GetEnvironmentVariable($markerKey)

try {
    [IO.File]::WriteAllText($markerPath, $Version, [Text.Encoding]::ASCII)
    try {
        [Environment]::SetEnvironmentVariable($versionKey, $Version)
        [Environment]::SetEnvironmentVariable($versionInfoKey, "$numericVersion.0")
        [Environment]::SetEnvironmentVariable($markerKey, $markerPath)
        & $compilerPath "/O$work" "/F$([IO.Path]::GetFileNameWithoutExtension($installer))" $scriptPath | Out-Host
        if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed with exit code $LASTEXITCODE" }
    } finally {
        [Environment]::SetEnvironmentVariable($versionKey, $savedVersion)
        [Environment]::SetEnvironmentVariable($versionInfoKey, $savedVersionInfo)
        [Environment]::SetEnvironmentVariable($markerKey, $savedMarker)
    }

    $packagePath = Join-Path $work $installer
    $file = [IO.File]::OpenRead($packagePath)
    try {
        $size = $file.Length
        if ($size -eq 0 -or $size -gt $MaximumInstallerBytes) {
            throw "Installer must be between 1 and $MaximumInstallerBytes bytes"
        }
        $hash = (Get-FileHash -InputStream $file -Algorithm SHA256).Hash.ToLowerInvariant()
    } finally { $file.Dispose() }

    [IO.File]::WriteAllText((Join-Path $work $sidecar), "$hash  $installer`n", [Text.Encoding]::ASCII)
    $artifacts = @($installer, $sidecar)
    if ($StableManifest) {
        $manifest = [ordered]@{
            schema = 1
            version = $Version
            installer = $installer
            sha256 = $hash
            size = $size
            notes = $notes
        } | ConvertTo-Json -Compress
        if ([Text.Encoding]::UTF8.GetByteCount($manifest) -gt 64KB) {
            throw 'Stable manifest exceeds 64 KiB'
        }
        [IO.File]::WriteAllText((Join-Path $work 'latest.json'), $manifest)
        $artifacts += 'latest.json'
    }

    # Serialize writes to the same output directory. Leave the lock file in place
    # so concurrent runs always open the same file.
    $lock = [IO.File]::Open((Join-Path $outputPath '.installer.lock'), 'OpenOrCreate', 'Write', 'None')
    try {
        foreach ($artifact in $artifacts) {
            [IO.File]::Move((Join-Path $work $artifact), (Join-Path $outputPath $artifact), $true)
        }
    } finally { $lock.Dispose() }
    Write-Output (Join-Path $outputPath $installer)
} finally {
    foreach ($artifact in $installer, $sidecar, 'latest.json', $markerName) {
        [IO.File]::Delete((Join-Path $work $artifact))
    }
    if (-not (Get-ChildItem -LiteralPath $work -Force | Select-Object -First 1)) {
        [IO.Directory]::Delete($work)
    }
}
