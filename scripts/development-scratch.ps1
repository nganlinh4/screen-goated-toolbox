# Shared parent for ephemeral development jobs and opt-in evidence.
[CmdletBinding()]
param([ValidateSet("Jobs", "Evidence")][string]$Kind = "Jobs")

$ErrorActionPreference = "Stop"
$root = $env:SGT_DEV_CACHE_ROOT
if ([string]::IsNullOrWhiteSpace($root)) {
    $root = Join-Path ([Environment]::GetFolderPath("LocalApplicationData")) "SGT-Development\cache"
}
if (-not [IO.Path]::IsPathRooted($root)) { throw "Development cache must be an absolute path." }
$path = [IO.Path]::GetFullPath($root)
$segments = if ($Kind -eq "Jobs") { @("packages", "jobs", "cli") } else { @("evidence") }
foreach ($part in @("") + $segments) {
    if ($part) { $path = Join-Path $path $part }
    $item = [IO.Directory]::CreateDirectory($path)
    if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw "Development scratch is redirected: $path"
    }
}
Write-Output $path
