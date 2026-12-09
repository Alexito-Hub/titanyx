# Plugins de Auralix: diseño

## 1. Objetivo y límites

Los plugins amplían Auralix sin recompilarlo. Hay tres tipos:

| Tipo | Qué aporta | Ejemplo |
|---|---|---|
| `theme` | Colores, paleta de cada consola y radios de esquina | «Tema claro», «Alto contraste» |
| `homebrew-catalog` | Lista de juegos **con licencia que permite su descarga** | Juegos homebrew de NES y GBA publicados por sus autores |
| `metadata-source` | Activa y configura una fuente de carátulas y fichas | ScreenScraper o IGDB con la cuenta del usuario |

Fuera de alcance, sin excepciones: catálogos o *scrapers* de juegos
comerciales, BIOS o firmwares, aunque la web de origen «parezca segura». El
validador y la revisión humana lo rechazan (ver §5).

## 2. Decisión principal: los plugins son datos, no código

Un plugin v1 es **un único fichero `plugin.toml`**: no lleva imágenes ni otros recursos.
Nunca ejecuta código. Motivos:

1. **Seguridad.** En una app pública no se puede auditar código arbitrario de
   terceros, y un plugin con código podría leer ficheros, minar o filtrar
   credenciales. Un plugin de datos no puede hacer nada de eso.
2. **Memoria.** No hay runtime de scripts ni WASM residente: cargar un
   plugin es parsear unos KB.
3. **Control de lo que se descarga.** Si un plugin pudiera hacer peticiones
   arbitrarias, sería trivial convertirlo en un scraper de juegos. Con datos
   declarativos, cada URL descargable está escrita en el manifiesto y pasa
   por validación y revisión.

Las fuentes de metadatos (ScreenScraper, IGDB, libretro-thumbnails) son
**código del propio Auralix**: el plugin solo las activa y elige opciones.

> **v2 (futuro, opcional):** proveedores de metadatos como componentes WASM
> sin acceso a disco y con red limitada a los hosts que declare el
> manifiesto. Solo se abrirá a metadatos, nunca a descargas.

## 3. Formato del manifiesto (`plugin.toml`)

```toml
id = "org.ejemplo.homebrew-nes"     # [a-z0-9.-], único en el registro
name = "Homebrew NES de Ejemplo"
version = "1.2.0"                   # semver
authors = ["Ejemplo Studio"]
description = "Juegos libres de NES publicados por sus autores."
min-auralix = "0.1"                 # requisito semver sobre la versión de Auralix

[homebrew-catalog]
# Solo se aceptan descargas desde estos hosts (HTTPS).
allowed-hosts = ["ejemplo.itch.io", "github.com", "objects.githubusercontent.com"]

[[homebrew-catalog.games]]
title = "Aventura Libre"
system = "nes"
author = "Ejemplo Studio"
homepage = "https://ejemplo.itch.io/aventura-libre"
license = { spdx = "CC-BY-4.0" }
# o bien: license = { author-permission = "https://ejemplo.itch.io/aventura-libre#licencia" }
download = { url = "https://github.com/ejemplo/aventura/releases/download/v1.0/aventura.nes", sha256 = "…64 hex…", size = 40976 }
```

Tema:

```toml
[theme]
accent = "#2FD3C5"
background = "#0E1016"
surface = "#1A1E29"
text = "#EEF1F6"
muted = "#8C95A8"
corner-radius = 30
[theme.tiles]
snes = ["#8B7CF6", "#4534B8"]       # degradado de la tarjeta: arriba y abajo
```

Fuente de metadatos:

```toml
[metadata-source]
provider = "screenscraper"          # screenscraper | igdb | libretro-thumbnails
media = ["box-2d", "screenshot", "description"]
```

Las credenciales (usuario de ScreenScraper o claves de IGDB) **no van nunca en
el plugin**: las introduce el usuario en Ajustes y se guardan solo en su equipo.

## 4. Validación automática (`auralix-plugins::validate`)

La ejecutan el CI del registro (antes de publicar) **y** el cliente (antes de
instalar). Rechaza el plugin si:

| Regla | Por qué |
|---|---|
| `id` fuera de `[a-z0-9.-]` o `version` no semver | Identificación inequívoca |
| URL de descarga sin HTTPS, o host fuera de `allowed-hosts` | Origen conocido y cifrado |
| `sha256` ausente o mal formado | Integridad: el cliente verifica cada byte |
| `size` > 512 MiB o la extensión no es la de una ROM del sistema | Nada de ejecutables, instaladores ni discos de otro sistema |
| `system` desconocido | Debe existir en Auralix |
| Licencia fuera de la lista SPDX permitida y sin `author-permission` | Solo contenido redistribuible |
| Tema con colores mal formados | Evita temas rotos |

La lista SPDX permitida se limita a licencias libres o de redistribución:
CC0, CC-BY, CC-BY-SA, MIT, Apache-2.0, BSD, GPL, LGPL, MPL y Zlib.

## 5. Revisión humana y retirada

- **Publicación por PR** en un repositorio público del registro. El CI pasa el
  validador y una persona revisa la página `homepage` de cada juego para
  confirmar que el autor permite la descarga.
- **Retirada:** el índice tiene una lista `revoked` (`id@versión`). El cliente
  desactiva y oculta esos plugins y no los vuelve a descargar. Cualquier aviso
  de copyright se atiende retirando el plugin del índice.

## 6. Registro en Cloudflare

```
GitHub (repo del registro)          Cloudflare
 ├─ plugins/<id>/plugin.toml  ──CI──▶ R2 bucket "auralix-plugins"
 └─ CI: validar → empaquetar →         ├─ index.json
        sha256 → firmar índice         ├─ index.json.sig     (ed25519)
        → subir con wrangler           └─ plugins/<id>-<ver>.toml
                                     Worker (registry.<dominio>)
                                       └─ solo GET de esos objetos,
                                          caché larga e inmutable para cada plugin versionado,
                                          sin registro de IPs propio
```

- **Firma:** el índice se firma con una clave ed25519 que solo vive en los
  secretos del CI. El cliente trae incrustadas las claves públicas de
  confianza, con identificador para poder rotarlas. Un índice sin firma
  válida se descarta entero.
- **Integridad de cada plugin:** el índice incluye el `sha256` de cada `plugin.toml` publicado
  y el cliente lo verifica antes de abrirlo.
- **Coste:** R2 no cobra la salida de datos y un índice de unos KB con
  archivos pequeños cabe en el plan gratuito.
- **Solo el registro oficial** puede instalar catálogos de juegos. Los
  registros de terceros, si algún día se permiten, quedarán limitados a temas.

## 7. Cliente (launcher)

- Nuevo acceso «Plugins» en el inicio, con las pestañas Explorar, Instalados y
  Actualizaciones.
- Instalar un plugin sigue estos pasos:
  1. Descargar el índice y verificar su firma.
  2. Descargar el `plugin.toml` publicado y verificar su `sha256`.
  3. Validar el manifiesto.
  4. Guardarlo en `data/plugins/<id>/`.
- Catálogo homebrew: el usuario elige juegos. Cada descarga pasa por la misma
  canalización del instalador (streaming, `sha256`, escritura atómica) y va a
  `data/homebrew/<id>/<sistema>/`. Esa carpeta se añade a la Biblioteca, que la
  escanea como cualquier otra.
- El índice se consulta al abrir la pantalla Plugins y como mucho una vez al
  día. No hay telemetría.

## 8. Estado

| Pieza | Estado |
|---|---|
| Formato y validador (`crates/auralix-plugins`) | Implementado y con tests |
| Verificación de índice firmado (ed25519) y lista `revoked` | Implementado y con tests |
| Herramienta del CI `auralix-registry` (validate, index, keygen, sign) | Implementada y probada |
| Registro oficial en Cloudflare | **Desplegado**: Worker `auralix-plugins-registry` + bucket R2 `auralix-plugins`, índice firmado con la clave `auralix-2026` |
| Publicación (`registry/publish.ps1`) | Valida, genera el índice, lo firma y lo sube a R2 |
| Almacén local verificado (`store`): sha256, id y versión del índice, compatibilidad, escritura atómica | Implementado y con tests |
| Pantalla Plugins (Explorar / Instalados), temas en caliente, catálogos homebrew con descarga verificada | Implementada y probada con un registro local firmado |
| Retirada automática de plugins revocados al leer el índice | Implementada |
| Repositorio del registro con CI (revisión por PR, firma con secreto) | Pendiente: hoy se publica a mano con `publish.ps1` |

## 9. Probar con un registro local (solo builds de depuración)

```powershell
cargo run -p auralix-plugins --bin auralix-registry -- index registry/plugins $env:TEMP\devreg https://dev.local
```
```powershell
cargo run -p auralix-plugins --bin auralix-registry -- keygen dev $env:TEMP\devkey.txt
```
```powershell
cargo run -p auralix-plugins --bin auralix-registry -- sign $env:TEMP\devreg\index.json $env:TEMP\devkey.txt
```

Después abre `auralix` (debug) con estas variables:

- `AURALIX_DEV_REGISTRY` = la carpeta del registro (`$env:TEMP\devreg`).
- `AURALIX_DEV_REGISTRY_KEY` = `dev:<64 hex de la clave pública>`. `keygen`
  imprime la clave pública como lista de bytes; pásala a hexadecimal.

En las builds de release estas variables no tienen efecto: solo cuentan el
registro y las claves oficiales.
