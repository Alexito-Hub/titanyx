<#
.SYNOPSIS
    Instala SDL3 precompilado (paquete oficial "VC") para enlazar sin CMake.

.DESCRIPTION
    1. Descarga SDL3-devel-<version>-VC.zip de las releases oficiales de
       github.com/libsdl-org/SDL (o usa el zip indicado con -ZipPath).
    2. Copia SDL3.lib (librería de importación, para el enlazador) y SDL3.dll
       (para ejecutar) a vendor\SDL3\lib\x64, que .cargo\config.toml añade
       a la ruta de búsqueda del enlazador.
    3. Copia SDL3.dll junto a los ejecutables de target\debug y target\release
       Para `cargo test`, añade vendor\SDL3\lib\x64 al PATH de la sesión
       (el script imprime el comando al final).

    Es idempotente: vuelve a ejecutarlo tras `cargo clean` para reponer la DLL.

.EXAMPLE
    .\scripts\setup-sdl3.ps1
.EXAMPLE
    .\scripts\setup-sdl3.ps1 -ZipPath C:\Descargas\SDL3-devel-3.4.22-VC.zip
#>
param(
    # Debe coincidir con la versión de cabeceras de sdl3-sys (ver Cargo.lock: sdl3-sys x.y.z+SDL-<versión>).
    [string]$Version = "3.4.22",
    [string]$ZipPath
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"   # Invoke-WebRequest es muy lento con barra de progreso

$root = Split-Path -Parent $PSScriptRoot
$vendor = Join-Path $root "vendor"
$libDir = Join-Path $vendor "SDL3\lib\x64"
New-Item -ItemType Directory -Force $libDir | Out-Null

$haveLib = (Test-Path (Join-Path $libDir "SDL3.lib")) -and (Test-Path (Join-Path $libDir "SDL3.dll"))

if ($ZipPath -or -not $haveLib) {
    if (-not $ZipPath) {
        $ZipPath = Join-Path $vendor "SDL3-devel-$Version-VC.zip"
        $url = "https://github.com/libsdl-org/SDL/releases/download/release-$Version/SDL3-devel-$Version-VC.zip"
        Write-Host "Descargando $url"
        Invoke-WebRequest -Uri $url -OutFile $ZipPath
    }

    $extract = Join-Path $vendor "sdl3-extract"
    if (Test-Path $extract) { Remove-Item -Recurse -Force $extract -Confirm:$false }
    Expand-Archive -Path $ZipPath -DestinationPath $extract

    # Estructura del zip: SDL3-<versión>\lib\x64\SDL3.lib y SDL3.dll
    $source = Get-ChildItem -Path $extract -Directory | Select-Object -First 1
    $x64 = Join-Path $source.FullName "lib\x64"
    foreach ($file in "SDL3.lib", "SDL3.dll") {
        $path = Join-Path $x64 $file
        if (-not (Test-Path $path)) { throw "No se encontró $file en el zip ($x64)" }
        Copy-Item $path $libDir -Force
    }
    Remove-Item -Recurse -Force $extract -Confirm:$false
    Write-Host "SDL3.lib y SDL3.dll instalados en $libDir"
} else {
    Write-Host "SDL3 ya está en $libDir (usa -ZipPath para reinstalar)"
}

$dll = Join-Path $libDir "SDL3.dll"
foreach ($dir in "target\debug", "target\release") {
    $target = Join-Path $root $dir
    New-Item -ItemType Directory -Force $target | Out-Null
    Copy-Item $dll $target -Force
}
Write-Host "SDL3.dll copiado a target\debug y target\release"
Write-Host "Para cargo test en esta sesión ejecuta:"
Write-Host "  `$env:PATH = `"$libDir;`$env:PATH`""
