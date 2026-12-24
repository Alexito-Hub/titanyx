<#
.SYNOPSIS
    Compila Titanyx en modo release y genera únicamente el instalador Windows
    `dist\Titanyx-Setup-<version>.exe` junto a `dist\SHA256SUMS.txt`.
    Usa `-WithZip` o `-WithPortableExe` solo si además quieres el ZIP o el .exe suelto.
#>
param(
    [switch]$WithZip,
    [switch]$WithPortableExe
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot

Push-Location $Root
try {
    $CargoToml = Get-Content (Join-Path $Root "Cargo.toml") -Raw
    if ($CargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
        $Version = $Matches[1]
    } else {
        throw "Falta la versión del workspace en Cargo.toml"
    }

    $SdlDll = Join-Path $Root "vendor\SDL3\lib\x64\SDL3.dll"
    if (-not (Test-Path $SdlDll)) {
        Write-Host "[0/3] SDL3.dll no encontrado; ejecutando setup-sdl3.ps1..."
        & (Join-Path $Root "scripts\setup-sdl3.ps1")
    }

    Write-Host "[1/3] Compilando Titanyx $Version (release, LTO)..."
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release fallo con codigo $LASTEXITCODE" }

    $ReleaseDir = Join-Path $Root "target\release"
    Copy-Item $SdlDll (Join-Path $ReleaseDir "SDL3.dll") -Force

    Write-Host "[2/3] Preparando instalador con Inno Setup..."
    $DistDir = Join-Path $Root "dist"
    New-Item -ItemType Directory -Force -Path $DistDir | Out-Null

    $StageDir = Join-Path $DistDir "Titanyx-win64"
    if (Test-Path $StageDir) { Remove-Item -Recurse -Force $StageDir }
    New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

    $ExeSrc = Join-Path $ReleaseDir "titanyx.exe"
    if (-not (Test-Path $ExeSrc)) { throw "Falta el binario esperado: $ExeSrc" }
    Copy-Item $ExeSrc (Join-Path $StageDir "titanyx.exe")
    Copy-Item (Join-Path $Root "README.md") (Join-Path $StageDir "README.md")

    if ($WithPortableExe) {
        Copy-Item $ExeSrc (Join-Path $DistDir "titanyx.exe") -Force
    }
    if ($WithZip) {
        $PortableZip = Join-Path $DistDir "Titanyx-$Version-win64-portable.zip"
        if (Test-Path $PortableZip) { Remove-Item -Force $PortableZip }
        Compress-Archive -Path (Join-Path $StageDir "*") -DestinationPath $PortableZip -CompressionLevel Optimal
    }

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
        throw "Inno Setup 6 (ISCC.exe) no encontrado."
    }

    Write-Host "[3/3] Compilando dist\Titanyx-Setup-$Version.exe..."
    $IssPath = Join-Path $Root "packaging\titanyx.iss"
    & $Iscc "/DMyAppVersion=$Version" "/DStageDir=$StageDir" "/DOutputDir=$DistDir" $IssPath
    if ($LASTEXITCODE -ne 0) { throw "ISCC.exe fallo con codigo $LASTEXITCODE" }

    if (Test-Path $StageDir) { Remove-Item -Recurse -Force $StageDir }

    $SetupExe = Join-Path $DistDir "Titanyx-Setup-$Version.exe"
    if (Test-Path $SetupExe) {
        $Hash = (Get-FileHash -LiteralPath $SetupExe -Algorithm SHA256).Hash.ToLowerInvariant()
        $SumsPath = Join-Path $DistDir "SHA256SUMS.txt"
        [System.IO.File]::WriteAllText($SumsPath, "$Hash  Titanyx-Setup-$Version.exe`n", [System.Text.UTF8Encoding]::new($false))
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
