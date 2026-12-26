#Requires -Version 7
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string] $Version,
    [Parameter(Mandatory)][string] $OutputDirectory,
    [switch] $KeepSymbols
)
$ErrorActionPreference = 'Stop'

# Setup reads target/release directly. Only a native build puts its binaries
# there. Check Cargo's actual outputs even when the old files have this version.
$root = (Resolve-Path -LiteralPath "$PSScriptRoot/../..").ProviderPath
if ($PWD.ProviderPath -ne $root) { throw 'Run packaging from the repository root' }
$hostInfo = rustc -vV
if ($LASTEXITCODE -ne 0 -or $hostInfo -cnotcontains 'host: x86_64-pc-windows-msvc') {
    throw 'Packaging requires the native x86_64-pc-windows-msvc toolchain'
}
$build = @('build', '--release', '--locked', '--message-format=json-render-diagnostics',
    '-p', 'lotus-app', '-p', 'lotus-settings-window')
if ($KeepSymbols) { $build += '--config', 'profile.release.debug=1' }
$artifacts = @(cargo @build | ForEach-Object {
    $message = $_ | ConvertFrom-Json
    if ($message.reason -eq 'compiler-artifact' -and $message.executable) { $message }
})
if ($LASTEXITCODE -ne 0) { throw "Release build failed with exit code $LASTEXITCODE" }

$executables = foreach ($name in 'lotus', 'lotus-shell', 'lotus-settings') {
    $artifact = @($artifacts | Where-Object { $_.target.name -ceq $name -and 'bin' -in $_.target.kind })
    $expected = Join-Path $root "target/release/$name.exe"
    if ($artifact.Count -ne 1 -or $artifact[0].executable -ne $expected) {
        throw "Expected Cargo to produce $expected. Check build.target and target-dir overrides."
    }
    $exe = Get-Item -LiteralPath $expected
    if ($exe.VersionInfo.ProductVersion -cne $Version) { throw "Unexpected version in $name.exe" }
    $exe
}
$bundle = Join-Path $OutputDirectory 'release-bundle'
New-Item -ItemType Directory -Path $bundle | Out-Null
$archive = Join-Path $bundle "lotus-v$Version-windows-x86_64.zip"
$stage = Join-Path $OutputDirectory "portable"
New-Item -ItemType Directory -Path $stage | Out-Null
Copy-Item -LiteralPath $executables.FullName -Destination $stage
if ($KeepSymbols) {
    # Preserve linked pairs privately. Only release-bundle is published.
    $symbols = New-Item -ItemType Directory -Path (Join-Path $OutputDirectory 'local-symbols')
    foreach ($exe in $executables) {
        $pdb = Join-Path $exe.DirectoryName ($exe.BaseName.Replace('-', '_') + '.pdb')
        Copy-Item -LiteralPath (Join-Path $stage $exe.Name), $pdb -Destination $symbols.FullName
    }
    git rev-parse HEAD | Set-Content (Join-Path $symbols.FullName 'commit.txt') -Encoding ascii
    if ($LASTEXITCODE -ne 0) { throw 'Failed to record release commit' }
    Write-Host "Private debug files retained locally in $($symbols.FullName)"
}
Copy-Item LICENSE, THIRD_PARTY_NOTICES.md -Destination $stage
Copy-Item installer\standalone-setup.txt -Destination (Join-Path $stage 'Lotus setup and recovery.txt')
$licenses = Join-Path $stage "licenses"
New-Item -ItemType Directory -Path $licenses | Out-Null
Copy-Item vendor\lotus-framework\crates\core\assets\fonts\InstrumentSans-OFL.txt -Destination $licenses
Copy-Item vendor\lotus-framework\crates\ui\assets\lucide\LICENSE -Destination (Join-Path $licenses "Lucide.txt")
Copy-Item vendor\lotus-framework\crates\ui\assets\tabler\LICENSE -Destination (Join-Path $licenses "Tabler.txt")
Copy-Item vendor\lotus-framework\crates\ui\assets\phosphor\LICENSE -Destination (Join-Path $licenses "Phosphor.txt")
Copy-Item licenses\*.txt -Destination $licenses
Compress-Archive -Path "$stage\*" -DestinationPath $archive
$hash = (Get-FileHash $archive -Algorithm SHA256).Hash.ToLowerInvariant()
"$hash  $(Split-Path $archive -Leaf)" | Set-Content "$archive.sha256" -Encoding ascii

./scripts/ci/Write-UpdatePackage.ps1 -Version $Version -Stage $stage -Destination $bundle
$oldPackage = $env:LOTUS_PACKAGE_DIR
try {
    $env:LOTUS_PACKAGE_DIR = (Resolve-Path -LiteralPath $stage).ProviderPath
    $setup = ./vendor/lotus-framework/scripts/Build-WindowsInstaller.ps1 `
        -Product lotus -Version $Version -Script installer/lotus.iss `
        -OutputDirectory $OutputDirectory -MaximumInstallerBytes 64MB
} finally { $env:LOTUS_PACKAGE_DIR = $oldPackage }
foreach ($exe in $executables) {
    if ((Get-FileHash -LiteralPath $exe.FullName).Hash -ne (Get-FileHash -LiteralPath (Join-Path $stage $exe.Name)).Hash) {
        throw "$($exe.Name) changed while packaging"
    }
}
Copy-Item $setup, "$setup.sha256" -Destination $bundle
./scripts/ci/Write-UpdatePlans.ps1 -Version $Version -Destination $bundle
foreach ($file in Get-ChildItem $bundle -File | Where-Object Extension -in '.zip','.exe') {
    $digest = (Get-FileHash $file.FullName -Algorithm SHA256).Hash
    if ((Get-Content "$($file.FullName).sha256" -Raw).Trim() -ne "$digest  $($file.Name)") {
        throw "Invalid checksum for $file"
    }
}
