import DOMPurify from "dompurify";
import {
  SPOOFDPI_VERSION,
  DOH_PROVIDERS,
  getDohIpv4,
  getDohUrl,
  windowSizeFor,
  buildSpoofDpiArgs,
  generatePacScript,
  isTauriRuntime,
} from "./engineArgs";

// Re-export the pure helpers so components keep a single import surface.
export {
  SPOOFDPI_VERSION,
  DOH_PROVIDERS,
  getDohIpv4,
  getDohUrl,
  windowSizeFor,
  buildSpoofDpiArgs,
  generatePacScript,
  isTauriRuntime,
};

/**
 * Sanitizes logs / user strings (Anti-XSS, no HTML allowed).
 */
export function sanitizeText(input) {
  if (typeof input !== "string") return "";
  return DOMPurify.sanitize(input, { ALLOWED_TAGS: [], ALLOWED_ATTR: [] });
}

/**
 * Calls a Rust `#[tauri::command]`.
 *
 * There is deliberately **no simulation fallback**. Outside Tauri we fail loudly so
 * the UI can tell the truth instead of showing fabricated success.
 */
export async function invokeTauri(cmd, args = {}) {
  if (!isTauriRuntime()) {
    throw new Error(
      "Tauri v2 çalışma zamanı bulunamadı. Bu arayüz yalnızca masaüstü uygulamasında " +
        "(ld-fdpi.exe) Rust komutlarını çalıştırabilir; tarayıcı önizlemesi yalnızca tasarımdır."
    );
  }

  const { invoke } = await import("@tauri-apps/api/core");
  try {
    return await invoke(cmd, args);
  } catch (error) {
    const message =
      typeof error === "string"
        ? error
        : error && typeof error.message === "string"
        ? error.message
        : JSON.stringify(error);
    throw new Error(message);
  }
}
