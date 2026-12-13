
// Shared by web File and React Native FormData file parts.
function __ae_fileTypes(accept) {
  return String(accept || "").toLowerCase().split(",").map(s => s.trim()).filter(Boolean);
}

async function __ae_sendFile(base, file, accept, token) {
  const name = String(file.name || "upload.bin").toLowerCase();
  const type = String(file.type || "").toLowerCase();
  const types = __ae_fileTypes(accept);
  if (types.length && !types.some(t =>
    t === "*/*" || (t.startsWith(".") ? name.endsWith(t)
      : t.endsWith("/*") ? type.startsWith(t.slice(0, -1)) : type === t))) {
    throw new Error("Tipo de archivo no admitido.");
  }
  if (file.size === 0) throw new Error("El archivo está vacío.");
  if (file.size > 5 * 1024 * 1024) throw new Error("El archivo supera los 5 MiB.");
  const form = new FormData();
  form.append("file", file);
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 30000);
  try {
    // Let fetch set the multipart boundary, including for JSON documents.
    const res = await fetch(base + "/_aether/upload", {
      method: "POST", body: form, signal: controller.signal,
      headers: token ? { Authorization: "Bearer " + token } : {}
    });
    if (res.status === 413) throw new Error("El archivo supera los 5 MiB.");
    if (!res.ok) throw new Error("No se pudo subir el archivo.");
    const result = await res.json();
    if (typeof result?.url !== "string" || !result.url.startsWith("/_aether/files/")) {
      throw new Error("El servidor no devolvió la ruta del archivo.");
    }
    return result.url;
  } finally {
    clearTimeout(timer);
  }
}
