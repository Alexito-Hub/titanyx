// Worker del registro de plugins de Auralix (Cloudflare Workers + R2).
//
// Sirve SOLO lectura y SOLO estos objetos del bucket:
//   /index.json, /index.json.sig, /plugins/<id>-<versión>.toml
// No guarda cookies ni registra IPs por su cuenta.

const PLUGIN_FILE = /^\/plugins\/[a-z0-9.-]+-\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?\.toml$/;

export default {
  async fetch(request, env) {
    if (request.method !== "GET" && request.method !== "HEAD") {
      return new Response("Método no permitido", { status: 405, headers: { Allow: "GET, HEAD" } });
    }
    const path = new URL(request.url).pathname;
    const isIndex = path === "/index.json" || path === "/index.json.sig";
    if (!isIndex && !PLUGIN_FILE.test(path)) {
      return new Response("No encontrado", { status: 404 });
    }

    const object = await env.PLUGINS.get(path.slice(1));
    if (object === null) {
      return new Response("No encontrado", { status: 404 });
    }

    const headers = new Headers();
    object.writeHttpMetadata(headers);
    headers.set("ETag", object.httpEtag);
    headers.set("X-Content-Type-Options", "nosniff");
    // El índice cambia al publicar; cada plugin versionado es inmutable.
    headers.set("Cache-Control", isIndex ? "public, max-age=300" : "public, max-age=31536000, immutable");
    if (!headers.has("Content-Type")) {
      headers.set("Content-Type", path.endsWith(".toml") ? "application/toml; charset=utf-8" : "application/json");
    }
    return new Response(request.method === "HEAD" ? null : object.body, { headers });
  },
};
