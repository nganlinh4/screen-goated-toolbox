[CmdletBinding()]
param(
    [switch]$SkipFrontendBuild,
    [switch]$ControlTextDiagnostics,
    [switch]$SkipNpmInstall,
    [switch]$AuditFrontendDependencies,
    [switch]$SkipCreationRuntimeBuild,
    [switch]$BuildLocalCreationRuntime,
    [switch]$UseStagingDelivery,
    [switch]$UseProductionState,
    [string]$DevCacheRoot,
    [ValidateRange(5, 200)]
    [int]$DevCacheLimitGiB = 40,
    [switch]$SkipCacheMaintenance,
    [string]$CargoCommand = "run",
    [string[]]$CargoArgs = @(),
    [int]$Tail = 120
)

$ErrorActionPreference = "Stop"

if ($ControlTextDiagnostics -and ($UseProductionState -or $CargoCommand -ne "run")) {
    throw "-ControlTextDiagnostics requires an isolated dev run"
}

$repoRoot = $PSScriptRoot
$eguiDependencySetup = Join-Path $repoRoot "scripts\ensure-egui-dependencies.ps1"
& $eguiDependencySetup
$frontendDependencySetup = Join-Path $repoRoot "scripts\build-frontend-dependencies.ps1"

$cacheScript = Join-Path $repoRoot "scripts\dev-cache.ps1"
$cacheArguments = @{ Action = "Path"; Lane = "dev" }
if (-not [string]::IsNullOrWhiteSpace($DevCacheRoot)) {
    $cacheArguments.CacheRoot = $DevCacheRoot
}
$devCargoTarget = (& $cacheScript @cacheArguments | Select-Object -Last 1)
if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace($devCargoTarget)) {
    throw "Could not resolve the managed SGT development cache"
}
$cacheRootResolved = Split-Path -Parent (Split-Path -Parent $devCargoTarget)
if (-not $SkipCacheMaintenance) {
    & $cacheScript -Action Prune -CacheRoot $cacheRootResolved `
        -MaxGiB $DevCacheLimitGiB -ProtectLane dev -Apply
    if ($LASTEXITCODE -ne 0) {
        throw "SGT development cache maintenance failed"
    }
}
$env:SGT_DEV_CACHE_ROOT = $cacheRootResolved
$env:CARGO_TARGET_DIR = $devCargoTarget
Remove-Item Env:SGT_SCREEN_TRANSLATE_AUTO_EVIDENCE -ErrorAction SilentlyContinue
$logDir = Join-Path $cacheRootResolved "evidence\dev-run-logs"
$stagingRoot = Join-Path $cacheRootResolved "staging\contracts"
Remove-Item Env:SGT_COMPONENT_DELIVERY_CHANNEL -ErrorAction SilentlyContinue
Remove-Item Env:SGT_STAGING_DELIVERY_ROOT -ErrorAction SilentlyContinue

$stamp = Get-Date -Format "yyyyMMdd-HHmmss"
$cargoLog = Join-Path $logDir "cargo-$CargoCommand-$stamp.log"

function Write-Section {
    param([string]$Title)

    Write-Host ""
    Write-Host "===== $Title =====" -ForegroundColor Cyan
}

function Run-Npm {
    param(
        [string]$Dir,
        [string[]]$ArgsList
    )

    Push-Location $Dir
    try {
        & npm.cmd @ArgsList
        if ($LASTEXITCODE -ne 0) {
            throw "npm $($ArgsList -join ' ') failed in $Dir"
        }
    }
    finally {
        Pop-Location
    }
}

# Reports known vulnerabilities. Finding some must not stop the launch.
function Show-NpmAudit {
    param([string]$Dir)

    Push-Location $Dir
    try {
        & npm.cmd audit
    }
    finally {
        Pop-Location
    }
}

function Sync-Frontend {
    param(
        [string]$Name,
        [string]$SourceRelative,
        [string]$TargetRelative,
        [switch]$BuildsDirectlyToTarget
    )

    $source = Join-Path $repoRoot $SourceRelative
    $dist = Join-Path $source "dist"
    $target = Join-Path $repoRoot $TargetRelative

    Write-Section "Building $Name"
    if (-not $SkipNpmInstall) {
        # Never "npm install": it rewrites package-lock.json in the format of the
        # local npm version, which newer versions such as the one in CI may reject.
        & $frontendDependencySetup -Project $source
    }
    if ($AuditFrontendDependencies) {
        Show-NpmAudit $source
    }
    $buildStartedUtc = [DateTime]::UtcNow.AddSeconds(-2)
    Run-Npm $source @("run", "build")

    if ($BuildsDirectlyToTarget) {
        $newestTarget = Get-ChildItem -LiteralPath $target -File -Recurse -ErrorAction SilentlyContinue |
            Sort-Object LastWriteTimeUtc -Descending |
            Select-Object -First 1
        if (-not $newestTarget -or $newestTarget.LastWriteTimeUtc -lt $buildStartedUtc) {
            throw "$Name build did not refresh $target"
        }
        Write-Host "$Name assets built directly into $target" -ForegroundColor Green
        return
    }

    $newestDist = Get-ChildItem -LiteralPath $dist -File -Recurse -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTimeUtc -Descending |
        Select-Object -First 1
    if (-not $newestDist -or $newestDist.LastWriteTimeUtc -lt $buildStartedUtc) {
        throw "$Name build did not refresh $dist; mark direct-to-target builds explicitly"
    }

    if (Test-Path $target) {
        Remove-Item $target -Recurse -Force
    }
    New-Item -ItemType Directory -Path $target -Force | Out-Null
    Copy-Item "$dist\*" -Destination $target -Recurse -Force
    Write-Host "$Name assets copied to $target" -ForegroundColor Green
}

function Test-CreationStagingCurrent {
    $contractPath = Join-Path $stagingRoot "component-delivery\windows\creation-v1.json"
    $distRoot = Join-Path $repoRoot "src\overlay\three_d_generator\dist"
    if (-not (Test-Path -LiteralPath $contractPath -PathType Leaf) -or
        -not (Test-Path -LiteralPath $distRoot -PathType Container)) {
        return $false
    }

    try {
        $contract = Get-Content -LiteralPath $contractPath -Raw | ConvertFrom-Json
        $webFiles = @($contract.windows.files | Where-Object { $_.path -like "web/*" })
        if ($webFiles.Count -eq 0) {
            return $false
        }
        $contractPaths = @($webFiles | ForEach-Object { $_.path.Substring(4) } | Sort-Object)
        $localPaths = @(Get-ChildItem -LiteralPath $distRoot -File -Recurse | ForEach-Object {
            [IO.Path]::GetRelativePath($distRoot, $_.FullName).Replace("\", "/")
        } | Sort-Object)
        if (($contractPaths -join "`n") -ne ($localPaths -join "`n")) {
            return $false
        }
        foreach ($file in $webFiles) {
            $relative = $file.path.Substring(4).Replace("/", [IO.Path]::DirectorySeparatorChar)
            $localPath = Join-Path $distRoot $relative
            $local = Get-Item -LiteralPath $localPath -ErrorAction Stop
            if ($local.Length -ne [long]$file.sizeBytes) {
                return $false
            }
            $hash = (Get-FileHash -LiteralPath $localPath -Algorithm SHA256).Hash.ToLowerInvariant()
            if ($hash -ne [string]$file.sha256) {
                return $false
            }
        }
        return $true
    }
    catch {
        return $false
    }
}

function Sync-CreationStaging {
    if (Test-CreationStagingCurrent) {
        Write-Host "Creation staging already matches the built frontend." -ForegroundColor Green
        return
    }
    Write-Section "Refreshing Creation staging delivery"
    & (Join-Path $repoRoot "scripts\build-component-candidate.ps1") `
        -Component creation -Stage -SkipNpmInstall -SkipCacheMaintenance
    if ($LASTEXITCODE -ne 0) {
        throw "Creation staging refresh failed"
    }
    if (-not (Test-CreationStagingCurrent)) {
        throw "Creation staging does not match the built frontend after refresh"
    }
}

function Build-CreationRuntime {
    if ([string]::IsNullOrWhiteSpace($env:SGT_CREATION_RUNTIME_ROOT)) {
        Write-Host "Creation runtime source is not configured; using managed delivery." -ForegroundColor Yellow
        return
    }
    $runtimeRoot = [IO.Path]::GetFullPath($env:SGT_CREATION_RUNTIME_ROOT)
    $runtimeManifest = Join-Path $runtimeRoot "Cargo.toml"
    if (-not (Test-Path -LiteralPath $runtimeManifest)) {
        Write-Host "Creation runtime source was not found; using managed delivery." -ForegroundColor Yellow
        return
    }

    Write-Section "Building Creation Runtime"
    $runtimeTarget = Join-Path $cacheRootResolved "cargo\creation-runtime-dev"
    Push-Location $runtimeRoot
    try {
        & cargo.exe build --locked --target-dir $runtimeTarget
        if ($LASTEXITCODE -ne 0) {
            throw "Creation runtime debug build failed. Close any running development app and retry."
        }
    }
    finally {
        Pop-Location
    }

    $runtimeExe = Join-Path $runtimeTarget "debug\sgt_creation_runtime.exe"
    if (-not (Test-Path -LiteralPath $runtimeExe -PathType Leaf)) {
        throw "Creation runtime build did not produce $runtimeExe"
    }

    $sourceFiles = @(
        Get-ChildItem -LiteralPath (Join-Path $runtimeRoot "src") -File -Recurse
        Get-Item -LiteralPath $runtimeManifest
        Get-Item -LiteralPath (Join-Path $runtimeRoot "Cargo.lock")
    )
    $newestSource = $sourceFiles | Sort-Object LastWriteTimeUtc -Descending | Select-Object -First 1
    $runtimeFile = Get-Item -LiteralPath $runtimeExe
    if ($runtimeFile.LastWriteTimeUtc -lt $newestSource.LastWriteTimeUtc) {
        throw "Creation runtime executable is older than $($newestSource.FullName)"
    }

    Write-Host "Creation runtime is current: $runtimeExe" -ForegroundColor Green
}

function Quote-CmdArg {
    param([string]$Value)

    if ($Value -match '^[A-Za-z0-9_./:=+-]+$') {
        return $Value
    }
    return '"' + ($Value -replace '"', '\"') + '"'
}

$previousControlText = $env:SGT_CONTROL_TEXT_DIAGNOSTICS
$previousStateRoot = $env:SGT_RUNTIME_STATE_ROOT
$previousHotkeys = $env:SGT_ENABLE_ISOLATED_HOTKEYS
Push-Location $repoRoot
try {
    if ($BuildLocalCreationRuntime -and $SkipCreationRuntimeBuild) {
        throw "Use only one of -BuildLocalCreationRuntime or -SkipCreationRuntimeBuild"
    }
    if ($BuildLocalCreationRuntime) {
        Build-CreationRuntime
    }

    if (-not $SkipFrontendBuild) {
        Sync-Frontend "PromptDJ" "promptdj-midi" "src\overlay\prompt_dj\dist"
        Sync-Frontend "Translation Gummy" "translation-gummy-ui" "src\overlay\translation_gummy\dist"
        Sync-Frontend "Screen Record" "screen-record" "src\overlay\screen_record\dist"
        Sync-Frontend "3D Generator" "3d-generator-ui" "src\overlay\three_d_generator\dist" -BuildsDirectlyToTarget
        Sync-Frontend "Image to SVG" "image-to-svg-ui" "src\overlay\image_to_svg\dist" -BuildsDirectlyToTarget
        Sync-Frontend "TTS Playground" "tts-playground-ui" "src\overlay\tts_playground\dist"
    }

    $managedProfile = $false
    if ($UseStagingDelivery) {
        Sync-CreationStaging
        $env:SGT_COMPONENT_DELIVERY_CHANNEL = "staging"
        $env:SGT_STAGING_DELIVERY_ROOT = $stagingRoot
        $env:SGT_RUNTIME_STATE_ROOT = Join-Path $cacheRootResolved "runtime\staging"
        $managedProfile = $true
    }
    elseif (-not $UseProductionState) {
        $sha = [System.Security.Cryptography.SHA256]::Create()
        try {
            $repoBytes = [System.Text.Encoding]::UTF8.GetBytes($repoRoot.ToLowerInvariant())
            $repoHash = ([System.BitConverter]::ToString($sha.ComputeHash($repoBytes)) -replace "-", "").Substring(0, 12).ToLowerInvariant()
        }
        finally {
            $sha.Dispose()
        }
        # Older launches left the checkout root in the calling PowerShell session.
        $checkoutRoot = Join-Path $cacheRootResolved "runtime\dev-$repoHash"
        if ([string]::IsNullOrWhiteSpace($previousStateRoot)) {
            $env:SGT_RUNTIME_STATE_ROOT = $checkoutRoot
        }
        $managedProfile = $env:SGT_RUNTIME_STATE_ROOT -eq $checkoutRoot
    }

    New-Item -ItemType Directory -Path $logDir -Force | Out-Null
    $cargoInvocation = @($CargoCommand) + $CargoArgs

    Write-Section "Running cargo $($cargoInvocation -join ' ')"
    Write-Host "Managed Cargo target: $devCargoTarget" -ForegroundColor DarkGray
    if ($UseStagingDelivery) {
        Write-Host "Component delivery: isolated staging channel" -ForegroundColor Magenta
    }
    if (-not [string]::IsNullOrWhiteSpace($env:SGT_RUNTIME_STATE_ROOT)) {
        Write-Host "Isolated runtime state: $($env:SGT_RUNTIME_STATE_ROOT)" -ForegroundColor DarkGray
    }
    Write-Host "Cargo output log: $cargoLog" -ForegroundColor Yellow
    Write-Host ""

    # Only opt the interactive app into global shortcuts. UI smoke modes
    # independently suppress the listener in app_entry.
    if ($managedProfile -and $CargoCommand -eq "run" -and -not $env:CI -and
        [string]::IsNullOrWhiteSpace($previousHotkeys)) {
        $env:SGT_ENABLE_ISOLATED_HOTKEYS = "1"
    }
    Remove-Item Env:SGT_CONTROL_TEXT_DIAGNOSTICS -ErrorAction SilentlyContinue
    if ($ControlTextDiagnostics) {
        Write-Warning "Computer Control will save typed requests, speech transcripts and model replies to this profile's session.log. Keep sensitive information out of this run."
        $env:SGT_CONTROL_TEXT_DIAGNOSTICS = "1"
    }
    if ($env:SGT_RUNTIME_STATE_ROOT) {
        $sessionLog = Join-Path $env:SGT_RUNTIME_STATE_ROOT "local-app-data\screen-goated-toolbox\logs\session.log"
        Write-Host "Session log: $sessionLog" -ForegroundColor Yellow
    }
    $cargoCmdLine = ((@("cargo.exe") + $cargoInvocation) | ForEach-Object { Quote-CmdArg $_ }) -join " "
    & cmd.exe /d /s /c "$cargoCmdLine 2>&1" | Tee-Object -FilePath $cargoLog
    $cargoExitCode = $LASTEXITCODE
}
finally {
    $env:SGT_CONTROL_TEXT_DIAGNOSTICS = $previousControlText
    $env:SGT_ENABLE_ISOLATED_HOTKEYS = $previousHotkeys
    $env:SGT_RUNTIME_STATE_ROOT = $previousStateRoot
    Pop-Location
}

Write-Host ""
Write-Host "===== Cargo output saved =====" -ForegroundColor Yellow
Write-Host $cargoLog

if (Test-Path $cargoLog) {
    Write-Host ""
    Write-Host "===== Last $Tail cargo log lines =====" -ForegroundColor Yellow
    Get-Content $cargoLog -Tail $Tail
}

if ($cargoExitCode -ne 0) {
    Write-Host ""
    Write-Host "cargo exited with code $cargoExitCode" -ForegroundColor Red
    exit $cargoExitCode
}

exit 0
