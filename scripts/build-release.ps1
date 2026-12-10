<#
.SYNOPSIS
    Compila Titanyx en modo release (un solo titanyx.exe con SDL3 embebida), genera el paquete portable
    y compila el instalador Windows `dist\Titanyx-Setup-<version>.exe` con Inno Setup.
#>
param(
    [switch]$SkipInstaller
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot

Push-Location $Root
try {
    $CargoToml = Get-Content (Join-Path $Root "Cargo.toml") -Raw
    if ($CargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
        $Version = $Matches[1]
    } else {
        $Version = "0.1.0"
    }

    $SdlDll = Join-Path $Root "vendor\SDL3\lib\x64\SDL3.dll"
    if (-not (Test-Path $SdlDll)) {
        Write-Host "[0/4] SDL3.dll no encontrado; ejecutando setup-sdl3.ps1..."
        & (Join-Path $Root "scripts\setup-sdl3.ps1")
    }

    Write-Host "[1/4] Compilando Titanyx $Version (release, LTO)..."
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release fallo con codigo $LASTEXITCODE" }

    $ReleaseDir = Join-Path $Root "target\release"
    Copy-Item $SdlDll (Join-Path $ReleaseDir "SDL3.dll") -Force

    Write-Host "[2/4] Preparando carpeta de distribucion ordenada..."
    $DistDir = Join-Path $Root "dist"
    $StageDir = Join-Path $DistDir "Titanyx-win64"
    if (Test-Path $StageDir) { Remove-Item -Recurse -Force $StageDir }
    New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

    # Un solo ejecutable: el runner va dentro (--runner) y SDL3.dll embebida.
    foreach ($file in @("titanyx.exe")) {
        $src = Join-Path $ReleaseDir $file
        if (-not (Test-Path $src)) { throw "Falta el binario esperado: $src" }
        Copy-Item $src (Join-Path $StageDir $file)
    }
    Copy-Item (Join-Path $Root "README.md") (Join-Path $StageDir "README.md")

    Write-Host "[3/4] Generando ZIP portable..."
    $PortableZip = Join-Path $DistDir "Titanyx-$Version-win64-portable.zip"
    if (Test-Path $PortableZip) { Remove-Item -Force $PortableZip }
    Compress-Archive -Path (Join-Path $StageDir "*") -DestinationPath $PortableZip -CompressionLevel Optimal

    if (-not $SkipInstaller) {
        $Iscc = Get-Command iscc -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source
        if (-not $Iscc) {
            foreach ($candidate in @(
                "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
                "C:\Program Files\Inno Setup 6\ISCC.exe"
            )) {
                if (Test-Path $candidate) { $Iscc = $candidate; break }
            }
        }
        if (-not $Iscc) {
            throw "Inno Setup 6 (ISCC.exe) no encontrado. Usa -SkipInstaller o instala Inno Setup 6."
        }

        Write-Host "[4/4] Compilando instalador Windows con Inno Setup..."
        $IssPath = Join-Path $Root "packaging\titanyx.iss"
        & $Iscc "/DMyAppVersion=$Version" "/DStageDir=$StageDir" "/DOutputDir=$DistDir" $IssPath
        if ($LASTEXITCODE -ne 0) { throw "ISCC.exe fallo con codigo $LASTEXITCODE" }
    }

    Write-Host ""
    Write-Host "Build de distribucion completado:"
    Get-ChildItem $DistDir -File | ForEach-Object {
        $mb = [math]::Round($_.Length / 1MB, 2)
        Write-Host ("  - {0} ({1} MB)" -f $_.FullName, $mb)
    }
} finally {
    Pop-Location
}
