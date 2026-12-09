# AGENTS.md: guía para agentes de IA que trabajen en Auralix

Lee esto entero antes de tocar el código. Después:

- [docs/HANDOFF.md](docs/HANDOFF.md): estado actual, problemas conocidos y
  tareas pendientes por prioridad.
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): diseño completo.
- [docs/PLUGINS.md](docs/PLUGINS.md): plugins y registro.

## Qué es

Auralix es un frontend de emulación **nativo en Rust**, **público** y
**ligero en RAM**, para Windows primero.

- **libretro:** Arcade, NES, SNES, GBA y PS1 se ejecutan con núcleos libretro
  cargados por FFI en un proceso aparte (`auralix-runner`).
- **Emuladores standalone:** PS2, GameCube/Wii, PS3 y PS4 se lanzan como
  procesos hijo (PCSX2, Dolphin, RPCS3, shadPS4).
- **Launcher:** interfaz de consola hecha con egui. Instala solo lo que falta,
  desde fuentes oficiales.

## Reglas que no se negocian

1. **Nunca descargar juegos, BIOS ni firmwares con copyright.** Ni con
   scrapers, ni con plugins, ni desde «webs seguras no oficiales». Los juegos
   los aporta el usuario. Solo se descarga contenido cuya licencia lo permite
   (homebrew libre, o con permiso escrito del autor) y siempre verificado con
   SHA-256. Si te piden otra cosa, explica por qué no y ofrece la alternativa
   legítima.
2. **Los plugins son datos, nunca código.** Un plugin es un `plugin.toml`. No
   añadas scripts, WASM con red libre ni URLs que no estén declaradas.
   Detalles en `docs/PLUGINS.md`.
3. **Todo lo que se descarga se verifica:** HTTPS, SHA-256 cuando la fuente lo
   publica, escritura atómica (`.part` → rename) y extracción protegida contra
   rutas maliciosas.
4. **Ningún secreto en el repositorio.**
   - La clave privada de firma del registro vive en
     `%USERPROFILE%\.auralix\registry-signing-key.txt`.
   - `.gitignore` excluye `clave*.txt`, `*.key`, `/out`, `/vendor` y las ROMs.
5. **Un núcleo libretro por proceso.** El runner es efímero: cuando se cierra,
   el sistema operativo recupera toda la memoria. El launcher nunca carga un
   núcleo.
6. **Español** en la interfaz, la documentación, los comentarios y los
   mensajes al usuario. Los identificadores del código van en inglés.
7. **Diseño propio.** La interfaz es «estilo consola», pero no copia la de
   Nintendo ni la de nadie: sin logotipos, sonidos ni recursos de terceros.
8. **Memoria acotada.** Nada crece con el tamaño de la biblioteca:
   - Catálogo en SQLite, consultado por páginas.
   - Hash en streaming.
   - Carátulas en una caché LRU.
   - Colas con capacidad fija.
   - Un runtime tokio `current_thread` por servicio.

## Mapa del código

| Ruta | Qué hay |
|---|---|
| `crates/auralix-libretro` | FFI de libretro escrito a mano (`ffi.rs`), `Core` con carga, frames y savestates, callbacks en `thread_local` |
| `crates/auralix-testcore` | Núcleo libretro sintético (cdylib) para probar sin ROMs |
| `crates/auralix-input` | Mandos SDL3 → RetroPad, teclado como mando |
| `crates/auralix-ipc` | Mensajes launcher ⇄ runner (postcard sobre socket local) |
| `crates/auralix-library` | Catálogo SQLite: carpetas, escaneo incremental, migraciones |
| `crates/auralix-launcher` | `System` → backend, detección de sistema (`detect.rs`), sesiones y servidor IPC (`session.rs`), configuración de PCSX2 |
| `crates/auralix-installer` | Instala núcleos y emuladores desde sus fuentes oficiales; descarga verificada |
| `crates/auralix-scraper` | Carátulas de libretro-thumbnails con memoria acotada |
| `crates/auralix-plugins` | Formato y validación de plugins, almacén local, índice firmado ed25519, herramienta `auralix-registry` |
| `apps/auralix` | Launcher: `main.rs` (estado y lógica), `ui/` (pantallas), `nav.rs`, servicios en hilos (`scanner`, `installs`, `plugins`, `background`) |
| `apps/auralix-runner` | Proceso que ejecuta un núcleo: SDL3, vídeo por software, audio, métricas |
| `registry/` | Plugins del registro, Worker de Cloudflare, `publish.ps1` |
| `scripts/` | `setup-sdl3.ps1`, `run-testcore.ps1`, `capture-window.ps1` |

## Comandos

Desde la raíz del workspace, en PowerShell:

```powershell
.\scripts\setup-sdl3.ps1
```
Solo la primera vez, o tras `cargo clean`: instala SDL3 sin CMake.

```powershell
cargo build --workspace --all-targets
```

```powershell
$env:PATH = "$PWD\vendor\SDL3\lib\x64;$env:PATH"
```
Necesario antes de `cargo test` en cada terminal nueva.

```powershell
cargo test --workspace
```

Tests que no corren por defecto: abren ventanas, usan la red o el hardware.

```powershell
cargo test -p auralix-launcher --test runner_ipc -- --ignored
```

```powershell
cargo test -p auralix-launcher --test controllers -- --ignored --nocapture
```

```powershell
cargo test -p auralix-installer --test real_install -- --ignored --nocapture
```

Ver la interfaz. El script guarda un PNG solo de la ventana, con el mando
desactivado:

```powershell
.\scripts\capture-window.ps1 -Out $env:TEMP\captura.png -Keys "{RIGHT}","{ENTER}"
```

Probar el runner sin ROMs:

```powershell
.\scripts\run-testcore.ps1
```

**Definición de terminado** para cualquier cambio:
- `cargo build --workspace --all-targets` sin errores ni avisos;
- `cargo test --workspace` en verde;
- si toca la interfaz, una captura revisada con `capture-window.ps1`.

## Trampas conocidas (ya nos costaron tiempo)

- **egui 0.38.**
  - El trait `App` usa `logic()` y `ui()`, no `update()`.
  - Los paneles son `egui::Panel::top/left/bottom(...).show(ui, …)`.
  - `Id::new` está obsoleto: usa `Id::unique`. `TextureHandle::size_vec2` pasa
    a ser `resolution_vec2`.
- **egui repite pasadas.** Con `request_discard` llega la misma entrada dos
  veces. La navegación solo se lee si `ctx.current_pass_index() == 0` (en
  `main.rs::navigation`).
- **NaN en colores.** `gamma_multiply(NaN)` provoca un pánico. Acota antes de
  `powf` (`sin(π)` puede dar un negativo minúsculo).
- **PowerShell 5.1.**
  - Rompe las comillas de un JSON pasado como argumento a un `.exe`. El runner
    acepta `@spec.json`.
  - Los `.ps1` con tildes deben guardarse en UTF-8 **con BOM**.
  - `$PSScriptRoot` no existe en los valores por defecto de `param`.
- **Python de Microsoft Store.** No puede abrir ficheros de
  `AppData\Roaming`. Copia la base de datos a `%TEMP%` para inspeccionarla.
- **SDL3.** El launcher solo puede inicializarlo en el hilo de la UI (el
  primero que lo inicializa). `controllers::detect()` y `nav.rs` dependen de
  ello.
- **Entradas fantasma en pruebas.** Si el usuario tiene un mando conectado, o
  Steam Input lo convierte en teclas, llegan pulsaciones que no son tuyas.
  Usa `AURALIX_NO_GAMEPAD=1` y comprueba con `RUST_LOG=auralix=debug`.
- **Edición 2024.** Se usa `#[unsafe(no_mangle)]`, y `unsafe_op_in_unsafe_fn`
  está en `deny`. Documenta cada `unsafe` con `// SAFETY:`.
- **Variables de entorno de depuración.** Solo funcionan en builds debug:
  `AURALIX_DEV_REGISTRY` y `AURALIX_DEV_REGISTRY_KEY` (registro local),
  `AURALIX_EXIT_AFTER_SECS` (runner), `AURALIX_NO_GAMEPAD`.

## Infraestructura desplegada (no la rompas)

- **Registro de plugins:**
  `https://auralix-plugins-registry.alessandrovillogas02.workers.dev`.
  Es un Worker de Cloudflare `auralix-plugins-registry` delante del bucket R2
  `auralix-plugins`.
- **Clave pública oficial:** `auralix-2026`, en
  `crates/auralix-plugins/src/registry.rs` (`OFFICIAL_KEYS`).
  - Cambiarla sin volver a firmar deja a todos los clientes sin registro.
  - Para rotarla: añadir la clave nueva, publicar firmando con ella y retirar
    la antigua en una versión posterior.
- **Publicar:** `.\registry\publish.ps1` (necesita `npx wrangler@4 login`).
- **No hagas** despliegues, borrados en Cloudflare ni nada visible desde fuera
  sin pedírselo al usuario.
