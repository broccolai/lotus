#Requires -Version 7
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string] $Version,
    [Parameter(Mandatory)][string] $OutputDirectory
)
$ErrorActionPreference = 'Stop'
foreach ($name in 'lotus', 'lotus-shell', 'lotus-settings') {
    $exe = Get-Item -LiteralPath "target/release/$name.exe"
    if ($exe.VersionInfo.ProductVersion -cne $Version) { throw "Unexpected version in $name.exe" }
}
$bundle = Join-Path $OutputDirectory 'release-bundle'
New-Item -ItemType Directory -Path $bundle | Out-Null
$archive = Join-Path $bundle "lotus-v$Version-windows-x86_64.zip"
$stage = Join-Path $OutputDirectory "portable"
New-Item -ItemType Directory -Path $stage | Out-Null
Copy-Item target\release\lotus.exe, target\release\lotus-settings.exe, target\release\lotus-shell.exe, LICENSE, THIRD_PARTY_NOTICES.md, README.md -Destination $stage
$docs = Join-Path $stage "docs"
New-Item -ItemType Directory -Path $docs | Out-Null
Copy-Item docs\standalone-shell.md -Destination $docs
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

$setup = ./vendor/lotus-framework/scripts/Build-WindowsInstaller.ps1 `
    -Product lotus -Version $Version -Script installer/lotus.iss `
    -OutputDirectory $OutputDirectory -MaximumInstallerBytes 64MB
Copy-Item $setup, "$setup.sha256" -Destination $bundle
./scripts/ci/Write-UpdatePlans.ps1 -Version $Version -Destination $bundle
foreach ($file in Get-ChildItem $bundle -File | Where-Object Extension -in '.zip','.exe') {
    $digest = (Get-FileHash $file.FullName -Algorithm SHA256).Hash
    if ((Get-Content "$($file.FullName).sha256" -Raw).Trim() -ne "$digest  $($file.Name)") {
        throw "Invalid checksum for $file"
    }
}
