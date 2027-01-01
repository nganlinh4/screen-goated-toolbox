# Prepare and verify the patched crates under libs/. Never discards a hand edit.
param([switch]$ValidateOnly)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot
$contracts = & (Join-Path $PSScriptRoot "patched-crate-contract.ps1")
$stampName = ".sgt-patched-crate"

function Get-Sha256 {
    param([Parameter(Mandatory = $true)][AllowEmptyCollection()][byte[]]$Bytes)

    $hasher = [Security.Cryptography.SHA256]::Create()
    try { [BitConverter]::ToString($hasher.ComputeHash($Bytes)).Replace("-", "").ToLowerInvariant() }
    finally { $hasher.Dispose() }
}

function Get-TreeSha256 {
    param([Parameter(Mandatory = $true)][string]$Directory)

    $root = [IO.Path]::GetFullPath($Directory).TrimEnd('\') + '\'
    $records = [Collections.Generic.List[string]]::new()
    foreach ($file in Get-ChildItem -LiteralPath $Directory -Recurse -File -Force) {
        if ($file.Name -eq $stampName) { continue }
        $relative = $file.FullName.Substring($root.Length).Replace('\', '/')
        $records.Add("$relative`0$(Get-Sha256 ([IO.File]::ReadAllBytes($file.FullName)))`n")
    }
    $records.Sort([StringComparer]::Ordinal)
    Get-Sha256 ([Text.Encoding]::UTF8.GetBytes(($records -join "")))
}

function Get-Stamp {
    param($Contract)
    $patch = [IO.File]::ReadAllBytes((Join-Path $repoRoot $Contract.Patch))
    "$($Contract.Name) $($Contract.Version) $(Get-Sha256 $patch)"
}

function Install-PatchedCrate {
    param($Contract, [string]$Destination)

    $scratchRoot = & (Join-Path $PSScriptRoot "development-scratch.ps1")
    $work = Join-Path $scratchRoot "sgt-$($Contract.Name)-$([guid]::NewGuid().ToString('N'))"
    New-Item -ItemType Directory -Path $work | Out-Null
    try {
        $package = "$($Contract.Name)-$($Contract.Version)"
        $archive = Join-Path $work "$package.crate"
        Invoke-WebRequest -UseBasicParsing -OutFile $archive `
            -Uri "https://static.crates.io/crates/$($Contract.Name)/$package.crate"
        $archiveSha256 = Get-Sha256 ([IO.File]::ReadAllBytes($archive))
        if ($Contract.ArchiveSha256 -eq "PENDING") {
            Write-Host "$package archive SHA-256: $archiveSha256"
        }
        elseif ($archiveSha256 -ne $Contract.ArchiveSha256) {
            throw "$package archive hash mismatch: expected $($Contract.ArchiveSha256), got $archiveSha256"
        }
        & tar.exe -xf $archive -C $work
        if ($LASTEXITCODE -ne 0) { throw "Failed to extract $package." }
        $source = Join-Path $work $package
        # Some crates ship CRLF files. The user's Git settings must not change the result.
        & git -C $source -c core.autocrlf=false apply --unsafe-paths --ignore-whitespace `
            --whitespace=nowarn (Join-Path $repoRoot $Contract.Patch)
        if ($LASTEXITCODE -ne 0) { throw "Failed to apply $($Contract.Patch)." }
        [IO.File]::WriteAllText((Join-Path $source $stampName),
            "$(Get-Stamp $Contract)`n$(Get-TreeSha256 $source)`n")

        New-Item -ItemType Directory -Path (Split-Path -Parent $Destination) -Force | Out-Null
        if (Test-Path -LiteralPath $Destination) { Remove-Item -LiteralPath $Destination -Recurse -Force }
        Move-Item -LiteralPath $source -Destination $Destination
    }
    finally {
        Remove-Item -LiteralPath $work -Recurse -Force
    }
}

foreach ($contract in $contracts) {
    $directory = Join-Path $repoRoot "libs/$($contract.Name)"
    $stampPath = Join-Path $directory $stampName
    $stamp = @()
    if (Test-Path -LiteralPath $stampPath) { $stamp = @(Get-Content -LiteralPath $stampPath) }
    $tree = if ($stamp.Count -eq 2) { Get-TreeSha256 $directory }

    if (-not $ValidateOnly) {
        $populated = (Test-Path -LiteralPath $directory) -and
            @(Get-ChildItem -LiteralPath $directory -Force).Count -ne 0
        # Only a tree that still matches what this script produced may be replaced.
        if ($populated -and $tree -ne $stamp[1]) {
            throw "libs/$($contract.Name) was edited by hand or made by an older setup. Move your changes into $($contract.Patch), move the folder aside, then rerun scripts/patched-crates.ps1"
        }
        if (-not $populated -or $stamp[0] -ne (Get-Stamp $contract)) {
            Write-Host "Preparing $($contract.Name) $($contract.Version)..."
            Install-PatchedCrate $contract $directory
            $tree = Get-TreeSha256 $directory
        }
    }
    if ($null -eq $tree) {
        throw "libs/$($contract.Name) is missing. Run scripts/patched-crates.ps1"
    }
    if ($contract.PatchedTreeSha256 -eq "PENDING") {
        Write-Host "$($contract.Name) patched tree SHA-256: $tree"
    }
    elseif ($tree -ne $contract.PatchedTreeSha256) {
        throw "libs/$($contract.Name) does not match its tracked patch: expected $($contract.PatchedTreeSha256), got $tree"
    }
}
Write-Host "Patched crates match their tracked patches."
