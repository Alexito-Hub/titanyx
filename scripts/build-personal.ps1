<#
.SYNOPSIS
    Crea un instalador privado con las BIOS locales y el firmware oficial de PS3.
    No publica archivos ni modifica los artefactos de GitHub Releases.
#>
param(
    [string]$Bios,
    [string]$DataDir = (Join-Path $env:APPDATA 'Auralix\Titanyx\data')
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
if (!$Bios) {
    $Bios = Get-ChildItem -LiteralPath (Join-Path $DataDir 'emulators\pcsx2\bios') -File |
        Where-Object { $_.Extension -in '.bin', '.rom', '.rom0' -and $_.Length -ge 4MB -and $_.Length -le 8MB } |
        Sort-Object Name | Select-Object -First 1 -ExpandProperty FullName
    if (!$Bios) { throw 'Indica el archivo de PS2 con -Bios.' }
}
$Rom = Get-Item -LiteralPath $Bios
if ($Rom.PSIsContainer -or $Rom.Extension -notin '.bin', '.rom', '.rom0' -or
    $Rom.Length -lt 4MB -or $Rom.Length -gt 8MB) {
    throw "Selecciona tu BIOS de PS2 sin comprimir (.bin, .rom o .rom0, de 4 a 8 MiB)."
}
$Iscc = (Get-Command ISCC.exe -ErrorAction SilentlyContinue).Source
if (!$Iscc) {
    $Iscc = 'C:\Program Files (x86)\Inno Setup 6\ISCC.exe', 'C:\Program Files\Inno Setup 6\ISCC.exe' |
        Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
}
if (!$Iscc) { throw "Falta Inno Setup 6." }

function Get-TitanyxPs3Firmware {
    # Versión 4.93. Fijar la huella antes de aceptar contenido del CDN de Sony.
    $Sha256 = (Get-Content -Raw 'packaging\ps3.sha256').Trim()
    $Url = (Get-Content -Raw 'packaging\ps3.url.txt').Trim()
    $Cache = New-Item -ItemType Directory -Force -Path 'target\personal-firmware'
    $Pup = Join-Path $Cache.FullName 'PS3UPDAT.PUP'
    if (!(Test-Path -LiteralPath $Pup)) {
        $Partial = Join-Path $Cache.FullName ([guid]::NewGuid().ToString() + '.part')
        try {
            & curl.exe --fail --silent --show-error --max-time 300 --max-filesize 206197916 --output $Partial $Url
            if ($LASTEXITCODE -or (Get-FileHash -LiteralPath $Partial -Algorithm SHA256).Hash -ne $Sha256) {
                throw 'No se pudo verificar el firmware de Sony.'
            }
            Move-Item -LiteralPath $Partial -Destination $Pup
        } finally {
            if (Test-Path -LiteralPath $Partial) { Remove-Item -LiteralPath $Partial }
        }
    }
    if ((Get-FileHash -LiteralPath $Pup -Algorithm SHA256).Hash -ne $Sha256) {
        throw "El firmware de PS3 en $Pup no coincide con la versión 4.93."
    }
    return $Pup
}

Push-Location $Root
try {
    $Pup = Get-TitanyxPs3Firmware
    cargo build --release --locked -p titanyx
    if ($LASTEXITCODE) { throw "No se pudo compilar Titanyx." }
    $Exe = Get-Item -LiteralPath 'target\release\titanyx.exe'
    $Version = $Exe.VersionInfo.ProductVersion
    if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "Versión de Titanyx desconocida." }
    $Stage = New-Item -ItemType Directory -Path (Join-Path 'target' ('personal-' + [guid]::NewGuid().ToString('N')))
    $System = New-Item -ItemType Directory -Path (Join-Path $Stage.FullName 'system')
    foreach ($Name in 'scph1001.bin','scph5500.bin','scph5501.bin','scph5502.bin','gba_bios.bin','neogeo.zip') {
        $Source = Join-Path $DataDir "system\$Name"
        if (!(Test-Path -LiteralPath $Source -PathType Leaf)) { continue }
        $File = Get-Item -LiteralPath $Source
        if (($Name -like 'scph*' -and $File.Length -ne 512KB) -or
            ($Name -eq 'gba_bios.bin' -and $File.Length -ne 16KB) -or !$File.Length) {
            throw "Tamaño inesperado de $Name."
        }
        Copy-Item -LiteralPath $Source -Destination $System.FullName
    }
    $Output = New-Item -ItemType Directory -Force -Path 'dist\privado'
    Copy-Item -LiteralPath $Exe.FullName, 'README.md' -Destination $Stage.FullName -Force
    & $Iscc '/DPersonalSetup' "/DMyAppVersion=$Version" "/DStageDir=$($Stage.FullName)" "/DOutputDir=$($Output.FullName)" "/DPrivatePs2Bios=$($Rom.FullName)" "/DPrivatePs3Pup=$Pup" 'packaging\titanyx.iss'
    if ($LASTEXITCODE) { throw "No se pudo crear el instalador personal." }
    $Setup = Get-Item -LiteralPath (Join-Path $Output.FullName "Titanyx-Personal-$Version.exe")
    Write-Host "Solo para tus equipos. Contiene BIOS y firmware. No lo publiques."
    Get-FileHash -LiteralPath $Setup.FullName -Algorithm SHA256
} finally {
    if ($Stage -and $Stage.Name -match '^personal-[0-9a-f]{32}$' -and
        $Stage.Parent.FullName -eq (Join-Path $Root 'target')) {
        Remove-Item -LiteralPath $Stage.FullName -Recurse -Force
    }
    Pop-Location
}
