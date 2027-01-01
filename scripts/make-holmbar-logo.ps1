# Convert the supplied PNG into the icon formats used by Windows and Direct2D.
param([string]$Out = (Split-Path $PSScriptRoot))
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$source = [Drawing.Bitmap]::new((Join-Path (Split-Path $PSScriptRoot) 'docs\brand\mascot.png'))
# Square viewBox around the supplied artwork, excluding the outer black canvas.
$view = [Drawing.Rectangle]::new(528,243,480,480)
$outline = [Drawing.Bitmap]::new(480,480)
$mask = [Drawing.Bitmap]::new(480,480)
for ($y=0; $y -lt 480; $y++) {
    for ($x=0; $x -lt 480; $x++) {
        $v = $source.GetPixel($x+$view.X,$y+$view.Y).G
        $a = [Math]::Clamp([int](($v-60)*255/180),0,255)
        if ($a -gt 60) { $outline.SetPixel($x,$y,[Drawing.Color]::FromArgb($a,0,0,0)) }
        $mask.SetPixel($x,$y,[Drawing.Color]::FromArgb($a,255,255,255))
    }
}
$source.Dispose()
# Windows uses the same icon on both backgrounds. Keep a dark visor and
# a narrow outline around the white mark, leaving the canvas transparent.
$icon = [Drawing.Bitmap]::new(480,480)
$ink = [Drawing.Graphics]::FromImage($icon)
foreach ($angle in 0..31) {
    $rad = $angle * [Math]::PI / 16
    $ink.DrawImageUnscaled($outline,[int](9*[Math]::Cos($rad)),[int](9*[Math]::Sin($rad)))
}
$visor = [Drawing.Point[]]@(
    '40,260','105,200','330,145','390,175','413,201','423,245','398,307',
    '295,352','130,375','40,330' | ForEach-Object { [Drawing.PointConverter]::new().ConvertFromInvariantString($_) }
)
$ink.FillPolygon([Drawing.Brushes]::Black,$visor)
$ink.DrawImageUnscaled($mask,0,0)
$ink.Dispose()
$outline.Dispose()
function Get-MascotPng([int]$size,[string]$variant='tile') {
    $b=[Drawing.Bitmap]::new($size,$size)
    $g=[Drawing.Graphics]::FromImage($b)
    $g.InterpolationMode='HighQualityBicubic'
    $g.PixelOffsetMode='Half'
    $art = if ($variant -eq 'tile') { $icon } else { $mask }
    $g.DrawImage($art,0,0,$size,$size)
    $g.Dispose()
    if ($variant -eq 'light') {
        for ($y=0;$y -lt $size;$y++) {
            for ($x=0;$x -lt $size;$x++) {
                $b.SetPixel($x,$y,[Drawing.Color]::FromArgb($b.GetPixel($x,$y).A,0,0,0))
            }
        }
    }
    $m=[IO.MemoryStream]::new()
    $b.Save($m,[Drawing.Imaging.ImageFormat]::Png)
    $b.Dispose()
    $data=$m.ToArray()
    $m.Dispose()
    return ,$data
}
function Write-Asset($name,[byte[]]$data) {
    $file=Join-Path $Out $name
    [IO.Directory]::CreateDirectory((Split-Path $file)) | Out-Null
    [IO.File]::WriteAllBytes($file,$data)
}
$sizes=16,20,24,32,40,48,64,96,128,256
$m=[IO.MemoryStream]::new()
$w=[IO.BinaryWriter]::new($m)
$w.Write([int]65536)
$w.Write([uint16]$sizes.Count)
$offset=6+16*$sizes.Count
$icons=@()
foreach($size in $sizes) {
    $png=Get-MascotPng $size
    $icons+=,$png
    $w.Write([int](($size % 256)*257))
    $w.Write([uint16]1)
    $w.Write([uint16]32)
    $w.Write([int]$png.Length)
    $w.Write([int]$offset)
    $offset+=$png.Length
}
foreach($png in $icons){ $w.Write([byte[]]$png) }
Write-Asset 'res/holmbar.ico' $m.ToArray()
$w.Dispose()
Write-Asset 'package/content/Assets/logo.png' (Get-MascotPng 150)
Write-Asset 'package/content/Assets/logo44.png' (Get-MascotPng 256)
$store='package/store/Assets'
foreach ($scale in 100,200) {
    foreach ($size in 44,150,50) {
        $name=if($size -eq 50){'StoreLogo'}else{"Square$($size)x$($size)Logo"}
        Write-Asset "$store/$name.scale-$scale.png" (Get-MascotPng ($size*$scale/100))
    }
}
foreach ($size in 16,20,24,32,40,48,64,256) {
    $base="$store/Square44x44Logo.targetsize-$size"
    Write-Asset "$base.png" (Get-MascotPng $size)
    Write-Asset "$($base)_altform-unplated.png" (Get-MascotPng $size dark)
    Write-Asset "$($base)_altform-lightunplated.png" (Get-MascotPng $size light)
}
Write-Asset 'docs/brand/logo-master.png' (Get-MascotPng 480)
foreach ($variant in 'tile','dark','light') {
    $name=@{tile='logo';dark='logo-mark';light='logo-mark-light'}[$variant]
    $raw=[Convert]::ToBase64String((Get-MascotPng 480 $variant))
    $svg='<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 480 480"><image width="480" height="480" href="data:image/png;base64,'+$raw+'"/></svg>'
    Write-Asset "docs/brand/$name.svg" ([Text.Encoding]::UTF8.GetBytes($svg))
}
$icon.Dispose()
$mask.Dispose()
