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
    $runtime = if ($env:RDF_PDFIUM_DIR) { $env:RDF_PDFIUM_DIR } else { '.rdf-runtime' }
    python scripts/check_toolchain.py
    if ($LASTEXITCODE -ne 0) { throw 'Check the Rust toolchain pin' }
    $sysroot = rustc --print sysroot
    if ($LASTEXITCODE -ne 0) { throw 'Could not locate Rust' }
    cargo build --release --locked --target x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw "RDF build failed ($LASTEXITCODE)" }
    $name = "RDF-$Tag-windows-x64"
    $package = Join-Path $OutputDirectory $name
    New-Item -ItemType Directory -Force -Path $package | Out-Null
    $files = [ordered]@{
        'RDF.exe' = 'target/x86_64-pc-windows-msvc/release/rdf.exe'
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
        Copy-Item -LiteralPath $files[$file] -Destination (Join-Path $package $file)
    }
    # Use Explorer-compatible Deflate. Only include the known files,
    # even if a local output folder already contains other files.
    $zip = Join-Path (Resolve-Path -LiteralPath $OutputDirectory).Path "$name.zip"
    $stream = [System.IO.File]::Open($zip, [System.IO.FileMode]::Create)
    try {
        $archive = [System.IO.Compression.ZipArchive]::new($stream, [System.IO.Compression.ZipArchiveMode]::Create)
        try {
            foreach ($file in $files.Keys) {
                $source = (Resolve-Path -LiteralPath (Join-Path $package $file)).Path
                [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
                    $archive, $source, "$name/$file", [System.IO.Compression.CompressionLevel]::SmallestSize
                ) | Out-Null
            }
        } finally {
            $archive.Dispose()
        }
    } finally {
        $stream.Dispose()
    }
    python scripts/check_licenses.py --zip $zip
    if ($LASTEXITCODE -ne 0) { throw 'Package license verification failed' }
    $hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $name.zip" | Set-Content -LiteralPath "$zip.sha256" -Encoding ascii
} finally {
    Pop-Location
}
