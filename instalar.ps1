#Requires -Version 5.1
<#
    Instalador de Always Spicy.

    Copia el ejecutable a %LOCALAPPDATA%\SpotifyGuard, crea accesos directos
    en Inicio y escritorio que usan el comportamiento de lanzamiento por defecto,
    registra el arranque automático en HKCU y
    trata de anclar el acceso al menú Inicio (mejor esfuerzo).

    Uso:
        powershell -ExecutionPolicy Bypass -File .\instalar.ps1
        powershell -ExecutionPolicy Bypass -File .\instalar.ps1 -NoIniciar
#>
[CmdletBinding()]
param(
    [switch]$NoIniciar
)

$ErrorActionPreference = 'Stop'

$appName = 'Always Spicy'
$installDir = Join-Path $env:LOCALAPPDATA 'AlwaysSpicy'
$targetExe = Join-Path $installDir 'AlwaysSpicy.exe'
$targetIcon = Join-Path $installDir 'AlwaysSpicy.ico'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$runValueName = $appName
$legacyShortcutPaths = @(
    (Join-Path ([Environment]::GetFolderPath('Programs')) 'SpotifyGuard.lnk'),
    (Join-Path ([Environment]::GetFolderPath('Desktop')) 'SpotifyGuard.lnk')
)

function Write-Step([string]$text) {
    Write-Host "==> $text" -ForegroundColor Cyan
}

function Write-Ok([string]$text) {
    Write-Host "    $text" -ForegroundColor Green
}

function Write-Warn([string]$text) {
    Write-Host "    $text" -ForegroundColor Yellow
}

# 1. Localizar el ejecutable compilado.
$sourceExe = Join-Path $PSScriptRoot 'target\release\AlwaysSpicy.exe'
if (-not (Test-Path -LiteralPath $sourceExe)) {
    $sourceExe = Join-Path $PSScriptRoot 'AlwaysSpicy.exe'
}
if (-not (Test-Path -LiteralPath $sourceExe)) {
    Write-Host 'No se encuentra AlwaysSpicy.exe.' -ForegroundColor Red
    Write-Host 'Compílelo con "cargo build --release" o coloque el ejecutable junto a este script.'
    exit 1
}

# 2. Detener una instancia en ejecución para poder reemplazar el binario.
Write-Step 'Deteniendo cualquier instancia en ejecución'
Get-Process -Name 'spotifyguard' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Get-Process -Name 'AlwaysSpicy' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue

# 3. Copiar el ejecutable.
Write-Step "Instalando en $installDir"
New-Item -ItemType Directory -Force -Path $installDir | Out-Null
Copy-Item -LiteralPath $sourceExe -Destination $targetExe -Force
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'assets\always-spicy.ico') -Destination $targetIcon -Force
 $legacyExe = Join-Path $installDir 'spotifyguard.exe'
if (Test-Path -LiteralPath $legacyExe) { Remove-Item -LiteralPath $legacyExe -Force }
Write-Ok 'Ejecutable copiado.'

# 4. Accesos directos de Inicio y escritorio. Ambos invocan el modo por defecto.
Write-Step 'Creando accesos directos en Inicio y escritorio'
$programs = [Environment]::GetFolderPath('Programs')
$shortcutPath = Join-Path $programs "$appName.lnk"
$desktop = [Environment]::GetFolderPath('Desktop')
$desktopShortcutPath = Join-Path $desktop "$appName.lnk"
$shell = New-Object -ComObject WScript.Shell
foreach ($path in @($shortcutPath, $desktopShortcutPath)) {
    $shortcut = $shell.CreateShortcut($path)
    $shortcut.TargetPath = $targetExe
    $shortcut.Arguments = ''
    $shortcut.WorkingDirectory = $installDir
    $shortcut.IconLocation = "$targetIcon,0"
    $shortcut.Description = 'Always Spicy: mantener Spicetify actualizado'
    $shortcut.Save()
    $verified = $shell.CreateShortcut($path)
    if ([IO.Path]::GetFullPath($verified.TargetPath) -ne [IO.Path]::GetFullPath($targetExe) -or
        $verified.WorkingDirectory -ne $installDir -or $verified.Arguments -ne '' -or
        $verified.IconLocation -ne "$targetIcon,0") {
        throw "El acceso directo no ha quedado configurado correctamente: $path"
    }
    Write-Ok "$path -> $($verified.TargetPath)"
}
foreach ($legacyPath in $legacyShortcutPaths) {
    if (Test-Path -LiteralPath $legacyPath) { Remove-Item -LiteralPath $legacyPath -Force }
}

# 5. Arranque automático al iniciar sesión (sin privilegios de administrador).
Write-Step 'Registrando el arranque automático'
if (-not (Test-Path -LiteralPath $runKey)) {
    New-Item -Path $runKey -Force | Out-Null
}
$runCommand = '"' + $targetExe + '"'
New-ItemProperty -Path $runKey -Name $runValueName -Value $runCommand -PropertyType String -Force | Out-Null
Remove-ItemProperty -LiteralPath $runKey -Name 'SpotifyGuard' -ErrorAction SilentlyContinue
Write-Ok 'HKCU\...\Run actualizado.'

# 6. Aviso si falta spicetify (Always Spicy seguirá funcionando y lo indicará).
$spicetify = $null
try {
    $spicetify = (Get-Command spicetify -ErrorAction SilentlyContinue).Source
} catch {
    $spicetify = $null
}
if (-not $spicetify) {
    Write-Warn 'No se ha encontrado "spicetify" en el PATH. Instale Spicetify CLI antes de aplicar parches.'
}

# 7. Intento de anclaje al menú Inicio (Windows 11 lo restringe).
Write-Step 'Intentando anclar al menú Inicio'
$pinned = $false
try {
    $shellApp = New-Object -ComObject Shell.Application
    $folder = $shellApp.Namespace($programs)
    $item = $folder.ParseName("$appName.lnk")
    if ($item) {
        foreach ($verb in $item.Verbs()) {
            $name = $verb.Name -replace '&', ''
            if ($name -match 'Anclar al inicio|Pin to Start') {
                $verb.DoIt()
                $pinned = $true
                break
            }
        }
    }
} catch {
    $pinned = $false
}
if ($pinned) {
    Write-Ok 'Acceso anclado al menú Inicio.'
} else {
    Write-Warn 'Windows no ha permitido el anclaje automático.'
    Write-Warn 'Ábralo manualmente: menú Inicio > Todos > Always Spicy > clic derecho > Anclar al inicio.'
    Write-Warn 'Windows 11 eliminó el anclaje programático por motivos de seguridad.'
}

# 8. Arrancar con el mismo comportamiento que el doble clic: abrir/enfocar Spotify.
if (-not $NoIniciar) {
    Write-Step 'Iniciando Always Spicy'
    Start-Process -FilePath $targetExe
}

Write-Host ''
Write-Host 'Always Spicy se ha instalado correctamente.' -ForegroundColor Green
Write-Host 'Se ejecutará al iniciar sesión y mantendrá Spicetify aplicado tras las actualizaciones de Spotify.'
Write-Host "Datos y registro: $env:APPDATA\SpotifyGuard"
