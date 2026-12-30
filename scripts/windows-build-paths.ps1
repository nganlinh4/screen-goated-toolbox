# rustc uses the last matching prefix. Map children after their parents so
# workspaces and Cargo caches nested under the profile get stable short names.
function Get-SgtBuildSourceMaps {
    param(
        [Parameter(Mandatory = $true)][string]$RepoRoot,
        [Parameter(Mandatory = $true)][string]$ManifestPath
    )
    $profileRoot = [Environment]::GetFolderPath([Environment+SpecialFolder]::UserProfile)
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME ".cargo" }
    $cargoHome = [IO.Path]::GetFullPath($cargoHome).TrimEnd('\')
    $repo = [IO.Path]::GetFullPath($RepoRoot).TrimEnd('\')
    $maps = @(
        if (-not [string]::IsNullOrWhiteSpace($profileRoot)) {
            [pscustomobject]@{ Source = $profileRoot.TrimEnd('\'); Destination = "/build-user" }
        }
        [pscustomobject]@{ Source = $cargoHome; Destination = "/cargo" }
        [pscustomobject]@{ Source = $repo; Destination = "/sgt" }
    )

    # Resolve the locked graph first. Enumerating the cache would give cold
    # and warm builds different mappings and include unrelated registries.
    $metadata = & cargo metadata --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc --manifest-path $ManifestPath
    if ($LASTEXITCODE -ne 0) { throw "Unable to resolve build source paths." }
    $registry = Join-Path $cargoHome "registry\src"
    $roots = @(
        ($metadata | ConvertFrom-Json).packages | ForEach-Object {
            if ($_.source -match '^(registry|sparse)\+') {
                $root = [IO.Path]::GetDirectoryName([IO.Path]::GetDirectoryName($_.manifest_path))
                if ([IO.Path]::GetDirectoryName($root) -eq $registry) { $root }
            }
        } | Sort-Object -Unique
    )
    for ($i = 0; $i -lt $roots.Count; $i++) {
        $maps += [pscustomobject]@{ Source = $roots[$i]; Destination = "/crates/$i" }
    }
    $maps | Sort-Object { $_.Source.Length }
}

function Assert-ReleaseBinaryPrivacy {
    param(
        [Parameter(Mandatory = $true)][string]$BinaryPath,
        [Parameter(Mandatory = $true)][string[]]$PrivatePrefixes
    )
    # Map bytes one-to-one so path searches work across arbitrary binary
    # sections and do not depend on UTF-16 alignment.
    $bytes = [Text.Encoding]::GetEncoding(28591)
    $binaryText = $bytes.GetString([IO.File]::ReadAllBytes($BinaryPath))
    foreach ($prefix in $PrivatePrefixes) {
        foreach ($candidate in @($prefix, $prefix.Replace('\', '/'))) {
            foreach ($encoding in @([Text.Encoding]::UTF8, [Text.Encoding]::Unicode)) {
                $pattern = $bytes.GetString($encoding.GetBytes($candidate))
                if ($binaryText.IndexOf($pattern, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
                    throw "Release artifact contains a private build path. Rebuild the affected dependency."
                }
            }
        }
    }
}
