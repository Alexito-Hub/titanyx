# Titanyx: arquitectura

## 1. Un núcleo por consola

Todas las consolas corren igual: un núcleo libretro dentro de `titanyx-runner`,
sin ventanas ni ajustes de otros programas.

| Sistema | Núcleo | Cómo dibuja | Datos en `emulators/` |
|---|---|---|---|
| Arcade | `fbneo`, `mame2003_plus`, `mame` | CPU | — |
| NES / SNES / GBA | `mesen`, `snes9x`, `mgba` | CPU | — |
| PS1 | `pcsx_rearmed` | CPU; BIOS HLE incluida | — |
| PS2 | `pcsx2` (LRPS2) | OpenGL | `pcsx2/` (BIOS, tarjetas de memoria) |
| GameCube / Wii | `dolphin` | OpenGL | `dolphin-emu/Sys` |
| PS3 | `rpcs3` | Vulkan propio; entrega la imagen en memoria | `rpcs3/`, `PS3UPDAT.PUP` |
| PS4 | `shadps4` (experimental) | Vulkan propio; entrega la imagen en memoria | `shadPS4/` |

Los núcleos 3D reciben `emulators/` como carpeta «system» de libretro
(`Paths::core_system_dir`). Tiene la misma estructura que dejaban los
emuladores externos de las versiones hasta la 0.2.1, así que las BIOS, las
tarjetas de memoria y los juegos instalados siguen valiendo sin migrar nada.

## 2. Procesos

```
┌────────────────────── titanyx (launcher) ──────────────────────┐
│ UI egui (reactiva)          Catalog (SQLite WAL)               │
│ hilo "background": tokio current_thread → scraper              │
│ por partida: hilos game-watch e ipc-server                     │
└──────────┬─────────────────────────────────────▲───────────────┘
           │ socket local (postcard): control    │ memoria compartida:
           │                                     │ imagen, teclado, volumen
┌──────────▼─────────────────────────────────────┴───────────────┐
│ titanyx-runner: 1 núcleo libretro + SDL3 + OpenGL oculto       │
└────────────────────────────────────────────────────────────────┘
```

### Sesión de juego (`titanyx-launcher::session`)

1. El launcher crea el listener (named pipe `titanyx-<pid>-<n>.sock`) **antes**
   de lanzar el proceso, así que no hay carrera. El hilo `ipc-server` acepta
   con sondeo no bloqueante (máx. 20 s, o hasta que el proceso muera) y reenvía
   `FromRunner` a la UI. `GameSession::send` manda `ToRunner` (pausa, reset,
   savestates, salir).
2. El hilo `game-watch` sondea `try_wait` cada 250 ms y emite
   `SessionEvent::Exited`. Cada evento llama a `ctx.request_repaint()` para
   que egui, que solo repinta cuando hay eventos, se entere aunque no haya
   input. Al salir, la UI reanuda el scraper.

### Dibujo por GPU (`titanyx-runner::gpu`)

- El núcleo dibuja en un framebuffer de Titanyx, en una ventana SDL que nunca
  se muestra. Se pide OpenGL 4.6 y se baja hasta lo que exige el núcleo.
- Al acabar cada frame, la GPU copia la imagen a un búfer (la endereza, la
  reduce si pasa de 1920×1440 y quita el alfa) que se lee en el siguiente. La
  CPU no espera a la GPU: 0,65 ms por frame a 1280×896 en una Iris Xe.
- Los núcleos recuerdan lo que dejan enlazado en el contexto: todo lo que se
  toca ahí se guarda y se restaura (`SavedState`).
- Los que piden Vulkan o Direct3D se rechazan y prueban con otra cosa. Por eso
  `options.rs` fija `pcsx2_renderer=OpenGL`.

### Hilos de los núcleos

La sesión libretro vive en un `thread_local` del hilo de emulación, con dos
excepciones que deben responder desde **cualquier** hilo: los mandos y la
vibración (`InputSource`). Dolphin los lee desde su hilo de CPU; sin esto,
ningún botón funciona. El hilo de emulación tiene 32 MiB de pila porque
algunos núcleos no caben en el MiB que da Windows.

### Opciones de los núcleos (`titanyx-launcher::options`)

Traduce los ajustes de Titanyx a las opciones de cada núcleo. Para ver qué
admite uno, lanza una partida con `RUST_LOG=opciones=debug` y mira
`runner.log`.

## 3. Crates

| Crate | Responsabilidad | Depende de |
|---|---|---|
| `titanyx-libretro` | FFI escrito a mano, `Core` (carga, run, savestates), callbacks en `thread_local`, mandos legibles desde cualquier hilo | libloading, memmap2 |
| `titanyx-input` | SDL3 Gamepad → RetroPad con los botones del usuario, hotplug, puertos estables | ipc, libretro, sdl3 |
| `titanyx-ipc` | `LaunchSpec`, `ToRunner`/`FromRunner`, framing u32+postcard, vocabulario de los controles (`controls`) | interprocess |
| `titanyx-library` | SQLite, escaneo incremental, CRC32+SHA-1 en streaming | rusqlite, walkdir |
| `titanyx-scraper` | Cola acotada, semáforo, rate-limit, descarga en streaming | tokio, reqwest, governor |
| `titanyx-launcher` | `System` → núcleo y opciones, BIOS y datos de cada consola, sesiones, IPC (servidor) | ipc, installer, interprocess |
| `apps/titanyx` | UI, orquestación | todos menos libretro/input |
| `apps/titanyx-runner` | Bucle de emulación, dibujo por GPU, audio | libretro, input, ipc, sdl3, glow |

Regla: **el launcher nunca carga un núcleo** (SDL solo se usa un instante, para sondear mandos), y el runner
nunca enlaza tokio, reqwest ni egui. Cada binario solo carga lo que usa.

## 4. Presupuesto de memoria

| Técnica | Dónde |
|---|---|
| ROM mapeada con `mmap` si el núcleo no pide `need_fullpath` | `Core::load_game` |
| Un único buffer de frame reutilizado; audio en `Vec` reutilizado | runner `Shared`, `Session.audio` |
| Hash con buffer fijo de 64 KiB (una ISO de 4 GB no entra en RAM) | `library::hash_file` |
| Catálogo en SQLite con `cache_size` de 2 MiB y páginas de 200 filas | `Catalog` |
| Cola del scraper acotada (64) + 3 descargas a la vez + lotes de 32 | `titanyx-scraper`, `background.rs` |
| Imágenes escritas a disco en streaming (`.part` → rename) | `download_to` |
| Carátulas: LRU de 128 texturas de 128 px; se vacía al lanzar un juego | `thumbnails.rs` |
| Scraper en pausa mientras se juega (se reanuda al detectar el cierre) | `background.rs`, `session.rs` |
| tokio `current_thread` (sin pool de N hilos) | `background.rs` |
| mimalloc como allocator global (menos fragmentación) | ambos `main.rs` |
| reqwest con `native-tls` (SChannel en Windows): sin aws-lc ni CMake | `Cargo.toml` |

## 5. Scraping: alcance

El scraper obtiene **metadatos y carátulas**: libretro-thumbnails hoy;
ScreenScraper e IGDB después, con credenciales del usuario y nunca
embebidas en el binario. Identifica cada juego por CRC32/SHA-1 contra las DAT
de `libretro-database` (No-Intro/Redump). **No descarga ROMs ni BIOS**: el
usuario aporta sus propios volcados. En un proyecto público, descargar ROMs
lo expondría a retiradas (DMCA) y a perder el hosting.

## 6. Licencias

- La mayoría de núcleos son GPL; algunos (`snes9x`, `genesis_plus_gx`, FBNeo)
  son **no comerciales**. El frontend es GPL-3.0-or-later.
- No se redistribuyen núcleos dentro del binario: se descargan del buildbot
  oficial (`buildbot.libretro.com/nightly/<os>/<arch>/latest/`) al primer uso.

## 7. Hoja de ruta

1. **De principio a fin:** probar SNES/GBA en el runner con un núcleo del buildbot.
2. **Sincronía A/V** en el runner: ajustar el ritmo según `queued_bytes()` de SDL.
3. **Gestor de núcleos:** descarga desde el buildbot con verificación.
4. **Matcher DAT** (No-Intro/Redump) → títulos canónicos → mejores carátulas.
5. ~~Mandos para Dolphin~~: resuelto con los controles propios.
6. **UI de TV** navegable con mando.

## 8. Compilar en Windows sin CMake

```powershell
.\scripts\setup-sdl3.ps1        # descarga SDL3-devel-3.4.22-VC.zip (oficial) e instala lib + dll
cargo build --workspace
$env:PATH = "$PWD\vendor\SDL3\lib\x64;$env:PATH"   # solo para cargo test
cargo test --workspace
```

- `.cargo/config.toml` añade `vendor/SDL3/lib/x64` a la búsqueda del
  enlazador, donde está `SDL3.lib` (librería de importación).
- `SDL3.dll` debe estar junto a `titanyx.exe` y `titanyx-runner.exe`; el
  script lo copia a `target\debug` y `target\release` (vuelve a ejecutarlo
  tras `cargo clean`).
- La versión de SDL3 debe ser igual o mayor que la de las cabeceras de
  `sdl3-sys` (`Cargo.lock`: `sdl3-sys 0.7.4+SDL-3.4.22`).
- Requisitos: Rust ≥ 1.95 y MSVC Build Tools.

## 9. Verificación sin ROMs

`titanyx-testcore` es un núcleo libretro propio (cdylib): degradado animado
320×240 XRGB8888, tono de 48 kHz, cuadrado movido por la cruceta y
savestates de 16 bytes. Permite probar todo el frontend sin juegos.

| Prueba | Comando | Qué cubre |
|---|---|---|
| Host libretro (automática) | `cargo build -p titanyx-testcore` y `cargo test -p titanyx-libretro` | Carga FFI, vídeo, audio, input, savestates, un núcleo por proceso |
| IPC real | `cargo test -p titanyx-launcher --test runner_ipc -- --ignored` | Listener, conexión, `Started`, `SaveState`, `Quit`, código de salida |
| Núcleo real | `cargo run -p titanyx-launcher --example probar_nucleo -- …` | Lanza un núcleo por la vía de la app, pulsa botones y guarda capturas |
| Visual/manual | `.\scripts\run-testcore.ps1` | Ventana, sonido, mando o teclado (flechas, Z/X, Enter, Esc) |

Medido el 2026-12-09 (debug, Windows 11, ventana):

- **Ritmo:** 59,7–60,2 fps con objetivo de 60.
- **Coste por frame** (`retro_run` + conversión): 0,5–1,2 ms de media, con picos de 1,9 ms
  (hay un pico de 44 ms solo durante el arranque).
- **Cola de audio:** estable entre 7 y 27 ms, sin cortes tras el arranque.
- **RAM del runner:** 66 MiB de working set y 58 MiB privada, con 21 hilos, casi
  todo del renderer de SDL y el driver gráfico.

El runner registra estas métricas cada 5 s (`titanyx_runner::stats`). La
variable `TITANYX_EXIT_AFTER_SECS` lo cierra solo, para pruebas automáticas.

## 10. Biblioteca: cómo entran los juegos

Titanyx no descarga juegos. El usuario añade las carpetas donde guarda los
suyos, ya sea con **Biblioteca → Añadir carpeta…** o con
`titanyx --add-folder <ruta>` (lo opuesto es `--remove-folder`).

**Escaneo** (hilo `library-scan`, con conexión SQLite propia):

- Se lanza al abrir el launcher, al añadir una carpeta y con «Reescanear».
- Es incremental. Un fichero con la misma ruta, tamaño y mtime no se vuelve a
  leer. Lo que desaparece del disco sale del catálogo (barrido por `seen_scan`).
- Los cambios se guardan cada 200 juegos, así que la UI muestra el progreso
  mientras avanza.
- Solo se hashean (CRC32 y SHA-1) los ficheros de hasta 64 MiB. Las imágenes
  de disco se identifican por su cabecera.

**Detección del sistema** (`titanyx-launcher::detect`, de más a menos fiable):

| Prueba | Sistema |
|---|---|
| `<juego>/PS3_GAME/USRDIR/EBOOT.BIN`; título de `PARAM.SFO` | PS3 |
| `<juego>/eboot.bin` + `sce_sys/param.sfo` | PS4 instalado |
| `.sfc .smc .fig .swc` / `.nes .fds .unf` / `.gba` | SNES / NES / GBA |
| `.gcm` / `.wbfs .wad` / `.pbp` | GameCube / Wii / PS1 |
| `.rvz .wia`: `disc_type` de la cabecera WIA | GameCube o Wii |
| ISO/BIN raw: `SYSTEM.CNF` con `BOOT2` o `BOOT`, o bien `PS3_DISC.SFB` | PS2, PS1 o PS3 |
| ISO: número mágico en 0x18 / 0x1C | Wii / GameCube |
| `.chd`: primera etiqueta de metadatos (`DVD ` o `CHT2`) | PS2 o PS1 |
| `.cue`: analiza su primera pista; sus `.bin` no se catalogan aparte | PS1 o PS2 |
| `.zip .7z` | Arcade (romsets de FBNeo) |
| Si no hay veredicto: nombre de carpeta (`PS2`, `GameCube`, `Arcade`…) | — |

Limitaciones conocidas:

- **PS4:** los `.pkg` no se catalogan; hay que cargar la carpeta del juego.
- **Ficheros ambiguos:** un `.iso` o `.chd` sin cabecera reconocible ni carpeta
  con nombre de sistema no se cataloga.
- **Juegos en `.zip`:** un `.zip` que contenga un juego de cartucho se trata
  como arcade.

## 11. Interfaz e instalación automática

**Interfaz** (`apps/titanyx/src/ui`), de estilo consola y diseño propio, sin
recursos ni marcas de terceros:

- **Ventana sin marco del sistema.** La barra de título es propia: se
  arrastra, con doble clic maximiza y tiene reloj. Minimizar, maximizar y
  cerrar van en una cápsula; el botón de cerrar se vuelve rojo y su aspa gira
  al pasar el ratón.
- **Inicio:** las consolas en tarjetas grandes con degradado. La seleccionada
  crece y lleva un anillo animado. Un punto verde marca lo que ya está
  instalado y una flecha lo que se instalará. Debajo hay accesos directos
  (Biblioteca, Salir) y un pie con los botones del mando.
- **Pantalla de sistema:** tarjeta de instalación con progreso real, aviso de
  lo que debe aportar el usuario (BIOS o firmware) y cuadrícula de juegos con
  carátulas.
- **Navegación con mando o teclado.**
  - Mando (SDL3): cruceta o stick izquierdo para moverse, Sur (A/✕) para
    confirmar y Este (B/○) para volver, con repetición al mantener pulsado.
  - Teclado: flechas, Enter y Esc o Retroceso.
  - SDL se cierra mientras hay un juego abierto, para no competir por el mando.

**Instalación automática** (`titanyx-installer`, hilo `installs`). Al entrar en
un sistema, o al elegir un juego, se instala lo que falte:

| Sistema | Paquete | Origen oficial | Verificación |
|---|---|---|---|
| Todos | núcleo libretro | buildbot.libretro.com | HTTPS |
| PS2, GameCube / Wii | archivos de apoyo (`LRPS2.zip`, `Dolphin.zip`) | buildbot.libretro.com/assets | HTTPS |
| PS3 | firmware (`PS3UPDAT.PUP`) | servidor de actualizaciones de Sony | — |
| PS3, solo para instalar `.pkg` | RPCS3 | GitHub RPCS3/rpcs3-binaries-win | SHA-256 de GitHub |

Cómo funciona:

- Cada descarga se escribe en streaming en un fichero `.part` mientras se
  calcula su hash. Después se verifica y se extrae en `.staging-*`. Por último
  se sustituye la carpeta de un solo golpe; la versión anterior pasa a
  `<emulador>.anterior`.
- La extracción de `.zip` y `.7z` rechaza rutas con `..` o absolutas.
- Al arrancar se borran los restos de una instalación interrumpida.
- Las BIOS no se descargan nunca; la pantalla de cada sistema
  explica cómo obtenerlos legalmente.

Prueba real: `cargo test -p titanyx-installer --test real_install -- --ignored`
instala `pcsx_rearmed` y `dolphin` con sus archivos (unos 13 MB) en una
carpeta temporal.

## 12. Interfaz v2: escenario y fila de juegos

- **Identidad propia.**
  - **Fondo «aurora»:** bandas de luz animadas, teñidas con el color de la
    consola elegida.
  - **Tipografía:** Bahnschrift para títulos y Segoe UI para texto. Se cargan
    de Windows y no se distribuyen con Titanyx; en otros sistemas se usan las
    fuentes de egui.
  - **Formas:** marcos con chaflanes y botones inclinados.
- **Selector de consolas** (`ui/home.rs`), de izquierda a derecha:
  - Ficha de la consola: fabricante y año, nombre grande, juegos y emulador.
  - Carrusel en profundidad: la tarjeta central sobre un marco con chaflanes,
    con pedestal y haces de luz; las vecinas en penumbra, más pequeñas y
    desvaneciéndose.
  - Botón inclinado «Empezar a jugar», o «Instalar y entrar» si falta el
    emulador.
  - Chips de mando y biblioteca arriba a la izquierda; Biblioteca, Plugins y
    Salir arriba a la derecha.
- **Pantalla de juegos** (`ui/system.rs`):
  - Título del juego elegido encima de una fila de carátulas cuadradas.
  - La selección avanza hasta el 40 % del ancho y desde ahí se desplaza la fila.
  - Debajo, el botón «Jugar» con el nombre, tamaño y carpeta del fichero.
  - Sin carátula, cada juego muestra un degradado con su propio tono y la
    inicial como marca de agua.
- **Entrada.**
  - La navegación se lee solo en la primera pasada de egui, para que una
    pulsación no cuente dos veces cuando egui repite el frame.
  - `TITANYX_NO_GAMEPAD=1` desactiva el mando, para pruebas automáticas con
    teclado.
  - `RUST_LOG=titanyx=debug` registra cada acción de navegación.
