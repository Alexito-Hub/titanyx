<#
.SYNOPSIS
    Abre el runner con el núcleo de prueba (sin ROMs) para comprobar
    vídeo, audio, mando/teclado y rendimiento.

.DESCRIPTION
    Qué deberías ver y oír:
      - Degradado animado con un cuadrado blanco y un tono de 440 Hz.
      - Cruceta del mando o flechas: mueven el cuadrado.
      - A (o tecla X): tono a 880 Hz.   B (o tecla Z): silencio.
      - Esc o cerrar la ventana: salir.
    Cada 5 s el runner escribe fps, coste por frame y nivel de la cola de audio.

.EXAMPLE
    .\scripts\run-testcore.ps1
.EXAMPLE
    .\scripts\run-testcore.ps1 -Seconds 15 -Release
#>
param(
    # 0 = hasta que cierres la ventana.
    [double]$Seconds = 0,
    [switch]$Release,
    [switch]$Fullscreen
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$profileDir = if ($Release) { "release" } else { "debug" }
$cargoArgs = @("build", "-p", "auralix-testcore", "-p", "auralix-runner")
if ($Release) { $cargoArgs += "--release" }

Push-Location $root
try {
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) { throw "cargo build falló" }
} finally {
    Pop-Location
}

$bin = Join-Path $root "target\$profileDir"
if (-not (Test-Path (Join-Path $bin "SDL3.dll"))) {
    throw "Falta SDL3.dll en $bin. Ejecuta antes .\scripts\setup-sdl3.ps1"
}

$work = Join-Path $env:TEMP "auralix-testcore"
New-Item -ItemType Directory -Force $work | Out-Null
Set-Content -Path (Join-Path $work "dummy.test") -Value "AURALIX" -NoNewline

$spec = [ordered]@{
    core_path   = (Join-Path $bin "auralix_testcore.dll")
    rom_path    = (Join-Path $work "dummy.test")
    system_dir  = $work
    save_dir    = (Join-Path $work "saves")
    socket_name = "testcore"
    fullscreen  = [bool]$Fullscreen
}
$specPath = Join-Path $work "spec.json"
$spec | ConvertTo-Json | Set-Content -Path $specPath -Encoding UTF8

if ($Seconds -gt 0) { $env:AURALIX_EXIT_AFTER_SECS = "$Seconds" }
try {
    & (Join-Path $bin "auralix-runner.exe") "@$specPath"
} finally {
    Remove-Item Env:\AURALIX_EXIT_AFTER_SECS -ErrorAction SilentlyContinue
}
