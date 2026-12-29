[CmdletBinding()]
param(
    [switch]$SkipNpmInstall,
    [ValidateSet("prompt-dj-web", "tts-playground-web", "translation-gummy-web", "image-to-svg-web", IgnoreCase = $false)]
    [string[]]$Select = @(),
    [string]$OutputDir
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot
if ($Select.Count -ne @($Select | Select-Object -Unique).Count) {
    throw "Duplicate web asset selection"
}

function Build-Frontend {
    param(
        [Parameter(Mandatory = $true)][string]$Id,
        [Parameter(Mandatory = $true)][string]$Name,
        [Parameter(Mandatory = $true)][string]$Project,
        [string]$Target
    )

    if ($Select.Count -and $Id -cnotin $Select) { return }
    $projectRoot = Join-Path $repoRoot $Project
    if (-not $SkipNpmInstall) {
        & (Join-Path $PSScriptRoot "build-frontend-dependencies.ps1") -Project $projectRoot
    }
    Push-Location $projectRoot
    try {
        & npm.cmd run build
        if ($LASTEXITCODE -ne 0) {
            throw "$Name build failed"
        }
    }
    finally {
        Pop-Location
    }

    if ([string]::IsNullOrEmpty($Target)) {
        return
    }
    $sourceRoot = Join-Path $projectRoot "dist"
    $targetRoot = Join-Path $repoRoot $Target
    New-Item -ItemType Directory -Path (Join-Path $targetRoot "assets") -Force | Out-Null
    foreach ($relative in @("index.html", "assets\index.css", "assets\index.js")) {
        $source = Join-Path $sourceRoot $relative
        if (-not (Test-Path -LiteralPath $source -PathType Leaf)) {
            throw "$Name build is missing $relative"
        }
        Copy-Item -LiteralPath $source -Destination (Join-Path $targetRoot $relative) -Force
    }
}

Push-Location $repoRoot
try {
    Build-Frontend -Id "prompt-dj-web" -Name "PromptDJ" -Project "promptdj-midi" -Target "src\overlay\prompt_dj\dist"
    Build-Frontend -Id "tts-playground-web" -Name "TTS Playground" -Project "tts-playground-ui" -Target "src\overlay\tts_playground\dist"
    Build-Frontend -Id "translation-gummy-web" -Name "Translation Gummy" -Project "translation-gummy-ui" -Target "src\overlay\translation_gummy\dist"
    # Vite writes this frontend directly to src/overlay/image_to_svg/dist.
    Build-Frontend -Id "image-to-svg-web" -Name "Image to SVG" -Project "image-to-svg-ui"
    $packageArguments = @((Join-Path $PSScriptRoot "package_web_assets.py"))
    foreach ($id in $Select) { $packageArguments += @("--select", $id) }
    if (-not [string]::IsNullOrWhiteSpace($OutputDir)) {
        $packageArguments += @("--output-dir", [IO.Path]::GetFullPath($OutputDir))
    }
    & py -3 @packageArguments
    if ($LASTEXITCODE -ne 0) {
        throw "web asset packaging failed"
    }
}
finally {
    Pop-Location
}
