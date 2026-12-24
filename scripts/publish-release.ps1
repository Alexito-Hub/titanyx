<#
.SYNOPSIS
    Compila, prueba y publica una nueva versión de Titanyx en GitHub Releases
    (`Alexito-Hub/titanyx`) y actualiza la rama `gh-pages` desde `site/`.
#>
param(
    [switch]$SkipTests,
    [switch]$SkipPages
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$Repo = "Alexito-Hub/titanyx"

Push-Location $Root
try {
    $CargoToml = Get-Content (Join-Path $Root "Cargo.toml") -Raw
    if ($CargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
        $Version = $Matches[1]
    } else {
        throw "No se pudo leer la versión desde Cargo.toml"
    }
    $Tag = "v$Version"
    $branch = git branch --show-current
    $changes = git status --porcelain
    if ($LASTEXITCODE -or $branch -ne "main" -or $changes) {
        throw "Publica desde main con todos los cambios confirmados."
    }
    $commit = git rev-parse HEAD
    $existing = git ls-remote --refs origin "refs/tags/$Tag"
    if ($LASTEXITCODE) { throw "No se pudo consultar origin" }
    if ($existing -or (git tag -l $Tag)) { throw "La etiqueta $Tag ya existe. Incrementa la versión." }

    if (-not $SkipTests) {
        Write-Host "[1/5] Ejecutando pruebas del workspace..."
        $env:PATH = "$(Join-Path $Root 'vendor\SDL3\lib\x64');$env:PATH"
        cargo build --locked -p titanyx-testcore
        if ($LASTEXITCODE) { throw "No se pudo compilar titanyx-testcore" }
        cargo test --workspace --locked
        if ($LASTEXITCODE -ne 0) { throw "cargo test --workspace falló con código $LASTEXITCODE" }
    } else {
        Write-Host "[1/5] Pruebas omitidas (-SkipTests)"
    }

    Write-Host "[2/5] Generando instalador Titanyx-Setup-$Version.exe..."
    & (Join-Path $Root "scripts\build-release.ps1")

    $Installer = Join-Path $Root "dist\Titanyx-Setup-$Version.exe"
    $Sums = Join-Path $Root "dist\SHA256SUMS.txt"
    if (-not (Test-Path $Installer)) { throw "Falta $Installer" }
    if (-not (Test-Path $Sums)) { throw "Falta $Sums" }

    Write-Host "[3/5] Sincronizando rama main..."
    if ((git rev-parse HEAD) -ne $commit -or (git status --porcelain)) {
        throw "El código cambió durante la compilación."
    }
    git push origin main
    if ($LASTEXITCODE -ne 0) { throw "git push origin main falló" }

    Write-Host "[4/5] Publicando GitHub Release $Tag en $Repo..."
    gh release create $Tag $Installer $Sums --repo $Repo --target $commit --title "Titanyx $Tag" --generate-notes
    if ($LASTEXITCODE -ne 0) { throw "No se pudo publicar la release $Tag" }

    if (-not $SkipPages) {
        Write-Host "[5/5] Actualizando rama gh-pages desde site/..."
        $Wt = Join-Path $env:TEMP ("titanyx-gh-pages-" + [guid]::NewGuid().ToString("N"))
        try {
            git fetch origin gh-pages
            if ($LASTEXITCODE) { throw "No se pudo leer gh-pages" }
            git worktree add --detach $Wt FETCH_HEAD | Out-Null
            if ($LASTEXITCODE -ne 0) { throw "No se pudo crear worktree temporal para gh-pages" }
            Copy-Item -Path (Join-Path $Root "site\*") -Destination $Wt -Recurse -Force
            New-Item -ItemType File -Path (Join-Path $Wt ".nojekyll") -Force | Out-Null
            git -C $Wt add -A
            if ($LASTEXITCODE) { throw "No se pudo preparar el sitio" }
            if (git -C $Wt status --porcelain) {
                git -C $Wt commit -m "Actualizar web de Titanyx ($Tag)" | Out-Null
                if ($LASTEXITCODE) { throw "No se pudo confirmar el sitio" }
                git -C $Wt push origin HEAD:gh-pages
                if ($LASTEXITCODE) { throw "git push gh-pages falló" }
            }
        } finally {
            git worktree remove --force $Wt 2>$null | Out-Null
        }
    } else {
        Write-Host "[5/5] Actualización de gh-pages omitida (-SkipPages)"
    }

    Write-Host "Publicación completada para Titanyx $Tag."
} finally {
    Pop-Location
}
