const REPO = "Alexito-Hub/titanyx";

async function loadLatestRelease() {
  const badge = document.getElementById("release-badge");
  const pill = document.getElementById("preview-version-pill");
  const primaryBtn = document.getElementById("primary-download-btn");
  const filenameEl = document.getElementById("download-filename");
  const checksumLink = document.getElementById("checksum-link");
  const metaNote = document.getElementById("release-meta");

  let fallback = null;
  try {
    const res = await fetch("release.json", { cache: "no-store" });
    if (res.ok) fallback = await res.json();
  } catch {
    // fallback estático opcional
  }

  if (fallback) {
    applyRelease({
      tag: fallback.tag,
      installerName: fallback.installerName,
      downloadUrl: fallback.downloadUrl,
      checksumUrl: fallback.checksumUrl || fallback.releasesUrl,
      dateLabel: fallback.publishedAt || "",
    });
  }

  try {
    const apiRes = await fetch(`https://api.github.com/repos/${REPO}/releases/latest`, {
      headers: { Accept: "application/vnd.github+json" },
    });
    if (!apiRes.ok) return;
    const rel = await apiRes.json();
    const assets = Array.isArray(rel.assets) ? rel.assets : [];
    const exe = assets.find((a) => /^Titanyx-Setup-.*\.exe$/i.test(a.name));
    const sums = assets.find((a) => a.name === "SHA256SUMS.txt");
    const published = rel.published_at ? rel.published_at.slice(0, 10) : "";

    applyRelease({
      tag: rel.tag_name || (fallback && fallback.tag) || "v0.2.0",
      installerName: exe ? exe.name : "Último instalador en GitHub",
      downloadUrl: exe ? exe.browser_download_url : rel.html_url,
      checksumUrl: sums ? sums.browser_download_url : rel.html_url,
      dateLabel: published,
      sizeBytes: exe ? exe.size : 0,
    });
  } catch {
    // Mantener datos de release.json si no hay acceso a la API pública
  }

  function applyRelease(info) {
    if (badge) badge.textContent = `${info.tag} · Windows 10/11 (x64)`;
    if (pill) pill.textContent = info.tag;
    if (primaryBtn && info.downloadUrl) primaryBtn.href = info.downloadUrl;
    if (filenameEl && info.installerName) {
      const sizeText = info.sizeBytes
        ? ` (${(info.sizeBytes / (1024 * 1024)).toFixed(1)} MB)`
        : "";
      filenameEl.textContent = `${info.installerName}${sizeText}`;
    }
    if (checksumLink && info.checksumUrl) checksumLink.href = info.checksumUrl;
    if (metaNote && info.dateLabel) {
      metaNote.textContent = `Publicado el ${info.dateLabel} · Verificado con SHA-256 · Conserva juegos, saves y ajustes al actualizar.`;
    }
  }
}

document.addEventListener("DOMContentLoaded", loadLatestRelease);
