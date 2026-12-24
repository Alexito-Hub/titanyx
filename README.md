# Titanyx

Frontend de emulación nativo en Rust, con interfaz de consola, pensado para
gastar poca memoria y manejarse al 100 % con mando o teclado.

🌐 **Web oficial y descargas:** <https://alexito-hub.github.io/titanyx/>

- **NES, SNES, GBA, Arcade y PlayStation 1** con núcleos libretro en un proceso
  aislado (`titanyx-runner`), estados guardados y overlays integrados.
- **PlayStation 2, GameCube, Wii, PlayStation 3 y PlayStation 4** también con
  núcleos dentro de Titanyx: mismos menús, mismos ajustes y ninguna ventana de
  otro programa.
- **Controles a tu gusto.** En **Ajustes → Controles** puedes asignar teclas
  y botones por consola y por jugador, con perfiles para hasta cuatro jugadores.
- **Bóveda de juegos («Mis juegos»):** importa ROMs, ISOs, PKGs o carpetas
  completas sin exponer rutas, con carátulas automáticas y limpieza segura.
- **Sistema de plugins externo (`.titanyx-plugin`):** temas, utilidades y
  proveedores de terceros viven totalmente fuera del binario principal y se
  instalan o desinstalan desde la pestaña **Plugins** cuando tú quieras.
- **Auto-actualización silenciosa desde GitHub Releases:** Titanyx verifica
  nuevas versiones al iniciar y desde **Configuración → Actualizaciones**,
  valida el `SHA-256` del instalador (`SHA256SUMS.txt`) y actualiza sin perder
  tus juegos, partidas ni ajustes.

Titanyx **no incluye ni descarga juegos, BIOS ni claves**. Para PlayStation 3,
Titanyx descarga el firmware oficial de Sony cuando corresponde; para PS2 debes
aportar tu propio volcado de BIOS.

## Instalación rápida (Windows)

Descarga el instalador `Titanyx-Setup-0.3.0.exe` desde la
[web oficial](https://alexito-hub.github.io/titanyx/) o desde
[GitHub Releases](https://github.com/Alexito-Hub/titanyx/releases/latest).

## Antes de actualizar a 0.3.0

- **PS2.** Guarda dentro del juego en la tarjeta de memoria antes de actualizar.
  Las tarjetas y la BIOS se conservan. Los estados de «Continuar» del antiguo
  PCSX2 externo son incompatibles con el nuevo núcleo.
- **Compatibilidad experimental.** GameCube se ha probado con un programa de
  prueba. Queda por verificar el funcionamiento con juegos reales en GameCube,
  Wii, PS3 y PS4. PS3 requiere el firmware oficial.

## Compilar desde código fuente (Windows)

1. Instala el runtime SDL3, sin CMake:

   ```powershell
   .\scripts\setup-sdl3.ps1
   ```

2. Compila y ejecuta las pruebas:

   ```powershell
   $env:PATH = "$PWD\vendor\SDL3\lib\x64;$env:PATH"
   cargo build --locked -p titanyx-testcore
   cargo test --workspace --locked
   ```

3. Genera el instalador completo (`dist\Titanyx-Setup-<versión>.exe` y
   `dist\SHA256SUMS.txt`, requiere Inno Setup 6):

   ```powershell
   .\scripts\build-release.ps1
   ```

## Publicación automática y manual en un paso

- **Desde GitHub Actions** (cuando los runners están habilitados en tu cuenta):
  - Cada `git push` a `main` que modifica `site/` despliega la web en GitHub Pages mediante [`.github/workflows/pages.yml`](.github/workflows/pages.yml).
  - Al subir una etiqueta nueva `v<versión>` que coincida con `Cargo.toml`, [release.yml](.github/workflows/release.yml) compila el núcleo de prueba, ejecuta las pruebas, empaqueta el instalador con Inno Setup 6 y publica el instalador y `SHA256SUMS.txt` en GitHub Releases.
- **Desde tu PC en un solo comando** (sin depender de GitHub Actions):

  ```powershell
  .\scripts\publish-release.ps1
  ```

  Ejecuta el script desde `main` con los cambios confirmados y una versión nueva en
  `Cargo.toml` y `Cargo.lock`. El script prueba, compila y sube `main`, crea la
  etiqueta y la versión en GitHub con el instalador y `SHA256SUMS.txt`, y actualiza
  la rama `gh-pages` desde `site/`. Requiere GitHub CLI con acceso al repositorio.

## Documentación

| Documento | Para qué |
|---|---|
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Arquitectura completa |
| [docs/PLUGINS.md](docs/PLUGINS.md) | Formato `.titanyx-plugin` y aislamiento |

## Licencia

GPL-3.0-or-later, porque la mayoría de los núcleos libretro son GPL.
