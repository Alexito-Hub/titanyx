<#
.SYNOPSIS
    Publica el registro de plugins: valida, genera el índice, lo firma y sube todo a R2.

.DESCRIPTION
    Orden de subida: primero los plugins y al final index.json y su firma, para
    que ningún cliente vea un índice que apunte a ficheros aún no subidos.
    La clave privada nunca está en el repositorio (por defecto se lee de
    %USERPROFILE%\.auralix\registry-signing-key.txt).

.EXAMPLE
    .\registry\publish.ps1
#>
param(
    [string]$BaseUrl = "https://auralix-plugins-registry.alessandrovillogas02.workers.dev",
    [string]$KeyFile = (Join-Path $env:USERPROFILE ".auralix\registry-signing-key.txt"),
    [string]$Bucket = "auralix-plugins"
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$out = Join-Path $root "out\registry"
if (-not (Test-Path $KeyFile)) { throw "No se encuentra la clave de firma: $KeyFile" }

Push-Location $root
try {
    if (Test-Path $out) { Remove-Item -Recurse -Force $out -Confirm:$false }
    $env:AURALIX_INDEX_DATE = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
    cargo run --quiet -p auralix-plugins --bin auralix-registry -- index registry/plugins $out $BaseUrl
    if ($LASTEXITCODE -ne 0) { throw "El índice no se pudo generar (¿plugin no válido?)" }
    cargo run --quiet -p auralix-plugins --bin auralix-registry -- sign (Join-Path $out "index.json") $KeyFile
    if ($LASTEXITCODE -ne 0) { throw "No se pudo firmar el índice" }

    Push-Location (Join-Path $root "registry")
    try {
        foreach ($file in Get-ChildItem (Join-Path $out "plugins") -Filter *.toml) {
            npx --yes wrangler@4 r2 object put "$Bucket/plugins/$($file.Name)" --file $file.FullName --content-type "application/toml; charset=utf-8" --remote
            if ($LASTEXITCODE -ne 0) { throw "Falló la subida de $($file.Name)" }
        }
        npx --yes wrangler@4 r2 object put "$Bucket/index.json" --file (Join-Path $out "index.json") --content-type "application/json" --remote
        if ($LASTEXITCODE -ne 0) { throw "Falló la subida de index.json" }
        npx --yes wrangler@4 r2 object put "$Bucket/index.json.sig" --file (Join-Path $out "index.json.sig") --content-type "application/json" --remote
        if ($LASTEXITCODE -ne 0) { throw "Falló la subida de index.json.sig" }
    } finally {
        Pop-Location
    }
    Write-Host "Registro publicado en $BaseUrl"
} finally {
    Remove-Item Env:\AURALIX_INDEX_DATE -ErrorAction SilentlyContinue
    Pop-Location
}
