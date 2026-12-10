#Requires -Version 5.1
param(
    [string]$SourcePath = (Join-Path $PSScriptRoot 'always-spicy.png'),
    [string]$OutputPath = (Join-Path $PSScriptRoot 'always-spicy.ico')
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
if (-not (Test-Path -LiteralPath $SourcePath -PathType Leaf)) { throw "Logo source image not found: $SourcePath" }

$source = [System.Drawing.Image]::FromFile($SourcePath)
$sizes = @(16, 24, 32, 48, 64, 128, 256)
$entries = @()
try {
    foreach ($size in $sizes) {
        $bitmap = [System.Drawing.Bitmap]::new($size, $size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
        try {
            $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
            try {
                $graphics.Clear([System.Drawing.Color]::Transparent)
                $graphics.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
                $graphics.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
                $graphics.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
                $graphics.DrawImage($source, 0, 0, $size, $size)
            } finally { $graphics.Dispose() }

            $stream = [System.IO.MemoryStream]::new()
            try {
                $bitmap.Save($stream, [System.Drawing.Imaging.ImageFormat]::Png)
                $payload = $stream.ToArray()
                $dimension = [byte]$(if ($size -eq 256) { 0 } else { $size })
                $entries += ,@($dimension, $dimension, [byte]0, [byte]0, [UInt16]1, [UInt16]32, $payload)
            } finally { $stream.Dispose() }
        } finally { $bitmap.Dispose() }
    }
} finally { $source.Dispose() }

$output = [System.IO.MemoryStream]::new()
$writer = [System.IO.BinaryWriter]::new($output)
try {
    $writer.Write([UInt16]0); $writer.Write([UInt16]1); $writer.Write([UInt16]$entries.Count)
    $offset = 6 + (16 * $entries.Count)
    foreach ($entry in $entries) {
        $writer.Write($entry[0]); $writer.Write($entry[1]); $writer.Write($entry[2]); $writer.Write($entry[3])
        $writer.Write([UInt16]$entry[4]); $writer.Write([UInt16]$entry[5])
        $writer.Write([UInt32]$entry[6].Length); $writer.Write([UInt32]$offset)
        $offset += $entry[6].Length
    }
    foreach ($entry in $entries) { $writer.Write([byte[]]$entry[6]) }
    $writer.Flush()
    [System.IO.File]::WriteAllBytes($OutputPath, $output.ToArray())
} finally { $writer.Dispose(); $output.Dispose() }

$verify = [System.Drawing.Icon]::new($OutputPath)
if ($verify.Width -ne 32 -or $verify.Height -ne 32) { throw 'Generated ICO failed validation.' }
$verify.Dispose()
Write-Output "Created and validated $OutputPath ($((Get-Item -LiteralPath $OutputPath).Length) bytes)"
