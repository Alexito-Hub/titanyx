# Registro de plugins de Titanyx

El diseño completo está en [../docs/PLUGINS.md](../docs/PLUGINS.md). Esta
carpeta tiene lo necesario para publicarlo en Cloudflare; **todavía no está
desplegado**.

| Ruta | Contenido |
|---|---|
| `plugins/<id>/plugin.toml` | Un plugin por carpeta (ejemplos: tema claro y fuente libretro-thumbnails) |
| `plugins/revoked.txt` | Opcional: `id` o `id@versión` retirados, uno por línea |
| `worker.js` | Worker de solo lectura delante del bucket R2 |
| `wrangler.toml` | Configuración del Worker (bucket `auralix-plugins`) |

## Publicar (lo hará el CI tras aprobar un PR)

Todos los comandos se ejecutan desde la raíz del workspace.

1. Valida todos los plugins:
   ```powershell
   cargo run -p titanyx-plugins --bin titanyx-registry -- validate registry/plugins/*/plugin.toml
   ```
2. Genera el índice y copia los ficheros publicables a `out/`:
   ```powershell
   cargo run -p titanyx-plugins --bin titanyx-registry -- index registry/plugins out https://plugins.tu-dominio.example
   ```
3. Firma el índice. La clave va en un secreto del CI y nunca en el repo:
   ```powershell
   cargo run -p titanyx-plugins --bin titanyx-registry -- sign out/index.json $env:TITANYX_KEY_FILE
   ```
4. Sube los ficheros a R2, primero los plugins y al final el índice y su firma:
   ```powershell
   wrangler r2 object put auralix-plugins/plugins/<fichero>.toml --file out/plugins/<fichero>.toml
   ```
   ```powershell
   wrangler r2 object put auralix-plugins/index.json --file out/index.json
   ```
   ```powershell
   wrangler r2 object put auralix-plugins/index.json.sig --file out/index.json.sig
   ```

## Primera vez: clave de firma

```powershell
cargo run -p titanyx-plugins --bin titanyx-registry -- keygen titanyx-2027 clave-registro.txt
```

El comando imprime la clave pública como línea `TrustedKey { … }`; pégala en
`OFFICIAL_KEYS` (`crates/titanyx-plugins/src/registry.rs`). Guarda el fichero
de la clave privada como secreto del CI y bórralo de tu disco. Hasta que
`OFFICIAL_KEYS` tenga una clave, el cliente rechaza cualquier índice.
