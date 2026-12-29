<#
.SYNOPSIS
    Applies the shared cache policy. Use -WhatIf for a read-only projection.
#>
[CmdletBinding(SupportsShouldProcess)]
param(
    [ValidateRange(1, 365)] [int]$MaxAgeDays = 14,
    [ValidateRange(1, 365)] [int]$CargoSweepDays = 7,
    [ValidateRange(5, 200)] [int]$MaxGiB = 40,
    [ValidateRange(0, 199)] [int]$TargetGiB = 0,
    [ValidateRange(0, 200)] [int]$ReserveGiB = 20,
    [switch]$SkipCargoSweep,
    [switch]$Scheduled
)

$ErrorActionPreference = "Stop"
$options = @{
    Action = "Prune"
    InactiveDays = $MaxAgeDays
    CargoSweepDays = $CargoSweepDays
    CargoSweep = -not $SkipCargoSweep
    MaxGiB = $MaxGiB
    TargetGiB = $TargetGiB
    ReserveGiB = $ReserveGiB
    Scheduled = $Scheduled
    Apply = $PSCmdlet.ShouldProcess("SGT development build outputs", "Prune")
}
& (Join-Path $PSScriptRoot "dev-cache.ps1") @options
exit $LASTEXITCODE
