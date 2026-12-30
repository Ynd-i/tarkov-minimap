# Windows-only test data. Draw synthetic panels without reading the desktop.
# .\New-ExitPanel.ps1 -TestBinary .\tarkov_minimap-tests.exe
# Alternatively, supply -OutputDirectory and set TARKOV_OCR_FIXTURES to that
# directory before running the ignored windows_reads_exit_fixtures test.
param(
    [string]$OutputDirectory = (Join-Path ([IO.Path]::GetTempPath()) ("ocr-" + [guid]::NewGuid())),
    [string]$TestBinary
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$null = [IO.Directory]::CreateDirectory($OutputDirectory)
$OutputDirectory = (Resolve-Path -LiteralPath $OutputDirectory).Path
[IO.File]::WriteAllText((Join-Path $OutputDirectory 'broken.png'), 'not a picture')

function New-Panel([int]$width, [int]$height) {
    $bmp = [Drawing.Bitmap]::new($width, $height)
    $g = [Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'
    $rect = [Drawing.Rectangle]::new(0, 0, $width, $height)
    $background = [Drawing.Drawing2D.LinearGradientBrush]::new(
        $rect, [Drawing.Color]::FromArgb(78, 86, 98), [Drawing.Color]::FromArgb(14, 18, 16), [single]55
    )
    $g.FillRectangle($background, $rect)
    $random = [Random]::new(11)
    for ($i = 0; $i -lt 1400; $i++) {
        $v = $random.Next(0, 120)
        $color = [Drawing.Color]::FromArgb($random.Next(60, 200), $v, ($v + $random.Next(0, 25)), $v)
        $brush = [Drawing.SolidBrush]::new($color)
        $x = $random.Next(0, $width)
        $y = $random.Next(0, $height)
        $s = $random.Next(2, [int]($height / 14))
        if ($i % 3 -eq 0) {
            $g.FillRectangle($brush, $x, $y, $s, [int]($s * 0.7))
        } else {
            $g.FillEllipse($brush, $x, $y, [int]($s / 4 + 1), [int]($s / 4 + 1))
        }
        $brush.Dispose()
    }

    $g.TextRenderingHint = 'AntiAlias'
    $pitch = $height * 0.013
    $em = [single]($pitch * 0.8)
    $font = [Drawing.Font]::new('Arial', $em, [Drawing.FontStyle]::Regular, [Drawing.GraphicsUnit]::Pixel)
    $small = [Drawing.Font]::new('Arial', [single]($em * 0.8), [Drawing.FontStyle]::Regular, [Drawing.GraphicsUnit]::Pixel)
    $white = [Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(226, 226, 226))
    $red = [Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(206, 48, 42))
    $left = [single]($width * 0.74)
    $y = [single]($height * 0.12)
    $name = [single]($left + $em * 6.5)
    $g.DrawString('EXFIL01', $font, $red, $left, $y)
    $g.DrawString('Police Cordon V-Ex', $font, $red, $name, $y)
    $y += $pitch
    $g.DrawString('Requires a vehicle fee of 5000 roubles', $small, $red, $name, [single]($y - $pitch * 0.08))
    $y += $pitch * 0.85
    $g.DrawString('EXFIL02', $font, $white, $left, [single]$y)
    $g.DrawString('Emercom Checkpoint', $font, $white, $name, [single]$y)
    $g.DrawString('??:??:??', $font, $white, [single]($name + $em * 15), [single]$y)
    $y += $pitch
    $g.DrawString('EXFIL03', $font, $white, $left, [single]$y)
    $g.DrawString('Nakatani Basement Stairs', $font, $white, $name, [single]$y)
    $y += $pitch
    $g.DrawString('EXFIL04', $font, $white, $left, [single]$y)
    $g.DrawString('Mira Ave (Flare)', $font, $white, $name, [single]$y)
    $y += $pitch
    $g.DrawString('TRANSIT01', $font, $white, $left, [single]$y)
    $g.DrawString('Transit to Streets of Tarkov', $font, $white, $name, [single]$y)
    $g.DrawString('13:07:42', $font, $white, [single]($width * 0.95), [single]($height * 0.03))
    $g.DrawString('AK-74N 5.45x39  30 / 30', $font, $white, [single]($width * 0.80), [single]($height * 0.93))
    $g.DrawString('Quest objective updated', $small, $white, [single]($width * 0.55), [single]($height * 0.4))
    $bmp.Save((Join-Path $OutputDirectory "list-$height.png"), [Drawing.Imaging.ImageFormat]::Png)
    foreach ($object in $red, $white, $small, $font, $background, $g, $bmp) { $object.Dispose() }
}

New-Panel 3840 2160
New-Panel 2560 1440
New-Panel 1920 1080
Write-Host "Synthetic screenshot files saved in $OutputDirectory"
if ($TestBinary) {
    $previous = $env:TARKOV_OCR_FIXTURES
    try {
        $env:TARKOV_OCR_FIXTURES = $OutputDirectory
        & $TestBinary --ignored --nocapture windows_reads_exit_fixtures
        if ($LASTEXITCODE -ne 0) { throw "Windows OCR test exited with $LASTEXITCODE" }
    } finally {
        $env:TARKOV_OCR_FIXTURES = $previous
    }
}
