# Draws classic Windows dialogs with GDI itself, which uses the bitmap glyphs stored
# inside older East Asian fonts. Browsers never render those. Nothing is shown on screen.
param([Parameter(Mandatory)][string]$Output)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
[System.IO.Directory]::CreateDirectory($Output) | Out-Null
$flags = [System.Windows.Forms.TextFormatFlags]'NoPadding, NoPrefix, SingleLine'
$scenes = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'native.json') -Raw -Encoding UTF8 | ConvertFrom-Json
$quality = Add-Type -PassThru -Name Gdi -Namespace SgtLab -MemberDefinition @'
[DllImport("gdi32.dll", CharSet = CharSet.Unicode)]
public static extern IntPtr CreateFontW(int h, int w, int e, int o, int weight, uint i, uint u, uint s, uint charset, uint op, uint cp, uint quality, uint pitch, string face);
[DllImport("gdi32.dll")] public static extern IntPtr SelectObject(IntPtr dc, IntPtr item);
[DllImport("gdi32.dll")] public static extern bool DeleteObject(IntPtr item);
[DllImport("gdi32.dll")] public static extern int SetBkMode(IntPtr dc, int mode);
[DllImport("gdi32.dll")] public static extern uint SetTextColor(IntPtr dc, uint color);
[DllImport("gdi32.dll", CharSet = CharSet.Unicode)] public static extern bool TextOutW(IntPtr dc, int x, int y, string text, int length);
[DllImport("gdi32.dll", CharSet = CharSet.Unicode)] public static extern bool GetTextExtentPoint32W(IntPtr dc, string text, int length, out System.Drawing.Size size);
'@ -ReferencedAssemblies System.Drawing
foreach ($scene in $scenes) {
    $bitmap = [System.Drawing.Bitmap]::new($scene.size[0], $scene.size[1])
    $canvas = [System.Drawing.Graphics]::FromImage($bitmap)
    $canvas.Clear([System.Drawing.ColorTranslator]::FromHtml($scene.back))
    foreach ($shape in $scene.shapes) {
        $area = [System.Drawing.Rectangle]::new($shape.box[0], $shape.box[1], $shape.box[2], $shape.box[3])
        if ($shape.kind -eq 'fill') { $canvas.FillRectangle([System.Drawing.SolidBrush]::new([System.Drawing.ColorTranslator]::FromHtml($shape.color)), $area) }
        elseif ($shape.kind -eq 'button') { [System.Windows.Forms.ControlPaint]::DrawButton($canvas, $area, 'Normal') }
        else { [System.Windows.Forms.ControlPaint]::DrawBorder3D($canvas, $area, 'Sunken') }
    }
    $regions = [System.Collections.Generic.List[object]]::new()
    $dc = $canvas.GetHdc()
    [void]$quality::SetBkMode($dc, 1)
    foreach ($line in $scene.lines) {
        # Quality 3 turns smoothing off, as on the systems these dialogs come from.
        $font = $quality::CreateFontW(-$line.px, 0, 0, 0, $(if ($line.bold) { 700 } else { 400 }), 0, 0, 0, 1, 0, 0, 3, 0, $line.font)
        $previous = $quality::SelectObject($dc, $font)
        $color = [System.Drawing.ColorTranslator]::ToWin32([System.Drawing.ColorTranslator]::FromHtml($line.color))
        [void]$quality::SetTextColor($dc, $color)
        [void]$quality::TextOutW($dc, $line.x, $line.y, $line.text, $line.text.Length)
        $glyphs = [System.Collections.Generic.List[object]]::new()
        $before = [System.Drawing.Size]::Empty
        $walk = [System.Globalization.StringInfo]::GetTextElementEnumerator($line.text)
        while ($walk.MoveNext()) {
            $after = [System.Drawing.Size]::Empty
            $end = $walk.ElementIndex + $walk.GetTextElement().Length
            [void]$quality::GetTextExtentPoint32W($dc, $line.text, $end, [ref]$after)
            if ($walk.GetTextElement().Trim()) { $glyphs.Add(@($walk.GetTextElement(), ($line.x + $before.Width), $line.y, ($line.x + $after.Width), ($line.y + $after.Height))) }
            $before = $after
        }
        $regions.Add([ordered]@{ text = $line.text; direction = 'horizontal-lr'; glyphs = $glyphs.ToArray() })
        [void]$quality::SelectObject($dc, $previous)
        [void]$quality::DeleteObject($font)
    }
    $canvas.ReleaseHdc($dc)
    $canvas.Dispose()
    $bitmap.Save((Join-Path $Output "$($scene.name).png"), [System.Drawing.Imaging.ImageFormat]::Png)
    $bitmap.Dispose()
    $key = [ordered]@{ truth = 'constructed'; tags = $scene.tags; regions = $regions.ToArray(); ignore = @() }
    [System.IO.File]::WriteAllText((Join-Path $Output "$($scene.name).json"), ($key | ConvertTo-Json -Depth 8 -Compress), [System.Text.UTF8Encoding]::new($false))
}
