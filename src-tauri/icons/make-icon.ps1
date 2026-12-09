# Draws the Jarvis arc-reactor icon at several sizes + a PNG-in-ICO file.
Add-Type -AssemblyName System.Drawing
$out = Split-Path -Parent $MyInvocation.MyCommand.Path
function Draw([int]$s) {
  $bmp = New-Object System.Drawing.Bitmap $s, $s
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.SmoothingMode = 'AntiAlias'
  $g.Clear([System.Drawing.Color]::Transparent)
  $c = $s / 2.0
  $bg = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(255, 2, 10, 6))
  $g.FillEllipse($bg, 0, 0, $s - 1, $s - 1)
  $green = [System.Drawing.Color]::FromArgb(255, 0, 255, 156)
  $glow = [System.Drawing.Color]::FromArgb(90, 0, 255, 156)
  $pen = New-Object System.Drawing.Pen $green, ([Math]::Max(1.5, $s * 0.06))
  $r = $s * 0.40; $g.DrawEllipse($pen, $c - $r, $c - $r, 2 * $r, 2 * $r)
  $pen2 = New-Object System.Drawing.Pen $glow, ([Math]::Max(1, $s * 0.10))
  $r2 = $s * 0.27; $g.DrawEllipse($pen2, $c - $r2, $c - $r2, 2 * $r2, 2 * $r2)
  $seg = New-Object System.Drawing.Pen $green, ([Math]::Max(1, $s * 0.035))
  for ($i = 0; $i -lt 8; $i++) {
    $a = $i * [Math]::PI / 4
    $g.DrawLine($seg, $c + [Math]::Cos($a) * $s * 0.17, $c + [Math]::Sin($a) * $s * 0.17, $c + [Math]::Cos($a) * $s * 0.31, $c + [Math]::Sin($a) * $s * 0.31)
  }
  $core = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(255, 220, 255, 240))
  $r3 = $s * 0.11; $g.FillEllipse($core, $c - $r3, $c - $r3, 2 * $r3, 2 * $r3)
  $g.Dispose()
  return $bmp
}
foreach ($pair in @(@(32, '32x32.png'), @(128, '128x128.png'), @(512, 'icon.png'))) {
  $b = Draw $pair[0]; $b.Save((Join-Path $out $pair[1]), [System.Drawing.Imaging.ImageFormat]::Png); $b.Dispose()
}
# ICO with embedded 256px PNG
$b = Draw 256; $ms = New-Object System.IO.MemoryStream; $b.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png); $png = $ms.ToArray()
$fs = [System.IO.File]::Create((Join-Path $out 'icon.ico')); $w = New-Object System.IO.BinaryWriter $fs
$w.Write([UInt16]0); $w.Write([UInt16]1); $w.Write([UInt16]1)
$w.Write([Byte]0); $w.Write([Byte]0); $w.Write([Byte]0); $w.Write([Byte]0)
$w.Write([UInt16]1); $w.Write([UInt16]32); $w.Write([UInt32]$png.Length); $w.Write([UInt32]22)
$w.Write($png); $w.Close()
