/**
 * Extension configuration, storage helpers, and strict 127.0.0.1 URL builder.
 *
 * Enforces M06-R4: all HTTP traffic targets strictly http://127.0.0.1:<port>.
 */

export const DEFAULT_PORT = 7337;
export const STORAGE_KEY = "tetherBridgeConfig";
export const STATUS_STORAGE_KEY = "tetherBridgeStatus";

export const SUPPORTED_HOSTS = Object.freeze([
  "chatgpt.com",
  "claude.ai",
  "gemini.google.com",
]);

/**
 * Returns the active WebExtension runtime API (`browser` in Firefox, `chrome` in Chromium).
 */
export function getExtensionApi() {
  return globalThis.browser ?? globalThis.chrome ?? null;
}

/**
 * Normalizes a port value into a valid TCP port number, falling back to DEFAULT_PORT.
 */
export function normalizePort(rawPort) {
  const parsed = Number.parseInt(String(rawPort ?? DEFAULT_PORT), 10);
  if (!Number.isInteger(parsed) || parsed < 1 || parsed > 65535) {
    return DEFAULT_PORT;
  }
  return parsed;
}

/**
 * Builds a localhost-only URL for tetherd (`http://127.0.0.1:<port><path>`).
 * Throws if the resulting URL does not resolve strictly to 127.0.0.1 (M06-R4).
 */
export function buildLocalUrl(port, path) {
  const safePort = normalizePort(port);
  if (typeof path !== "string" || !path.startsWith("/") || path.startsWith("//")) {
    throw new Error(`Invalid local daemon path: ${String(path)}`);
  }
  const url = new URL(`http://127.0.0.1:${safePort}${path}`);
  if (url.protocol !== "http:" || url.hostname !== "127.0.0.1") {
    throw new Error("Tether bridge refuses non-loopback targets (M06-R4)");
  }
  return url.toString();
}

/**
 * Returns the default extension configuration.
 */
export function defaultConfig() {
  return {
    port: DEFAULT_PORT,
    token: "",
    pausedConversations: {},
  };
}

/**
 * Normalizes persisted config data into a well-typed object.
 */
export function sanitizeConfig(raw) {
  const base = defaultConfig();
  if (!raw || typeof raw !== "object") {
    return base;
  }
  const paused =
    raw.pausedConversations && typeof raw.pausedConversations === "object"
      ? Object.fromEntries(
          Object.entries(raw.pausedConversations).filter(
            ([key, val]) => typeof key === "string" && key.length > 0 && Boolean(val),
          ),
        )
      : {};
  return {
    port: normalizePort(raw.port),
    token: typeof raw.token === "string" ? raw.token.trim() : "",
    pausedConversations: paused,
  };
}

/**
 * Builds a stable conversation key for per-conversation pause/exclude tracking.
 */
export function conversationKey(surface, externalId) {
  if (!surface || !externalId) {
    return null;
  }
  return `${String(surface).trim()}:${String(externalId).trim()}`;
}

/**
 * Checks whether capture is paused/excluded for a given conversation key.
 */
export function isConversationPaused(config, key) {
  if (!key || !config?.pausedConversations) {
    return false;
  }
  return Boolean(config.pausedConversations[key]);
}

/**
 * Returns a new config with the given conversation paused or resumed.
 */
export function setConversationPaused(config, key, paused) {
  const next = sanitizeConfig(config);
  if (!key) {
    return next;
  }
  if (paused) {
    next.pausedConversations[key] = true;
  } else {
    delete next.pausedConversations[key];
  }
  return next;
}

/**
 * Loads configuration from extension local storage.
 */
export async function loadConfig(storageArea) {
  const area = storageArea ?? getExtensionApi()?.storage?.local;
  if (!area) {
    return defaultConfig();
  }
  const result = await area.get(STORAGE_KEY);
  return sanitizeConfig(result?.[STORAGE_KEY]);
}

/**
 * Persists configuration to extension local storage.
 */
export async function saveConfig(config, storageArea) {
  const sanitized = sanitizeConfig(config);
  const area = storageArea ?? getExtensionApi()?.storage?.local;
  if (area) {
    await area.set({ [STORAGE_KEY]: sanitized });
  }
  return sanitized;
}
