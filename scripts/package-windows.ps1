param(
    [Parameter(Mandatory)]
    [ValidatePattern('^v[0-9]+\.[0-9]+\.[0-9]+(-[a-zA-Z0-9.]+)?$')]
    [string]$Tag,
    [string]$OutputDirectory = 'dist'
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Push-Location -LiteralPath $repo
try {
    $expectedTag = 'v' + (Select-String -LiteralPath 'Cargo.toml' -Pattern '^version = "([^"]+)"$').Matches[0].Groups[1].Value
    if ($Tag -ne $expectedTag) {
        throw "Release tag $Tag does not match package version $expectedTag"
    }
    $name = "RDF-$Tag-windows-x64"
    foreach ($entry in $name, "$name.zip", "$name.zip.sha256") {
        if (Test-Path -LiteralPath (Join-Path $OutputDirectory $entry)) {
            throw "Destination already exists. Choose a fresh -OutputDirectory for $entry"
        }
    }
    $runtime = if ($env:RDF_PDFIUM_DIR) { $env:RDF_PDFIUM_DIR } else { '.rdf-runtime' }
    python scripts/check_toolchain.py
    if ($LASTEXITCODE -ne 0) { throw 'Check the Rust toolchain pin' }
    $sysroot = rustc --print sysroot
    if ($LASTEXITCODE -ne 0) { throw 'Could not locate Rust' }
    $targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
    $releaseDir = Join-Path $targetDir 'x86_64-pc-windows-msvc/release'
    # Require Cargo to build both programs even when a previous ZIP or helper exists.
    # Panic locations in both programs can otherwise include a local account or
    # checkout path. Encoded flags keep paths with spaces as single arguments.
    $previousFlags = $env:CARGO_ENCODED_RUSTFLAGS
    try {
        $separator = [char]31
        $flags = if ($null -ne $previousFlags) { $previousFlags } else { $env:RUSTFLAGS -split '\s+' }
        $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
        $remaps = @(
            "--remap-path-prefix=$HOME=/home/builder"
            "--remap-path-prefix=$([IO.Path]::GetFullPath($cargoHome, $repo))=/cargo"
            "--remap-path-prefix=$repo=/rdf"
            "--remap-path-prefix=$([IO.Path]::GetFullPath($targetDir, $repo))=/target"
        )
        $env:CARGO_ENCODED_RUSTFLAGS = (@($flags | Where-Object { $_ }) + $remaps) -join $separator
        cargo build --release --locked --target x86_64-pc-windows-msvc --target-dir $targetDir --bin rdf --bin rdf-guard
        if ($LASTEXITCODE -ne 0) { throw "RDF build failed ($LASTEXITCODE)" }
    } finally {
        $env:CARGO_ENCODED_RUSTFLAGS = $previousFlags
    }
    $files = [ordered]@{
        'RDF.exe' = Join-Path $releaseDir 'rdf.exe'
        'rdf-guard.exe' = Join-Path $releaseDir 'rdf-guard.exe'
        'pdfium.dll' = Join-Path $runtime 'pdfium.dll'
        'LICENSE' = 'LICENSE'
        'PDFium-LICENSE.txt' = 'PDFium-LICENSE.txt'
        'THIRD-PARTY-NOTICES.txt' = 'THIRD-PARTY-NOTICES.txt'
        'COPYRIGHT-library.html' = Join-Path $sysroot 'share/doc/rust/COPYRIGHT-library.html'
        'Lopdf-LICENSE.txt' = 'Lopdf-LICENSE.txt'
        'Font-LICENSES.txt' = 'Font-LICENSES.txt'
        'README.md' = 'README.md'
    }
    foreach ($file in $files.Keys) {
        if (!(Test-Path -LiteralPath $files[$file] -PathType Leaf)) {
            throw "Missing Windows distribution file $file"
        }
    }
    # Verify the ZIP in temporary storage before publishing to the empty destination.
    $output = (New-Item -ItemType Directory -Force -Path $OutputDirectory).FullName
    $package = Join-Path $output $name
    $stage = (New-Item -ItemType Directory -Path (Join-Path $output ([IO.Path]::GetRandomFileName()))).FullName
    $zip = Join-Path $stage "$name.zip"
    try {
        $archive = [IO.Compression.ZipFile]::Open($zip, [IO.Compression.ZipArchiveMode]::Create)
        try {
            foreach ($file in $files.Keys) {
                $source = (Resolve-Path -LiteralPath $files[$file]).Path
                [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
                    $archive, $source, "$name/$file", [System.IO.Compression.CompressionLevel]::SmallestSize
                ) | Out-Null
            }
        } finally {
            $archive.Dispose()
        }
        python scripts/check_licenses.py --zip $zip
        if ($LASTEXITCODE -ne 0) { throw 'Package license verification failed' }
        $hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
        "$hash  $name.zip" | Set-Content -LiteralPath "$zip.sha256" -Encoding ascii

        # The local portable folder gets precisely the bytes that passed verification.
        New-Item -ItemType Directory -Path $package | Out-Null
        $archive = [IO.Compression.ZipFile]::OpenRead($zip)
        try {
            foreach ($file in $files.Keys) {
                [IO.Compression.ZipFileExtensions]::ExtractToFile(
                    $archive.GetEntry("$name/$file"), (Join-Path $package $file), $false
                )
            }
        } finally {
            $archive.Dispose()
        }
        [IO.File]::Move($zip, (Join-Path $output "$name.zip"))
        [IO.File]::Move("$zip.sha256", (Join-Path $output "$name.zip.sha256"))
    } finally {
        foreach ($temporary in $zip, "$zip.sha256") {
            if (Test-Path -LiteralPath $temporary -PathType Leaf) {
                Remove-Item -LiteralPath $temporary
            }
        }
        [IO.Directory]::Delete($stage)
    }
} finally {
    Pop-Location
}
