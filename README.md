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

La descarga pública de Titanyx no contiene juegos, BIOS ni claves. Para
PlayStation 3, Titanyx puede descargar el firmware oficial de Sony.

## Instalación rápida (Windows)

Descarga el instalador `Titanyx-Setup-0.3.1.exe` desde la
[web oficial](https://alexito-hub.github.io/titanyx/) o desde
[GitHub Releases](https://github.com/Alexito-Hub/titanyx/releases/latest).

### Preparación automática

El instalador interactivo ofrece dos opciones marcadas de forma predeterminada.

- **Importar archivos propios.** Busca la carpeta `Titanyx-BIOS` junto al
  instalador y en Documentos del usuario, incluso si está sincronizado. También
  revisa las carpetas habituales de PCSX2, RetroArch y shadPS4. Conserva los
  archivos existentes. Puedes volver a ejecutar el instalador para importar más.
- **Descargar el firmware de PS3.** Si falta, descarga la
  [versión 4.93 de Sony](https://www.playstation.com/es-es/support/hardware/ps3/system-software/)
  (206 MB), comprueba su SHA-256 y deja el paquete preparado para el primer
  arranque del núcleo. Sin conexión puedes continuar y reintentar al abrir PS3.

Las actualizaciones silenciosas omiten ambos pasos. Para pasar tus archivos
entre equipos, conserva esta estructura en tu USB o en Documentos.

| Dentro de `Titanyx-BIOS` | Archivos que puedes aportar |
|---|---|
| `ps2/` | Tu [BIOS de PS2](https://pcsx2.net/docs/setup/bios/) sin comprimir, de 4 u 8 MiB, en formato `.bin`, `.rom` o `.rom0` |
| `sys_modules/` | Tus módulos de [shadPS4](https://github.com/shadps4-emu/shadPS4#firmware-files) en formato ELF, con nombre `libSce*.sprx` |
| Carpeta principal | `scph1001.bin`, `scph5500.bin`, `scph5501.bin`, `scph5502.bin`, `gba_bios.bin` o `neogeo.zip` |

Conserva tus archivos en privado. Titanyx no los sube a GitHub. Las
actualizaciones de consola `PS4UPDATE.PUP` y `PS5UPDATE.PUP` no son compatibles.

## Si vienes de una versión anterior a 0.3.0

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
