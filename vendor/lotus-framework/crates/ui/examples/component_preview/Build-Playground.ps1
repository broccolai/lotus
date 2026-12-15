# From the framework root, pass any component-preview switches after this script.
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '../../../..')).Path
Push-Location $root
try {
    $version = '0.2.130'
    $local = "target/wasm-bindgen-$version-x86_64-pc-windows-msvc/wasm-bindgen.exe"
    $bindgen = if (Test-Path $local) { (Resolve-Path $local).Path } else { 'wasm-bindgen' }
    if ((& $bindgen --version) -ne "wasm-bindgen $version") {
        throw "Install wasm-bindgen-cli $version to match Cargo.lock"
    }
    $target = 'wasm32-unknown-unknown'
    $build = (cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json).target_directory
    $web = Join-Path $build lotus-web
    $example = @('--locked', '-p', 'lotus-framework-ui', '--features', 'preview', '--example', 'component-preview')
    cargo build @example --target $target --release
    if ($LASTEXITCODE) { throw "Wasm build failed. Check rustup target add $target" }
    & $bindgen --target no-modules --no-typescript --out-name lotus --out-dir $web (Join-Path $build "$target/release/examples/component-preview.wasm")
    if ($LASTEXITCODE) { throw 'Could not generate WebAssembly bindings' }
    # Local HTML cannot fetch a sibling .wasm under file://. Load the bytes as
    # a classic script and compile once for all the visible examples.
    $bytes = [IO.File]::ReadAllBytes((Join-Path $web 'lotus_bg.wasm'))
    [IO.File]::WriteAllText((Join-Path $web 'module.js'), "window.lotusBytes=atob('$([Convert]::ToBase64String($bytes))');")
    cargo run @example -- --web $web @args
    if ($LASTEXITCODE) { throw 'Catalogue export failed' }
} finally {
    Pop-Location
}
