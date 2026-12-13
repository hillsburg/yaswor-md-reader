#requires -Version 7.4
param([Parameter(Mandatory)][string]$Tag)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Push-Location (Split-Path $PSScriptRoot)
try {
    $metadata = cargo metadata --locked --format-version 1 | ConvertFrom-Json
    $app = $metadata.packages | Where-Object id -eq $metadata.resolve.root
    if ($Tag -cnotmatch '^v[0-9]+\.[0-9]+\.[0-9]+$' -or $Tag -cne "v$($app.version)") {
        throw "Expected tag v$($app.version), got $Tag"
    }
    cargo test --locked
    cargo test --release --locked stability -- --ignored --test-threads=1
    cargo build --release --locked
    $build = $metadata.target_directory
    if ($env:CARGO_BUILD_TARGET) { $build = Join-Path $build $env:CARGO_BUILD_TARGET }
    $exe = Get-Item (Join-Path $build 'release/yaswor-md-reader.exe')
    if ($exe.VersionInfo.ProductVersion -ne $app.version -or
        $exe.VersionInfo.FileVersion -ne "$($app.version).0") {
        throw 'Windows version resource does not match Cargo.toml'
    }
    $bytes = [IO.File]::ReadAllBytes($exe.FullName)
    $pe = [BitConverter]::ToInt32($bytes, 60)
    if ([BitConverter]::ToUInt16($bytes, $pe + 4) -ne 0x8664) {
        throw 'Expected an x64 executable'
    }

    $out = Join-Path $metadata.target_directory "dist/$Tag"
    New-Item -ItemType Directory -Force $out | Out-Null
    $name = "yaswor-md-reader-$Tag-windows-x64.exe"
    Copy-Item $exe.FullName (Join-Path $out $name)
    $notes = "releases/$Tag.md"
    if (Test-Path -LiteralPath $notes) {
        Copy-Item -LiteralPath $notes -Destination (Join-Path $out 'RELEASE.md')
    }
    $notices = foreach ($pkg in ($metadata.packages | Sort-Object name,version)) {
        $files = Get-ChildItem (Split-Path $pkg.manifest_path) -File |
            Where-Object Name -Match '^LICENSE(-MIT|-WHATWG|-UNICODE)?$'
        if (!$files) { throw "Review license for $($pkg.name)" }
        "=== $($pkg.name) $($pkg.version) ==="
        foreach ($file in $files) { Get-Content -LiteralPath $file.FullName -Raw -Encoding utf8 }
    }
    $notices | Set-Content (Join-Path $out 'LICENSES.txt') -Encoding utf8NoBOM
    $sums = foreach ($file in $name,'LICENSES.txt') {
        $hash = Get-FileHash (Join-Path $out $file) -Algorithm SHA256
        "$($hash.Hash.ToLowerInvariant())  $file"
    }
    # Linux 发布任务通过 sha256sum --check 读取，统一使用 LF。
    [IO.File]::WriteAllText((Join-Path $out 'SHA256SUMS.txt'), ($sums -join "`n") + "`n")
    Write-Host "Release files in $out"
}
finally { Pop-Location }
