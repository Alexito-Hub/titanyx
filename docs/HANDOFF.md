# Traspaso: estado de Titanyx y tareas pendientes

Actualizado el 24 de diciembre de 2026. Los comandos de compilación y publicación
están en el [README](../README.md).

## 1. Entorno de desarrollo

| Elemento | Valor |
|---|---|
| Sistema | Windows 11, PowerShell 5.1 por defecto, Git Bash disponible |
| Rust | 1.100.1 estable (`rust-version = "1.95"`, edición 2024) |
| C/C++ | Visual Studio 2022/18 (MSVC); **sin CMake** |
| SDL3 | 3.4.22 precompilado en `vendor/SDL3/lib/x64` (`scripts/setup-sdl3.ps1`) |
| Node | 22 (solo para `npx wrangler@4`) |
| Datos del usuario | `%APPDATA%\Auralix\Titanyx\data\`: `library.sqlite`, `settings.toml`, `controls.toml`, `cores/`, `emulators/`, `plugins/`, `homebrew/`, `saves/`, `media/` |
| Repositorio | [Alexito-Hub/titanyx](https://github.com/Alexito-Hub/titanyx) (público), rama `main`. `.gitattributes` fija LF (CRLF en `.ps1`). |

## 2. Qué funciona (y cómo se ha verificado)

| Área | Estado | Verificación |
|---|---|---|
| Host libretro (FFI, vídeo, audio, input, savestates, un núcleo por proceso) | ✅ | Test `titanyx-libretro/tests/testcore.rs` con el núcleo sintético |
| Runner (SDL3, render por software, audio, teclado y mando, métricas) | ✅ | `run-testcore.ps1`: 60 fps, 0,5–1,2 ms por frame, 66 MiB de RAM; mando DualSense probado por el usuario |
| Núcleo real snes9x | ⚠️ Carga | Carga y se inicializa; **no se ha jugado con una ROM real** |
| IPC launcher ⇄ runner | ✅ | Test `runner_ipc` (procesos reales) |
| Catálogo: carpetas, escaneo incremental, barrido, migración v0→v1 | ✅ | Tests y prueba con la app real |
| Detección de sistema (extensión, cabeceras de disco, PS3/PS4, CHD, RVZ, `.cue`) | ✅ | 7 tests con imágenes sintéticas |
| Instalador: núcleos y archivos de apoyo | ✅ | Instalación real (`real_install`) y desde la app |
| PS2, GameCube/Wii, PS3 y PS4 como núcleos | Ver §11 | Ver §11 |
| Interfaz: barra de título, escenario de consolas, fila de juegos, Biblioteca, Plugins | ✅ | Capturas revisadas con `capture-window.ps1` |
| Navegación con teclado | ✅ | Registro con `RUST_LOG=titanyx=debug` |
| Navegación con mando en el launcher | ⚠️ | Funciona, pero se observaron pulsaciones que no envió nadie (ver §3) |
| Plugins: validación, almacén, índice firmado, temas en caliente | ✅ | 10 tests, registro local y registro real |
| Registro en Cloudflare | ✅ Desplegado | `curl` a las rutas; la app lee el índice real |
| Catálogos homebrew (descarga verificada) | ⚠️ | El mecanismo está probado, pero **no hay ningún catálogo publicado** |

En la versión 0.3.0 pasaron las 73 pruebas de `cargo test --workspace --locked`
tras compilar `titanyx-testcore`. También pasaron por separado las dos pruebas
manuales de comunicación con el runner e instalación de núcleos.

## 3. Problemas conocidos

1. **Entradas fantasma del mando.** En pruebas automáticas llegaron Confirmar,
   Atrás y direcciones sin que nadie pulsara (con el DualSense conectado, y
   también con el mando desactivado, como teclas). Puede ser uso real del
   usuario o Steam Input en modo escritorio. **Pendiente:** confirmarlo con
   `RUST_LOG=titanyx=debug` sin el mando conectado y con Steam cerrado.
2. ~~El runner solo renderiza por software~~: resuelto, dibuja por OpenGL (§11).
3. **Ritmo del runner por reloj.** No hay control dinámico de la frecuencia de
   audio (TODO en `apps/titanyx-runner/src/main.rs`); pueden aparecer
   crujidos en equipos lentos.
4. **Sin menú dentro del juego.** El IPC ya admite `Pause`, `Reset`,
   `SaveState` y `LoadState`, pero no hay interfaz ni atajos que los envíen.
   Ahora mismo se sale con Esc o cerrando la ventana.
5. **Carátulas.** El título del catálogo es el nombre del fichero, y
   libretro-thumbnails necesita el nombre exacto de No-Intro/Redump. Sin
   emparejar con las DAT, casi nunca hay carátula.
6. **Las carátulas se decodifican en el hilo de la UI**
   (`thumbnails.rs`, TODO). Con muchas visibles a la vez puede haber tirones.
7. **Bibliotecas grandes.** La pantalla de juegos es una fila: sin búsqueda,
   orden ni cuadrícula. `PAGE_SIZE = 500` limita lo que se carga por sistema.
8. **Datos personales en el código.** La URL del registro incluye el usuario
   de Cloudflare del autor. Conviene un dominio propio.
9. **Sin empaquetado ni versión release.** No hay instalador, ni se copia
   `SDL3.dll` en la distribución, ni hay CI.
10. **Proveedores de metadatos.** ScreenScraper e IGDB están en el formato de
    plugins, pero no implementados (la interfaz dice «próxima versión»).

## 4. Tareas pendientes, por prioridad

Cada tarea incluye dónde tocar y cómo saber que está terminada.

### P0: base sólida

- **T2. Partida real de principio a fin.** Con una ROM homebrew libre de SNES
  o NES, lanzarla desde la interfaz, jugar, guardar y cargar estado, y salir.
  *Hecho cuando:* funciona con el mando y el launcher vuelve al inicio y
  reanuda el scraper.
- **T3. Diagnosticar las entradas fantasma** (§3.1) y, si vienen de Steam
  Input o del mando, filtrarlas (por ejemplo, ignorar la entrada durante unos
  300 ms tras ganar el foco).
  *Hecho cuando:* el registro de 30 s sin tocar nada no muestra ninguna
  acción.

### P1: experiencia de juego

- **T4. Menú dentro del juego.** Una combinación en el runner (Select + Start,
  o la tecla Guide) abre un menú superpuesto: continuar, guardar o cargar
  ranura, reiniciar y salir. Archivos: `apps/titanyx-runner/src/main.rs` y un
  módulo nuevo `overlay.rs`.
  *Hecho cuando:* todo se maneja con el mando y los estados persisten en
  `saves/<núcleo>/`.
- **T5. Sincronía de audio y vídeo.** Ajustar la frecuencia según
  `queued_bytes()` (objetivo de 40–60 ms de cola).
  *Hecho cuando:* sin cortes ni crujidos y las métricas muestran una cola
  estable.
- **T6 y T7.** Sustituidas por los núcleos directos y los controles propios
  (§10 y §11).

### P2: biblioteca y metadatos

- **T8. Emparejar con las DAT.** Descargar las DAT de No-Intro y Redump que
  publica `libretro-database` (licencia permisiva) y casar por CRC32/SHA-1
  para obtener títulos canónicos. Archivos: `titanyx-library` y `background.rs`.
  *Hecho cuando:* los juegos con volcado conocido muestran nombre y carátula
  correctos.
- **T9. Decodificar carátulas fuera del hilo de la UI** (`thumbnails.rs`).
- **T10. Búsqueda, orden y cuadrícula** en la pantalla de juegos, con
  paginación por cursor (`Catalog::page` ya la admite).
- **T11. Proveedor ScreenScraper o IGDB** con las credenciales del usuario
  guardadas en el almacén de credenciales del sistema (crate `keyring`),
  nunca en el plugin.

### P3: distribución

- **T12. Build de release:** `cargo build --release`, copiar `SDL3.dll` e
  instalador (Inno Setup está instalado en el equipo).
- **T13. Repositorio del registro con CI:** PR → `titanyx-registry validate`
  → revisión humana → `index` + `sign` con la clave en un secreto → subida a
  R2.
- **T14. Dominio propio** para el registro: actualizar `REGISTRY_URL` y
  `publish.ps1`.
- **T15. Primer catálogo homebrew** con juegos de licencia libre verificable
  (comprobando la licencia en la página de cada autor).

### Ideas (sin prioridad)

- Render por hardware en el runner (GL) para núcleos como mupen64plus o
  ppsspp.
- Más temas, sonidos de interfaz propios y modo «TV» a pantalla completa.
- Tiempo jugado y «continuar jugando» en el inicio.

## 5. Decisiones tomadas (y por qué)

| Decisión | Motivo |
|---|---|
| Runner en un proceso aparte | libretro usa estado global (un núcleo por proceso); se libera toda la RAM al salir; un fallo del núcleo no tumba la interfaz |
| Todas las consolas con núcleos libretro (2026-12-24) | El usuario no quiere ver ventanas ni ajustes de otros emuladores. Ya existen núcleos oficiales de PS3 y PS4 |
| PS1 con `pcsx_rearmed` | Trae BIOS HLE: funciona sin BIOS de Sony |
| FFI escrito a mano (no bindgen) | Evita depender de libclang en cada máquina |
| egui (glow) | Ligero, inmediato y fácil de dibujar a medida |
| SQLite (WAL) | Biblioteca grande sin cargarla en RAM; UI lectora y escáner o scraper escritores |
| Plugins solo de datos y registro firmado | Seguridad (sin código de terceros) y control legal de lo que se descarga |
| No descargar juegos comerciales | Copyright: un proyecto público sería retirado (DMCA) junto con su infraestructura |
| reqwest con native-tls | SChannel en Windows: sin aws-lc ni CMake |
| Fuentes del sistema (Bahnschrift, Segoe UI) | Identidad visual sin redistribuir fuentes |

## 6. Cómo continuar con otro modelo de IA

1. Pídele que lea `README.md`, este fichero y `docs/ARCHITECTURE.md`.
2. Dale **una tarea** de la §4 con su criterio de «hecho cuando».
3. Comprueba la compilación y las pruebas.
4. Para cambios de interfaz, que use `scripts/capture-window.ps1` y revise el
   PNG antes de darlo por bueno.
5. Para el registro de plugins, que no publique ni borre nada en Cloudflare
   sin tu confirmación.

## 7. Diagnóstico de cuelgues en juegos (2026-12-09)

Corregido en el runner y el host libretro:

- **Audio desde otros hilos.** Si un núcleo entrega audio desde un hilo propio,
  ahora el lote se da por consumido. Antes se respondía «0 consumidos» y algunos
  núcleos reintentaban sin fin.
- **Resolución mayor que la anunciada.** La textura se agranda. Antes el runner
  se cerraba con error.
- **Guardar o cargar estado.** Un fallo se comunica por IPC en lugar de cerrar
  la partida.
- **Salida estándar.** El runner y los emuladores ya no heredan la de su
  padre (`Stdio::null`), así que esa salida no puede llenarse y bloquearlos.
- **Cola de audio.** Se limita a 250 ms.

Diagnóstico nuevo:

- **Registro:** `%APPDATA%\Auralix\Titanyx\data\logs\runner.log`, con la
  sesión anterior en `runner.prev.log`. Nivel configurable con `RUST_LOG`.
- **Mensajes del núcleo:** se recogen con `GET_LOG_INTERFACE` mediante un
  puente en C (`crates/titanyx-libretro/src/log_shim.c`) y aparecen con el
  objetivo `nucleo`. Las últimas 64 líneas están en
  `titanyx_libretro::recent_core_logs()`.
- **Vigilante** (`apps/titanyx-runner/src/watchdog.rs`): avisa si `retro_run`
  no devuelve el control en 3 s y cuándo se recupera.
- **Métricas:** cada 5 s se registran los frames repetidos (`frames_repetidos`)
  y se avisa si el núcleo dibuja por GPU.
- **Comandos de entorno no soportados:** cada uno se registra una vez.
- **Fallos simulados:** el núcleo de prueba admite
  `TITANYX_TESTCORE_HANG_AT=<frame>` y `TITANYX_TESTCORE_BIG_FRAME_AT=<frame>`.

Causa probable que queda en PS1: `pcsx_rearmed` con BIOS HLE cuelga algunos
juegos (tarjeta de memoria, vídeos, cambio de disco). Se arregla con la BIOS
real del usuario en `data\system` (`scph5501.bin`, `scph1001.bin` o
`scph7001.bin`).

## 8. Nuevo nombre: Titanyx (2026-12-10)

El producto se llama **Titanyx**. **Auralix** es la empresa: va como
`CompanyName` del ejecutable, como editor del instalador y como organización
de la carpeta de datos.

| Qué | Antes | Ahora |
|---|---|---|
| Crates y carpetas | `auralix-*`, `apps/auralix*` | `titanyx-*`, `apps/titanyx*` |
| Ejecutables | `auralix.exe`, `auralix-runner.exe` | `titanyx.exe`, `titanyx-runner.exe` |
| Datos del usuario | `%APPDATA%\Auralix\Auralix\data` | `%APPDATA%\Auralix\Titanyx\data` |
| Variables de entorno | `AURALIX_*` | `TITANYX_*` |
| Paquetes de plugin local | `.auralix-plugin` | `.titanyx-plugin` |

**Se mantiene a propósito, porque cambiarlo rompería lo ya publicado:**

- **El registro en Cloudflare:** el Worker `auralix-plugins-registry`, su URL y
  el bucket `auralix-plugins`.
- **La clave de firma `auralix-2026`:** el índice publicado está firmado con
  ese identificador.
- **Los ids de plugins `dev.auralix.*`:** son el espacio de nombres de la
  empresa.

**Migración automática** (`apps/titanyx/src/migrate.rs`): en el primer
arranque se mueve la carpeta antigua a la nueva (mismo disco: no se copia
nada). Después se corrigen las rutas absolutas en todas las columnas de texto
de `library.sqlite` (`Catalog::rewrite_path_prefix`) y en los `.toml`,
`.json`, `.ini` y `.cfg` de configuración. Si la carpeta está en uso, por
ejemplo con la versión anterior abierta, se sigue usando la antigua y se
reintenta en el siguiente arranque.

**Logo «Monolito»** (`assets/brand/`):

- **Fuente única:** `titanyx-mark.svg`. Los PNG de 16 a 512 px y el
  `titanyx.ico` se generan con `cargo run -p titanyx-brandgen` en
  `assets/brand/generated/` y se versionan.
- **Ejecutables:** `build.rs` (`winresource`) incrusta el icono y los datos de
  producto en ambos `.exe`.
- **Ventana:** el icono de la ventana usa el PNG de 256 px.
- **Barra de título:** se dibuja con `theme::logo_mark`, con las mismas
  coordenadas que el SVG.
- **Instalador:** usa `SetupIconFile`.

## 9. Un solo ejecutable (2026-12-10)

Titanyx se distribuye como **un único `titanyx.exe`**:

- **El runner es un modo del launcher.** `apps/titanyx-runner` es ahora una
  biblioteca (`titanyx_runner::entry`). El launcher lanza cada partida
  libretro relanzándose como `titanyx.exe --runner <spec>`. Sigue habiendo
  **un proceso por partida**, con el mismo aislamiento y la misma liberación
  de RAM que antes.
- **SDL3 embebida.** `SDL3.dll` va dentro del `.exe` (`include_bytes!`) y se
  enlaza con carga diferida (`/DELAYLOAD:SDL3.dll` en `apps/titanyx/build.rs`).
  Al arrancar, `sdl_runtime::prepare` la extrae una vez por versión a
  `%LOCALAPPDATA%\Auralix\Titanyx\data\runtime\sdl3-<huella>\` y la añade a la
  búsqueda de DLL. Si hay una `SDL3.dll` junto al exe (desarrollo), se usa esa.
- **Runtime de C/C++ estático** (`+crt-static` en `.cargo/config.toml`): no
  hace falta el redistribuible de Visual C++. Comprobado con
  `dumpbin /dependents`: solo DLL del sistema, más SDL3 como importación
  diferida.
- **Instalador y paquete portable** contienen solo `titanyx.exe` (y el README).

Probado copiando únicamente `titanyx.exe` a una carpeta vacía: una partida con
el núcleo de prueba corrió a 60 fps.

Ojo al lanzar desde la terminal de la app de escritorio de Claude: es una app
empaquetada (MSIX) y lo que se ejecuta desde ella escribe `%APPDATA%` en
`…\Packages\Claude_…\LocalCache\Roaming`, no en el `AppData` real.
**Solo los ficheros nuevos:** los que ya existen (partidas, biblioteca) se
modifican en el `AppData` real. Antes de probar con un juego del usuario, copia
su `saves\<núcleo>\<juego>.auto.state`, porque al salir se sobrescribe.

## 10. Controles configurables (2026-12-24)

**Ajustes → Controles** asigna teclas y botones del mando por consola y por
jugador (hasta 4), en todas las consolas.

- **Datos:** `data/controls.toml`, solo con los cambios. Manda la consola,
  luego el perfil `general` («Todas») y luego los valores de serie. Si el
  fichero no es válido, se guarda una copia en `controls.toml.invalid`.
- **Código:** los botones posibles están en `titanyx-ipc::controls`, las
  asignaciones en `apps/titanyx/src/controls.rs` y la pantalla en
  `apps/titanyx/src/ui/controls.rs`.
- **Mando:** el launcher envía las asignaciones en `LaunchSpec::gamepad_maps`
  y el runner las aplica en cada frame. Un cambio vale desde la siguiente
  partida.
- **Teclado:** lo lee la interfaz (`GameKeyboard`) y llega al runner por la
  memoria compartida, una máscara de `PadTarget` por jugador.
- **Asignar un control ya usado** intercambia los dos botones.
- **Teclas reservadas:** Esc, F5, F7 y F11; y Ctrl, Alt y Windows, porque
  egui y el sistema se quedan con sus combinaciones.
- **Repartos de serie:** las consolas con sticks usan WASD, TFGH e IJKL en el
  teclado; GameCube y Wii respetan la posición de los botones en el mando.
- **PS1 usa un DualShock** (`System::port_device`). Antes se quedaba con el
  mando digital que trae `pcsx_rearmed` y los sticks no hacían nada.

Probado con un juego real de PS1: tecla reasignada, tecla antigua sin efecto,
giro con el stick y pausa. **Falta probar** la asignación con un mando físico.

## 11. Consolas 3D como núcleos directos (2026-12-24)

PCSX2, Dolphin, RPCS3 y shadPS4 ya no se lanzan como programas aparte: sus
núcleos libretro corren en el runner como el resto. Diseño en
[ARCHITECTURE.md](ARCHITECTURE.md) §1 y §2. Se eliminaron `embed.rs`,
`config.rs` (`emulators.toml`), `controllers.rs` y la escritura de INI.

| Consola | Estado | Qué se probó |
|---|---|---|
| PS2 | ✅ | Menú de la consola con mando; un disco propio desde la app: instalar, jugar, pausar, salir y «Continuar». 60 fps a 1x en Iris Xe |
| GameCube | ✅ núcleo | Programa propio a 60 fps y los 8 botones uno a uno. **Falta un juego real** |
| Wii | ⚠️ | Mismo núcleo que GameCube. **Sin probar con ningún juego ni tipo de mando** |
| PS3 | ⚠️ | El núcleo carga y pide el firmware. **Sin probar con firmware ni juegos**: sin él se cierra con desbordamiento de pila, por eso `launch` lo exige antes |
| PS4 | ⚠️ | El núcleo arranca y entrega imagen. **Sin probar con ningún juego** |

- **Resolución:** con gráfica integrada se queda en 1x salvo que el usuario
  elija otra (`Settings::graphics_prefs`). El menú de PS2 a 2x daba unos 40 fps.
- **Datos antiguos:** los «Continuar» de PCSX2 no sirven; BIOS y tarjetas, sí.
  Los programas externos ya instalados en `emulators/` no se borran.
- **`TITANYX_DATA_DIR=<carpeta>`** cambia la carpeta de datos: úsala para
  probar sin tocar la biblioteca ni las partidas del usuario.
- **Vibración:** los juegos ya pueden hacer vibrar el mando. Sin probar con uno
  físico.
- **Juego en línea:** no hay nada en la interfaz. El núcleo de PS2 emula el
  adaptador de red (`pcsx2_dev9_eth`), y el de Dolphin, el de banda ancha
  (`dolphin_gc_sp1`) y la conexión de Wii.
- **Web v0.3.0:** explica los núcleos integrados, los perfiles de controles y
  la incompatibilidad de los estados antiguos de PCSX2.

## 12. Interfaz con escenas 3D (2026-12-24)

- **Cuarto** (`ui/home.rs`): inicio. Cada objeto lleva a una pantalla; la tele
  muestra la portada del último juego (`App::recent`).
- **Garaje** (`ui/consoles.rs`): elegir consola, un render por consola.
- **Cine** (`ui/system.rs`): juegos de una consola. La escena se hace en vivo
  con la portada que baja el scraper (`covers.rs` saca fondo y colores;
  `ui/scene.rs` proyecta la caja). Sin portada, la caja lleva el título.
- **Todos los juegos** (`ui/library.rs`): portadas, buscador y filtro.
- Decorados en `assets/scenes`; las fuentes three.js están en `src/`. Si se
  cambia la cámara de un render, hay que cambiar la constante de `ui/scene.rs`.
- Los nombres de arcade salen de las listas FBNeo/MAME (`arcade::game_title`).
- Los plugins del registro deben pedir `min-titanyx = ">=0.1"`: `"0.1"` significa
  solo 0.1.x y las versiones nuevas los rechazan.
- Estilo común: esquinas rectas (`theme::CORNER`), un solo botón
  (`theme::flat_button`) que se enciende al señalarlo, y de fondo el cuarto
  acercado al objeto que abrió el menú (`App::room_backdrop`).
- En el cuarto no hay botones: `cuarto-objetos.png` da la silueta de cada objeto
  para detectar el ratón e iluminarlo, y `scene::speech` escribe el cuadro de texto.
