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

    if (-not $SkipTests) {
        Write-Host "[1/5] Ejecutando pruebas del workspace..."
        $env:PATH = "$(Join-Path $Root 'vendor\SDL3\lib\x64');$env:PATH"
        cargo test --workspace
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

    Write-Host "[3/5] Sincronizando rama main y etiqueta $Tag..."
    git push origin main
    if ($LASTEXITCODE -ne 0) { throw "git push origin main falló" }

    $existingTag = git tag -l $Tag
    if (-not $existingTag) {
        git tag $Tag
        if ($LASTEXITCODE -ne 0) { throw "git tag $Tag falló" }
    }
    git push origin $Tag
    if ($LASTEXITCODE -ne 0) { throw "git push origin $Tag falló" }

    Write-Host "[4/5] Publicando GitHub Release $Tag en $Repo..."
    $prevPref = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    gh release view $Tag --repo $Repo *> $null
    $releaseExists = ($LASTEXITCODE -eq 0)
    $ErrorActionPreference = $prevPref
    if ($releaseExists) {
        gh release upload $Tag $Installer $Sums --repo $Repo --clobber
    } else {
        gh release create $Tag $Installer $Sums --repo $Repo --title "Titanyx $Tag" --generate-notes
    }
    if ($LASTEXITCODE -ne 0) { throw "No se pudo publicar la release $Tag" }

    if (-not $SkipPages) {
        Write-Host "[5/5] Actualizando rama gh-pages desde site/..."
        $Wt = Join-Path $env:TEMP ("titanyx-gh-pages-" + [guid]::NewGuid().ToString("N"))
        try {
            git worktree add --orphan -b gh-pages-publish $Wt | Out-Null
            if ($LASTEXITCODE -ne 0) { throw "No se pudo crear worktree temporal para gh-pages" }
            Copy-Item -Path (Join-Path $Root "site\*") -Destination $Wt -Recurse -Force
            New-Item -ItemType File -Path (Join-Path $Wt ".nojekyll") -Force | Out-Null
            git -C $Wt add -A
            git -C $Wt commit -m "Actualizar web de Titanyx ($Tag)" | Out-Null
            git -C $Wt push -u origin HEAD:gh-pages --force
            if ($LASTEXITCODE -ne 0) { throw "git push gh-pages falló" }
        } finally {
            git worktree remove --force $Wt 2>$null | Out-Null
            git branch -D gh-pages-publish 2>$null | Out-Null
            if (Test-Path $Wt) { Remove-Item -Recurse -Force $Wt -ErrorAction SilentlyContinue }
        }
    } else {
        Write-Host "[5/5] Actualización de gh-pages omitida (-SkipPages)"
    }

    Write-Host "Publicación completada para Titanyx $Tag."
} finally {
    Pop-Location
}
