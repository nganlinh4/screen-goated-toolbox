# What every program finds in the open shell: the native functions of the app,
# and a loop that runs one program after another in the same place, so that
# variables and functions stay. $SgtIn and $SgtOut lead to the app.

[Console]::OutputEncoding = $OutputEncoding = New-Object Text.UTF8Encoding($false)
$ProgressPreference = 'SilentlyContinue'
$PSDefaultParameterValues = @{
    'Out-File:Encoding' = 'utf8'; 'Set-Content:Encoding' = 'utf8'; 'Add-Content:Encoding' = 'utf8'
    'Export-Csv:Encoding' = 'utf8'; 'Import-Csv:Encoding' = 'utf8'; 'Export-Csv:NoTypeInformation' = $true
    'Invoke-WebRequest:UseBasicParsing' = $true
}
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor 3072
# Where these folders really are: many a PC keeps them in a cloud folder.
$Desktop = [Environment]::GetFolderPath('Desktop')
$Documents = [Environment]::GetFolderPath('MyDocuments')
$Pictures = [Environment]::GetFolderPath('MyPictures')
$Music = [Environment]::GetFolderPath('MyMusic')
$Videos = [Environment]::GetFolderPath('MyVideos')
$Downloads = (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders').'{374DE290-123F-4565-9164-39C4925E467B}'
if (-not $Downloads) { $Downloads = Join-Path $HOME 'Downloads' }
Add-Type -AssemblyName System.Drawing, System.Windows.Forms, Microsoft.VisualBasic

function Send-SgtLine([hashtable]$Message) {
    $global:SgtOut.WriteLine((ConvertTo-Json $Message -Compress -Depth 6))
}

function Invoke-Native([string]$Call, [hashtable]$With) {
    Send-SgtLine @{ call = $Call; with = $With }
    $line = $global:SgtIn.ReadLine()
    if ($null -eq $line) { [Environment]::Exit(0) }
    $reply = ConvertFrom-Json $line
    if ($reply.problem) { throw [string]$reply.problem }
    if ($reply.warning) { Write-Warning $reply.warning }
    $reply.value
}

function Add-SgtThing($Things, $Given) {
    foreach ($thing in @($Given)) {
        if ($null -eq $thing) { continue }
        if ($thing -is [string]) { [void]$Things.Add(@{ Name = [string]"$thing" }); continue }
        if ($thing -is [ValueType]) { [void]$Things.Add(@{ Number = [long]$thing }); continue }
        $kept = @{}
        foreach ($field in 'Handle', 'Id', 'Name', 'Kind', 'Left', 'Top', 'Width', 'Height') {
            $value = $thing.$field
            if ($null -ne $value) { $kept[$field] = if ($value -is [string]) { [string]"$value" } else { $value } }
        }
        [void]$Things.Add($kept)
    }
}

function Add-SgtPath($Paths, $Given) {
    foreach ($path in @($Given)) {
        if ($null -eq $path) { continue }
        if ($path -is [IO.FileSystemInfo]) { [void]$Paths.Add($path.FullName); continue }
        $found = @(Resolve-Path -LiteralPath "$path" -ErrorAction SilentlyContinue)
        [void]$Paths.Add($(if ($found.Count) { $found[0].ProviderPath } else { [string]"$path" }))
    }
}

# Without this, a search that found nothing would go on with the window in front.
function Assert-SgtWindow($Things, [bool]$WasGiven) {
    if ($WasGiven -and -not $Things.Count) { throw 'There is no such window.' }
}

function Get-Window {
    param([Parameter(Position = 0)][string]$Title, [string]$Program, [switch]$InFront)
    Invoke-Native windows @{ title = $Title; program = $Program; front = [bool]$InFront }
}

function Get-Screen {
    param([Parameter(Position = 0)][int]$Number)
    Invoke-Native screens @{ number = $Number }
}

function Set-Window {
    param([Parameter(ValueFromPipeline = $true, Position = 0)]$Window, [string]$State,
        [string]$Place, $Left, $Top, $Width, $Height)
    begin { $things = New-Object Collections.ArrayList }
    process { Add-SgtThing $things $Window }
    end {
        $sides = @{}
        foreach ($side in 'Left', 'Top', 'Width', 'Height') {
            $value = Get-Variable $side -ValueOnly
            if ($null -ne $value) { $sides[$side] = [int]$value }
        }
        Invoke-Native set_window @{ things = @($things); state = $State; part = $Place; place = $sides }
    }
}

function Get-Control {
    param([Parameter(ValueFromPipeline = $true)]$Window, [string]$Kind,
        [Parameter(Position = 0)][string]$Name, [switch]$InView)
    begin { $things = New-Object Collections.ArrayList }
    process { Add-SgtThing $things $Window }
    end {
        Assert-SgtWindow $things ($MyInvocation.ExpectingInput -or $PSBoundParameters.ContainsKey('Window'))
        Invoke-Native controls @{ windows = @($things); kind = $Kind; name = $Name; in_view = [bool]$InView }
    }
}

function Invoke-Control {
    param([Parameter(ValueFromPipeline = $true, Position = 0)]$Control, [string]$Action, [string]$Text)
    begin { $things = New-Object Collections.ArrayList }
    process { Add-SgtThing $things $Control }
    end {
        $with = @{ things = @($things); action = $Action }
        if ($PSBoundParameters.ContainsKey('Text')) { $with.text = $Text }
        Invoke-Native use_control $with
    }
}

function Get-PageText {
    param([Parameter(ValueFromPipeline = $true, Position = 0)]$Window)
    begin { $things = New-Object Collections.ArrayList }
    process { Add-SgtThing $things $Window }
    end {
        Assert-SgtWindow $things ($MyInvocation.ExpectingInput -or $PSBoundParameters.ContainsKey('Window'))
        Invoke-Native page_text @{ windows = @($things) }
    }
}

function Save-Capture {
    param([Parameter(ValueFromPipeline = $true, Position = 0)]$Of, [string]$Path)
    begin { $things = New-Object Collections.ArrayList }
    process { Add-SgtThing $things $Of }
    end {
        if ($Path) { $Path = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Path) }
        Invoke-Native capture @{ things = @($things); path = $Path }
    }
}

function Copy-Picture {
    param([Parameter(ValueFromPipeline = $true, Position = 0)]$Of)
    begin { $things = New-Object Collections.ArrayList }
    process { Add-SgtThing $things $Of }
    end { Invoke-Native copy_picture @{ things = @($things) } }
}

function Show-Picture {
    param([Parameter(ValueFromPipeline = $true, Position = 0)]$Path, [string[]]$Caption)
    begin { $paths = New-Object Collections.ArrayList }
    process { Add-SgtPath $paths $Path }
    end { Invoke-Native show_pictures @{ paths = @($paths); captions = @($Caption | Where-Object { $_ }) } }
}

function Add-View {
    param([Parameter(ValueFromPipeline = $true, Position = 0)]$Path)
    begin { $paths = New-Object Collections.ArrayList }
    process { Add-SgtPath $paths $Path }
    end { Invoke-Native view @{ paths = @($paths) } }
}

function Show-Mark {
    param([Parameter(ValueFromPipeline = $true, Position = 0)]$Of, [string]$Kind, [string]$Text, [string]$Color)
    begin { $things = New-Object Collections.ArrayList }
    process { Add-SgtThing $things $Of }
    end { Invoke-Native mark @{ things = @($things); kind = $Kind; text = $Text; color = $Color } }
}

function Show-Note {
    param([Parameter(ValueFromPipeline = $true, Position = 0)]$Text)
    begin { $all = New-Object Collections.ArrayList }
    process { foreach ($part in @($Text)) { [void]$all.Add($part) } }
    end { Invoke-Native note @{ text = [string]((Format-SgtText $all) -join "`n") } }
}

function Send-Keys {
    param([Parameter(Position = 0)][string]$Keys, [string]$Text)
    Invoke-Native keys @{ keys = $Keys; text = $Text }
}

function Send-Pointer {
    param([Parameter(Position = 0)][int]$X, [Parameter(Position = 1)][int]$Y, [string]$Action)
    Invoke-Native pointer @{ x = $X; y = $Y; action = $Action }
}

# Nothing of the user is lost for good: files and folders go to the recycle bin.
# Only what lies in the folder for temporary files goes at once.
function Remove-Item {
    [CmdletBinding(SupportsShouldProcess = $true)]
    param([Parameter(Position = 0, ValueFromPipeline = $true)]$Path, [Alias('PSPath')][string[]]$LiteralPath,
        [string]$Filter, [string[]]$Include, [string[]]$Exclude, [switch]$Recurse, [switch]$Force)
    process {
        $wanted = @{ Force = $true }
        if ($LiteralPath) { $wanted.LiteralPath = $LiteralPath }
        elseif ($Path -is [IO.FileSystemInfo]) { $wanted.LiteralPath = $Path.FullName }
        elseif ($Path.PSPath) { $wanted.LiteralPath = $Path.PSPath }
        else { $wanted.Path = $Path }
        foreach ($field in 'Filter', 'Include', 'Exclude') {
            if ($PSBoundParameters.ContainsKey($field)) { $wanted[$field] = $PSBoundParameters[$field] }
        }
        foreach ($item in @(Get-Item @wanted)) {
            $isTemporary = "$($item.FullName)".StartsWith([IO.Path]::GetTempPath(), 'OrdinalIgnoreCase')
            if ($item -isnot [IO.FileSystemInfo] -or $isTemporary) {
                Microsoft.PowerShell.Management\Remove-Item -LiteralPath $item.PSPath -Recurse:$Recurse -Force:$Force
                continue
            }
            if (-not $PSCmdlet.ShouldProcess($item.FullName, 'Move to the recycle bin')) { continue }
            if ($item -is [IO.DirectoryInfo]) {
                if (-not $Recurse -and $item.GetFileSystemInfos().Count) {
                    Write-Error "$($item.FullName) is not empty; -Recurse takes everything in it too."
                    continue
                }
                [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory($item.FullName, 'OnlyErrorDialogs', 'SendToRecycleBin')
            } else {
                [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($item.FullName, 'OnlyErrorDialogs', 'SendToRecycleBin')
            }
            "Moved to the recycle bin: $($item.FullName)"
        }
    }
}

# Objects with the same fields belong into one table.
function Get-SgtShape($Item) {
    $type = $Item.GetType().FullName
    if ($type -like 'Microsoft.PowerShell.Commands.Internal.Format.*') { return 'formatted' }
    if ($Item -isnot [Management.Automation.PSCustomObject]) { return $type }
    'fields ' + (@($Item.PSObject.Properties | ForEach-Object { $_.Name }) -join ',')
}

function Format-SgtGroup($Items, [string]$Shape) {
    $fields = ($Shape -split ',').Count
    $lines = if ($Shape -like 'fields *' -and $fields -le 14) {
        $Items | Format-Table -AutoSize | Out-String -Stream -Width 400
    } else {
        $Items | Out-String -Stream -Width 400
    }
    $lines | ForEach-Object { $_.TrimEnd() } | Where-Object { $_ }
}

function Format-SgtText($Items) {
    $group = New-Object Collections.ArrayList
    $shape = ''
    foreach ($item in $Items) {
        $now = if ($item -is [string] -or $item -is [ValueType]) { '' } else { Get-SgtShape $item }
        if ($group.Count -and $now -ne $shape) { Format-SgtGroup $group $shape; $group.Clear() }
        $shape = $now
        if ($now) { [void]$group.Add($item) } else { "$item" }
    }
    if ($group.Count) { Format-SgtGroup $group $shape }
}

function Push-SgtHeld {
    if (-not $global:SgtHeld.Count) { return }
    $held = $global:SgtHeld.ToArray()
    $global:SgtHeld.Clear()
    Format-SgtGroup $held $global:SgtShape | ForEach-Object { Send-SgtLine @{ out = [string]"$_" } }
}

# The message, and the place in the program where it came up. The last frame is
# the loop below; those of the functions above say nothing to who wrote it.
function Get-SgtFault($Fault) {
    $inner = $Fault.Exception.InnerException
    if ($inner -is [Management.Automation.ParseException]) { return $inner.Message }
    $frames = @("$($Fault.ScriptStackTrace)" -split "`n" | Where-Object { $_ -match '^at (.+?)(<\w+>)?, .*: line (\d+)' } |
        ForEach-Object { @{ In = $Matches[1]; Line = [int]$Matches[3] } })
    $where = ''
    if ($frames.Count -gt 1) {
        $its = $frames[0..($frames.Count - 2)] | Where-Object { $_.In -notin $global:SgtOwn } | Select-Object -First 1
        if ($its -and $its.In -like '<*') {
            $where = " (line $($its.Line): $("$(($global:SgtCode -split "`n")[$its.Line - 1])".Trim()))"
        } elseif ($its) { $where = " (in $($its.In), its line $($its.Line))" }
    }
    "$($Fault.Exception.Message)$where"
}

function Write-SgtOutput {
    process {
        $item = $_
        if ($null -eq $item) { return }
        $words = switch ($item) {
            # What other programs write to their second output is seldom an error.
            { $_.FullyQualifiedErrorId -like 'NativeCommandError*' } { "$($_.Exception.Message)"; break }
            { $_ -is [Management.Automation.ErrorRecord] } { $global:SgtFaults++; "ERROR: $(Get-SgtFault $_)"; break }
            { $_ -is [Management.Automation.WarningRecord] } { "WARNING: $_"; break }
            { $_ -is [string] -or $_ -is [ValueType] -or $_ -is [Management.Automation.InformationRecord] } { "$_"; break }
        }
        if ($null -ne $words) { Push-SgtHeld; Send-SgtLine @{ out = [string]"$words" }; return }
        $shape = Get-SgtShape $item
        if ($shape -ne $global:SgtShape) { Push-SgtHeld; $global:SgtShape = $shape }
        [void]$global:SgtHeld.Add($item)
    }
}

$SgtHeld = New-Object Collections.ArrayList
$SgtShape = ''
$SgtOwn = @(Get-ChildItem function: | ForEach-Object { $_.Name })
Set-Location $HOME
Send-SgtLine @{ ready = $true }
while ($null -ne ($SgtLine = $SgtIn.ReadLine())) {
    $SgtFaults = 0
    $SgtProblem = $null
    $global:LASTEXITCODE = 0
    $SgtCode = (ConvertFrom-Json $SgtLine).run
    try {
        . ([scriptblock]::Create($SgtCode)) *>&1 | Write-SgtOutput
    } catch {
        $SgtProblem = Get-SgtFault $_
    }
    Push-SgtHeld
    if ($LASTEXITCODE) { Send-SgtLine @{ out = "The last program that it ran ended with exit code $LASTEXITCODE." } }
    Send-SgtLine @{ over = $true; faults = $SgtFaults; problem = $SgtProblem }
}
