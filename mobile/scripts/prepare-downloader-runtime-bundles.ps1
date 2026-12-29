param(
    [string]$PythonArchive,
    [string]$FfmpegArchive,
    [string]$OutputDirectory
)

$ErrorActionPreference = "Stop"
$mobileRoot = Split-Path -Parent $PSScriptRoot
$manifestPath = Join-Path $mobileRoot "androidApp\delivery\downloader-runtime.json"
$manifest = Get-Content -Raw -LiteralPath $manifestPath | ConvertFrom-Json
$release = "https://github.com/nganlinh4/screen-goated-toolbox/releases/download/sgt-runtime-bundles"
Add-Type -AssemblyName System.IO.Compression.FileSystem

function Resolve-InputPath([string]$Path) {
    if ([System.IO.Path]::IsPathRooted($Path)) {
        return [System.IO.Path]::GetFullPath($Path)
    }
    return [System.IO.Path]::GetFullPath((Join-Path $mobileRoot $Path))
}

function Copy-VerifiedArtifact([string]$Role, [string]$SourcePath, [string]$DestinationRoot) {
    $matching = @($manifest.artifacts | Where-Object { $_.role -eq $Role })
    if ($matching.Count -ne 1) { throw "Expected a single $Role artifact" }
    $contract = $matching[0]
    if ($contract.asset -cnotmatch '^sgt-downloader-[a-z0-9.-]+-[0-9a-f]{16}\.zip$' -or
        $contract.downloadUrl -cne "$release/$($contract.asset)" -or
        $contract.sha256 -cnotmatch '^[0-9a-f]{64}$' -or
        -not $contract.asset.EndsWith("-$($contract.sha256.Substring(0, 16)).zip")) {
        throw "Invalid immutable $Role artifact"
    }
    $destination = Join-Path $DestinationRoot $contract.asset
    $temp = Join-Path $DestinationRoot ([IO.Path]::GetRandomFileName())
    try {
        if ($SourcePath) {
            Copy-Item -LiteralPath (Resolve-InputPath $SourcePath) -Destination $temp
        } else {
            Invoke-WebRequest -UseBasicParsing -Uri $contract.downloadUrl -OutFile $temp -TimeoutSec 180
        }
        if ((Get-Item -LiteralPath $temp).Length -ne [long]$contract.sizeBytes -or
            (Get-FileHash -LiteralPath $temp -Algorithm SHA256).Hash -ne $contract.sha256) {
            throw "$Role archive identity mismatch"
        }
        $zip = [IO.Compression.ZipFile]::OpenRead($temp)
        try {
            if ($zip.Entries.Count -ne $contract.entryCount -or
                ($zip.Entries | Measure-Object Length -Sum).Sum -ne $contract.uncompressedBytes) {
                throw "$Role archive inventory mismatch"
            }
            foreach ($path in $contract.requiredPaths) {
                if (-not $zip.GetEntry($path)) { throw "$Role archive lacks $path" }
            }
        } finally {
            $zip.Dispose()
        }
        [IO.File]::Move($temp, $destination)
    } finally {
        if (Test-Path -LiteralPath $temp -PathType Leaf) { Remove-Item -LiteralPath $temp }
    }
    Write-Output $destination
}

$resolvedOutput = if ($OutputDirectory) {
    Resolve-InputPath $OutputDirectory
} else {
    $cache = $env:SGT_DEV_CACHE_ROOT
    if (-not $cache) { $cache = Join-Path $env:LOCALAPPDATA "SGT-Development\cache" }
    Join-Path $cache "packages\jobs\android-downloader\$(Get-Date -Format 'yyyyMMdd-HHmmss-fff')"
}
New-Item -ItemType Directory -Force -Path $resolvedOutput | Out-Null
if (Get-ChildItem -LiteralPath $resolvedOutput -Force) { throw "Use an empty output directory" }
Copy-VerifiedArtifact "python" $PythonArchive $resolvedOutput
Copy-VerifiedArtifact "ffmpeg" $FfmpegArchive $resolvedOutput
Copy-Item -LiteralPath $manifestPath -Destination (Join-Path $resolvedOutput "delivery.json")

Write-Output "Prepared immutable downloader artifacts in $resolvedOutput"
