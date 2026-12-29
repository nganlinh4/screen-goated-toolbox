# Entry point for the existing Windows "Cargo Sweep - screen-goated-toolbox" task.
[CmdletBinding(SupportsShouldProcess)]
param(
    [ValidateRange(1, 1800)] [int]$RetrySeconds = 180,
    [ValidateRange(0, 15)] [int]$MaxRetries = 14
)

$ErrorActionPreference = "Stop"
$project = Split-Path -Parent $PSScriptRoot
$script = Join-Path $project "scripts\clean-dev-cache.ps1"
$directory = Join-Path $env:LOCALAPPDATA "SGT-Development\cache\logs"
$log = Join-Path $directory "weekly-clean.log"
if (-not $PSCmdlet.ShouldProcess($project, "Run scheduled cache maintenance")) {
    & $script -WhatIf
    exit $LASTEXITCODE
}

foreach ($folder in @("SGT-Development", "SGT-Development\cache", "SGT-Development\cache\logs")) {
    $path = Join-Path $env:LOCALAPPDATA $folder
    if (-not (Test-Path -LiteralPath $path)) {
        New-Item -ItemType Directory -Path $path -ErrorAction Stop | Out-Null
    }
    if ((Get-Item -LiteralPath $path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw "Refusing redirected log directory: $path"
    }
}
if (Test-Path -LiteralPath $log) {
    $item = Get-Item -LiteralPath $log -Force
    if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint -or $item.LinkType) {
        throw "Refusing linked log file: $log"
    }
    if ($item.Length -gt 1MB) {
        $archive = Join-Path $directory "weekly-$(Get-Date -Format 'yyyyMMdd-HHmmss').log"
        Move-Item -LiteralPath $log -Destination $archive
    }
}

function Write-MaintenanceLog([string]$Message) {
    "$(Get-Date -Format 'yyyy-MM-dd HH:mm:ss')  $Message" | Add-Content -LiteralPath $log -Encoding UTF8
    Write-Output $Message
}

# The existing task has a one-hour execution limit. Retry contention within
# this run and leave enough time to complete a final pass.
$deadline = [DateTime]::UtcNow.AddMinutes(45)
$attempt = 0
try {
    do {
        & $script -Scheduled | ForEach-Object { Write-MaintenanceLog $_ }
        $status = $LASTEXITCODE
        if ($status -ne 75) { break }
        if (++$attempt -gt $MaxRetries -or [DateTime]::UtcNow.AddSeconds($RetrySeconds) -gt $deadline) { break }
        Write-MaintenanceLog "Build files busy. Retrying in $RetrySeconds seconds."
        Start-Sleep -Seconds $RetrySeconds
    } while ($true)
    if ($status -ne 0) { Write-MaintenanceLog "Maintenance incomplete (exit $status)." }
    exit $status
} catch {
    Write-MaintenanceLog "Maintenance failed: $($_.Exception.Message)"
    exit 1
}
