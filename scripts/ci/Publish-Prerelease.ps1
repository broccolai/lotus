#Requires -Version 7.3
# Run from a clean release commit. Without -Publish this only builds and verifies.
[CmdletBinding()]
param([switch] $Publish)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$repo = 'broccolai/lotus'

function Assert-ReleaseSource {
    if ((git status --porcelain) -or (git rev-parse HEAD) -cne $head) {
        throw 'Release source must be clean and unchanged'
    }
    if ($Publish) {
        if ((git cat-file -t "refs/tags/$tag") -ne 'tag' -or
            (git rev-parse "refs/tags/$tag^{}") -cne $head -or
            (gh api "repos/$repo/git/ref/tags/$tag" --jq '.object.sha') -cne (git rev-parse "refs/tags/$tag")) {
            throw 'Push the matching annotated prerelease tag first'
        }
    }
}

function Confirm-Assets {
    $release = gh release view $tag --repo $repo --json assets,isDraft,isPrerelease,url | ConvertFrom-Json
    if (!$release.isPrerelease -or $release.assets.Count -ne $files.Count) { throw 'Unexpected prerelease manifest' }
    foreach ($file in $files) {
        $asset = @($release.assets | Where-Object name -CEQ $file.Name)
        $hash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash
        if ($asset.Count -ne 1 -or $asset[0].size -ne $file.Length -or $asset[0].digest -ne "sha256:$hash") {
            throw "Upload mismatch for $($file.Name)"
        }
    }
    return $release
}

Push-Location (Join-Path $PSScriptRoot '../..')
try {
    $head = git rev-parse HEAD
    $metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    $version = ($metadata.packages | Where-Object name -eq 'lotus-app').version
    if ($version -cnotmatch '^2\.\d+\.\d+-pre\.\d+$') { throw 'Expected 2.x.y-pre.N' }
    $tag = "v$version"
    Assert-ReleaseSource
    if ((git rev-parse --is-shallow-repository) -ne 'false') { throw 'Update plans need full history' }
    if ($Publish) {
        git fetch origin --tags
        $existing = gh release list --repo $repo --limit 100 --json tagName | ConvertFrom-Json
        if ($tag -in $existing.tagName) { throw "Already exists or draft pending: $tag" }
    }
    ./vendor/lotus-framework/scripts/Test-Runtime.ps1
    ./scripts/ci/verify.ps1
    cargo build --release --locked --config profile.release.debug=1 -p lotus-app -p lotus-settings-window
    $output = Join-Path 'dist' "$tag-$([guid]::NewGuid().ToString('N'))"
    # Preserve the actual linked pairs privately. Only release-bundle is published.
    $symbols = New-Item -ItemType Directory -Path (Join-Path $output 'local-symbols')
    foreach ($name in 'lotus', 'lotus-shell', 'lotus-settings') {
        $stem = $name.Replace('-', '_')
        Copy-Item -LiteralPath "target/release/$name.exe", "target/release/$stem.pdb" -Destination $symbols.FullName
    }
    $head | Set-Content (Join-Path $symbols.FullName 'commit.txt') -Encoding ascii
    Write-Host "Private debug files retained locally in $($symbols.FullName)"
    ./scripts/ci/Package-Windows.ps1 -Version $version -OutputDirectory $output
    Assert-ReleaseSource
    $bundle = Join-Path $output 'release-bundle'
    if (!$Publish) {
        Write-Host "Local build only: $bundle"
        return
    }
    $files = @(Get-ChildItem -LiteralPath $bundle -File)
    $paths = $files.FullName
    $notes = (git tag -l $tag --format='%(contents)') -join "`n"
    if (!$notes.Trim()) { throw 'Missing release notes' }
    gh release create $tag @paths --repo $repo --verify-tag --title "lotus $tag" --notes $notes --prerelease --draft
    if (!(Confirm-Assets).isDraft) { throw 'Expected a draft' }
    gh release edit $tag --repo $repo --draft=false --prerelease
    $published = Confirm-Assets
    if ($published.isDraft) { throw 'Release is still a draft' }
    Write-Host "Verified $($files.Count) files at $($published.url)"
} finally {
    Pop-Location
}
