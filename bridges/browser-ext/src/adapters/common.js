/**
 * Shared normalization and payload construction utilities for web chat adapters.
 *
 * Emits the exact JSON schema validated by `tether-parsers::http_ingest`.
 */

const VALID_ROLES = new Set(["user", "assistant", "tool", "system"]);

/**
 * Normalizes extracted DOM text into clean, deterministic turn content.
 */
export function normalizeText(raw) {
  if (typeof raw !== "string") {
    return "";
  }
  return raw
    .replace(/\r\n/g, "\n")
    .replace(/\u00a0/g, " ")
    .replace(/[ \t]+\n/g, "\n")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

/**
 * Cleans site-specific title suffixes/prefixes into an optional session title.
 */
export function cleanTitle(rawTitle, patterns = []) {
  if (typeof rawTitle !== "string") {
    return null;
  }
  let cleaned = rawTitle.trim();
  for (const pattern of patterns) {
    cleaned = cleaned.replace(pattern, "").trim();
  }
  return cleaned.length > 0 ? cleaned : null;
}

/**
 * Reads visible text from a DOM-like element (supports real DOM and test doubles).
 */
export function readElementText(el) {
  if (!el) {
    return "";
  }
  const raw =
    typeof el.innerText === "string" && el.innerText.length > 0
      ? el.innerText
      : typeof el.textContent === "string"
        ? el.textContent
        : "";
  return normalizeText(raw);
}

/**
 * Safely reads an attribute from a DOM-like element.
 */
export function readAttr(el, name) {
  if (!el || typeof el.getAttribute !== "function") {
    return null;
  }
  return el.getAttribute(name);
}

/**
 * Builds a normalized `tether-parsers::http_ingest::IngestPayload` object with
 * monotonic 0-based `seq` numbers (M06-R2). Returns `null` if no valid turns exist.
 */
export function buildIngestPayload({
  surface,
  externalId,
  title = null,
  rawTurns = [],
  now = () => Math.floor(Date.now() / 1000),
}) {
  const cleanSurface = typeof surface === "string" ? surface.trim() : "";
  const cleanId = typeof externalId === "string" ? externalId.trim() : "";
  if (!cleanSurface || !cleanId) {
    return null;
  }

  const ts = now();
  const turns = [];
  let seq = 0;

  for (const item of rawTurns) {
    if (!item || typeof item !== "object") {
      continue;
    }
    const role = typeof item.role === "string" ? item.role.trim().toLowerCase() : "";
    if (!VALID_ROLES.has(role)) {
      continue;
    }
    const content = normalizeText(item.content);
    if (!content) {
      continue;
    }

    const turn = {
      seq,
      role,
      content,
      timestamp:
        typeof item.timestamp === "number" && Number.isFinite(item.timestamp) && item.timestamp > 0
          ? Math.floor(item.timestamp)
          : ts,
    };
    if (typeof item.tool_name === "string" && item.tool_name.trim()) {
      turn.tool_name = item.tool_name.trim();
    }
    if (typeof item.tool_status === "string" && item.tool_status.trim()) {
      turn.tool_status = item.tool_status.trim();
    }
    turns.push(turn);
    seq += 1;
  }

  if (turns.length === 0) {
    return null;
  }

  const payload = {
    surface: cleanSurface,
    external_id: cleanId,
    updated_at: ts,
    turns,
  };
  if (typeof title === "string" && title.trim()) {
    payload.title = title.trim();
  }
  return payload;
}
