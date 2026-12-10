#Requires -Version 5.1
<#
    Desinstala Always Spicy del perfil actual.

    Uso:
        powershell -ExecutionPolicy Bypass -File .\desinstalar.ps1
#>
[CmdletBinding(SupportsShouldProcess = $true, ConfirmImpact = 'Medium')]
param()

$ErrorActionPreference = 'Stop'
$appName = 'Always Spicy'
$installDir = Join-Path $env:LOCALAPPDATA 'AlwaysSpicy'
$dataDir = Join-Path $env:APPDATA 'SpotifyGuard'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$programs = [Environment]::GetFolderPath('Programs')
$shortcutPath = Join-Path $programs "$appName.lnk"
$desktop = [Environment]::GetFolderPath('Desktop')
$desktopShortcutPath = Join-Path $desktop "$appName.lnk"
$legacyShortcutPath = Join-Path $programs 'SpotifyGuard.lnk'
$legacyDesktopShortcutPath = Join-Path $desktop 'SpotifyGuard.lnk'

if ($PSCmdlet.ShouldProcess('Always Spicy en el perfil actual', 'Desinstalar')) {
    Get-Process -Name 'spotifyguard' -ErrorAction SilentlyContinue |
        Stop-Process -Force -ErrorAction SilentlyContinue
    Get-Process -Name 'AlwaysSpicy' -ErrorAction SilentlyContinue |
        Stop-Process -Force -ErrorAction SilentlyContinue

    if (Test-Path -LiteralPath $runKey) {
        Remove-ItemProperty -LiteralPath $runKey -Name $appName -ErrorAction SilentlyContinue
        Remove-ItemProperty -LiteralPath $runKey -Name 'SpotifyGuard' -ErrorAction SilentlyContinue
    }

    if (Test-Path -LiteralPath $shortcutPath) {
        Remove-Item -LiteralPath $shortcutPath -Force
    }
    if (Test-Path -LiteralPath $desktopShortcutPath) {
        Remove-Item -LiteralPath $desktopShortcutPath -Force
    }
    foreach ($legacyPath in @($legacyShortcutPath, $legacyDesktopShortcutPath)) {
        if (Test-Path -LiteralPath $legacyPath) { Remove-Item -LiteralPath $legacyPath -Force }
    }

    if (Test-Path -LiteralPath $installDir) {
        Remove-Item -LiteralPath $installDir -Recurse -Force
    }

    if (Test-Path -LiteralPath $dataDir) {
        Remove-Item -LiteralPath $dataDir -Recurse -Force
    }

    Write-Host 'Always Spicy se ha desinstalado del perfil actual.' -ForegroundColor Green
}
