# Titanyx

Frontend de emulación nativo en Rust, con interfaz de consola, pensado para
gastar poca memoria.

- **Arcade, NES, SNES, GBA y PS1** con núcleos libretro, en un proceso aislado.
- **PS2, GameCube/Wii, PS3 y PS4** con PCSX2, Dolphin, RPCS3 y shadPS4, que se
  instalan solos desde sus fuentes oficiales.
- **Biblioteca automática:** detecta el sistema de cada juego en tus carpetas.
- **Plugins verificados** (temas, catálogos homebrew con licencia libre,
  fuentes de carátulas), con índice firmado alojado en Cloudflare.

Titanyx **no descarga juegos, BIOS ni firmwares**: tú aportas los tuyos.

## Empezar (Windows)

Instala SDL3, sin CMake:

```powershell
.\scripts\setup-sdl3.ps1
```

Compila el launcher y el runner:

```powershell
cargo build
```

Abre el launcher:

```powershell
.\target\debug\titanyx.exe
```

Necesitas Rust ≥ 1.95 y las MSVC Build Tools.

## Documentación

| Documento | Para qué |
|---|---|
| [AGENTS.md](AGENTS.md) | Reglas, comandos y trampas, para personas y agentes de IA |
| [docs/HANDOFF.md](docs/HANDOFF.md) | Estado actual, problemas conocidos y tareas pendientes |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Arquitectura completa |
| [docs/PLUGINS.md](docs/PLUGINS.md) | Diseño de plugins y registro |
| [registry/README.md](registry/README.md) | Publicar el registro de plugins |

## Licencia

GPL-3.0-or-later, porque la mayoría de los núcleos libretro son GPL.
