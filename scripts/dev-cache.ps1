[CmdletBinding(SupportsShouldProcess)]
param(
    [ValidateSet("Status", "Prune", "Path", "Configure")]
    [string]$Action = "Status",
    [ValidateSet("dev", "package")]
    [string]$Lane = "dev",
    [string]$CacheRoot,
    [ValidateRange(5, 200)]
    [int]$MaxGiB = 40,
    [ValidateRange(0, 199)]
    [int]$TargetGiB = 0,
    [ValidateRange(0, 200)]
    [int]$ReserveGiB = 20,
    [ValidateRange(1, 365)]
    [int]$InactiveDays = 14,
    [ValidateRange(1, 365)]
    [int]$CargoSweepDays = 7,
    [ValidateSet("none", "dev", "package")]
    [string]$ProtectLane = "none",
    [switch]$CargoSweep,
    [switch]$Scheduled,
    [switch]$Apply
)

$ErrorActionPreference = "Stop"
$repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot "..")).TrimEnd('\')
if ([string]::IsNullOrWhiteSpace($CacheRoot)) { $CacheRoot = $env:SGT_DEV_CACHE_ROOT }
if ([string]::IsNullOrWhiteSpace($CacheRoot)) {
    $CacheRoot = Join-Path ([Environment]::GetFolderPath("LocalApplicationData")) "SGT-Development\cache"
}
$root = [IO.Path]::GetFullPath($CacheRoot).TrimEnd('\')
if ($root -eq $repo -or $root.StartsWith("$repo\", [StringComparison]::OrdinalIgnoreCase) -or
    $root.Length -lt 12 -or $repo.StartsWith("$root\", [StringComparison]::OrdinalIgnoreCase)) {
    throw "Development cache must be an explicit directory outside the repository: $root"
}

if ($Action -eq "Path") {
    Write-Output (Join-Path $root "cargo\$Lane")
    exit 0
}
if ($TargetGiB -ge $MaxGiB) { throw "TargetGiB must be below MaxGiB" }
$arguments = @(
    "-B", "-X", "utf8", (Join-Path $PSScriptRoot "maintain_dev_cache.py"), $Action,
    "--cache-root", $root, "--max-gib", $MaxGiB, "--reserve-gib", $ReserveGiB,
    "--age-days", $InactiveDays, "--protect", $ProtectLane, "--cargo-days", $CargoSweepDays
)
if ($TargetGiB) { $arguments += @("--target-gib", $TargetGiB) }
if ($CargoSweep) { $arguments += "--sweep" }
if ($Scheduled) { $arguments += "--scheduled" }
if ($Action -ne "Status" -and ($Apply -or $Action -eq "Configure") -and
    $PSCmdlet.ShouldProcess($root, "$Action managed development cache")) {
    $arguments += "--apply"
}
if (Get-Command py.exe -ErrorAction SilentlyContinue) {
    & py.exe -3 @arguments
} else {
    & python.exe @arguments
}
exit $LASTEXITCODE
