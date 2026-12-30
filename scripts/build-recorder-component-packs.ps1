param(
    [switch]$RequireDelivery,
    [string]$OutputDir,
    [string]$CargoTargetDir
)

$ErrorActionPreference = "Stop"
$repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot ".."))
$frontend = Join-Path $repo "screen-record"
$workerManifest = Join-Path $repo "native\recorder_worker\Cargo.toml"
$managedCacheRoot = if ([string]::IsNullOrWhiteSpace($env:SGT_DEV_CACHE_ROOT)) {
    Join-Path ([Environment]::GetFolderPath([Environment+SpecialFolder]::LocalApplicationData)) "SGT-Development\cache"
} else {
    [IO.Path]::GetFullPath($env:SGT_DEV_CACHE_ROOT)
}
$workerTarget = if ([string]::IsNullOrWhiteSpace($CargoTargetDir)) {
    Join-Path $managedCacheRoot "cargo\package"
} else {
    [IO.Path]::GetFullPath($CargoTargetDir)
}
$workerExe = Join-Path $workerTarget "x86_64-pc-windows-msvc\release\sgt-recorder-worker.exe"
$output = if ([string]::IsNullOrWhiteSpace($OutputDir)) {
    Join-Path $managedCacheRoot "packages\jobs\recorder"
} else {
    [IO.Path]::GetFullPath($OutputDir)
}
$separator = [char]0x1f
. (Join-Path $PSScriptRoot "windows-build-paths.ps1")
$pathMaps = @(Get-SgtBuildSourceMaps -RepoRoot $repo -ManifestPath $workerManifest)
$buildFlags = @(
    "-C",
    "target-feature=+crt-static",
    "-C",
    "link-arg=/Brepro"
    $pathMaps | ForEach-Object { "--remap-path-prefix=$($_.Source)=$($_.Destination)" }
)
$previousFlags = [Environment]::GetEnvironmentVariable(
    "CARGO_ENCODED_RUSTFLAGS",
    [EnvironmentVariableTarget]::Process
)
$previousSourceDate = $env:SOURCE_DATE_EPOCH
if (-not [string]::IsNullOrEmpty($previousFlags)) {
    $buildFlags += $previousFlags.Split($separator)
}

& (Join-Path $PSScriptRoot "build-frontend-dependencies.ps1") -Project $frontend
Push-Location $frontend
try {
    npm run build
    if ($LASTEXITCODE -ne 0) {
        throw "Screen Recorder frontend build failed"
    }
}
finally {
    Pop-Location
}

Push-Location $repo
try {
    $env:CARGO_ENCODED_RUSTFLAGS = $buildFlags -join $separator
    $env:SOURCE_DATE_EPOCH = "1704067200"
    cargo build `
        --manifest-path $workerManifest `
        --release `
        --target x86_64-pc-windows-msvc `
        --target-dir $workerTarget `
        --locked
    if ($LASTEXITCODE -ne 0) {
        throw "Screen Recorder worker build failed"
    }
    Assert-ReleaseBinaryPrivacy -BinaryPath $workerExe -PrivatePrefixes $pathMaps.Source

    $arguments = @(
        (Join-Path $repo "scripts\package_recorder_components.py"),
        "--worker-exe", $workerExe,
        "--output-dir", $output
    )
    if ($RequireDelivery) {
        $arguments += "--require-delivery"
    }
    & py -3 @arguments
    if ($LASTEXITCODE -ne 0) {
        throw "Screen Recorder package build failed"
    }
}
finally {
    if ($null -eq $previousFlags) {
        Remove-Item Env:CARGO_ENCODED_RUSTFLAGS -ErrorAction SilentlyContinue
    }
    else {
        $env:CARGO_ENCODED_RUSTFLAGS = $previousFlags
    }
    $env:SOURCE_DATE_EPOCH = $previousSourceDate
    Pop-Location
}
