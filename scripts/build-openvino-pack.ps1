# Builds the OpenVINO package for the processor, delivered by openvino-v1.json.
param(
    [string]$OutputDir
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$output = if ([string]::IsNullOrWhiteSpace($OutputDir)) {
    Join-Path $repo 'local-runtime-bundles\sgt_openvino'
} else {
    [IO.Path]::GetFullPath($OutputDir)
}
$sources = Join-Path $output 'sources'
New-Item -ItemType Directory -Force -Path $sources | Out-Null
$wheel = Join-Path $sources 'openvino-2026.5.1-23908-cp312-cp312-win_amd64.whl'
if (-not (Test-Path -LiteralPath $wheel -PathType Leaf)) {
    Invoke-WebRequest -OutFile $wheel `
        -Uri 'https://files.pythonhosted.org/packages/ae/4f/8f8da7581d2e96dff8f372cc5fc452799a407789e7a0922abf4e702a2896/openvino-2026.5.1-23908-cp312-cp312-win_amd64.whl'
}

# The packager verifies the size and digest of the source package.
& py -3 (Join-Path $PSScriptRoot 'package_openvino.py') --wheel $wheel --output-dir $output
if ($LASTEXITCODE -ne 0) {
    throw "OpenVINO packaging failed with exit code $LASTEXITCODE."
}
