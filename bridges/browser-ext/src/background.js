/**
 * Manifest V3 background service worker for Tether Web Bridge.
 *
 * Receives normalized conversation payloads from content scripts, checks
 * per-conversation pause state, deduplicates identical consecutive payloads,
 * and forwards updates to `POST http://127.0.0.1:<port>/ingest` with the
 * configured local bearer token (OD-06, M06-R1..M06-R4).
 */

import {
  STATUS_STORAGE_KEY,
  conversationKey,
  getExtensionApi,
  isConversationPaused,
  loadConfig,
  saveConfig,
  setConversationPaused,
} from "./config.js";
import { checkHealth, postIngest } from "./client.js";

/**
 * Produces a deterministic fingerprint for a normalized ingest payload so
 * repeated DOM mutations with identical turns do not spam tetherd.
 */
export function fingerprintPayload(payload) {
  if (!payload || typeof payload !== "object") {
    return "";
  }
  return JSON.stringify({
    surface: payload.surface ?? "",
    external_id: payload.external_id ?? "",
    title: payload.title ?? null,
    turns: Array.isArray(payload.turns)
      ? payload.turns.map((turn) => ({
          seq: turn.seq,
          role: turn.role,
          content: turn.content,
        }))
      : [],
  });
}

/**
 * Creates a testable background controller with injectable storage and fetch.
 */
export function createBackgroundController({
  storageArea,
  fetchImpl = globalThis.fetch,
  now = () => Math.floor(Date.now() / 1000),
} = {}) {
  const lastFingerprints = new Map();
  let status = {
    online: false,
    version: null,
    lastError: null,
    lastSyncAt: null,
    lastSessionId: null,
    lastTurnsWritten: 0,
  };

  async function persistStatus() {
    if (storageArea && typeof storageArea.set === "function") {
      try {
        await storageArea.set({ [STATUS_STORAGE_KEY]: status });
      } catch {
        // Never break background execution on storage errors.
      }
    }
  }

  async function refreshHealth() {
    const config = await loadConfig(storageArea);
    const health = await checkHealth({ port: config.port, fetchImpl });
    status = {
      ...status,
      online: health.online,
      version: health.version,
      lastError: health.error,
    };
    await persistStatus();
    return { status, config };
  }

  async function handleIngest(payload) {
    if (!payload || typeof payload !== "object") {
      return { ok: false, skipped: false, error: "empty payload" };
    }
    const key = conversationKey(payload.surface, payload.external_id);
    if (!key) {
      return { ok: false, skipped: false, error: "missing surface or external_id" };
    }
    if (!Array.isArray(payload.turns) || payload.turns.length === 0) {
      return { ok: true, skipped: true, reason: "no_turns" };
    }

    const config = await loadConfig(storageArea);
    if (isConversationPaused(config, key)) {
      return { ok: true, skipped: true, reason: "paused" };
    }

    const fp = fingerprintPayload(payload);
    if (lastFingerprints.get(key) === fp) {
      return { ok: true, skipped: true, reason: "unchanged" };
    }

    const res = await postIngest({
      port: config.port,
      token: config.token,
      payload,
      fetchImpl,
    });

    if (res.ok) {
      lastFingerprints.set(key, fp);
      status = {
        ...status,
        online: true,
        lastError: null,
        lastSyncAt: now(),
        lastSessionId: res.sessionId ?? key,
        lastTurnsWritten: res.turnsWritten,
      };
    } else {
      status = {
        ...status,
        online: !res.offline && status.online,
        lastError: res.error,
      };
    }
    await persistStatus();
    return { ...res, skipped: false };
  }

  async function handleMessage(message) {
    if (!message || typeof message !== "object") {
      return { ok: false, error: "invalid message" };
    }

    switch (message.type) {
      case "TETHER_INGEST_PAYLOAD":
        return handleIngest(message.payload);
      case "TETHER_GET_STATUS": {
        const config = await loadConfig(storageArea);
        return { ok: true, status, config };
      }
      case "TETHER_CHECK_HEALTH": {
        const { status: nextStatus, config } = await refreshHealth();
        return { ok: true, status: nextStatus, config };
      }
      case "TETHER_SAVE_CONFIG": {
        const existing = await loadConfig(storageArea);
        const merged = await saveConfig(
          {
            ...existing,
            port: message.port ?? existing.port,
            token: message.token ?? existing.token,
          },
          storageArea,
        );
        const { status: nextStatus } = await refreshHealth();
        return { ok: true, status: nextStatus, config: merged };
      }
      case "TETHER_TOGGLE_PAUSE": {
        const existing = await loadConfig(storageArea);
        const next = setConversationPaused(
          existing,
          message.conversationKey,
          Boolean(message.paused),
        );
        const saved = await saveConfig(next, storageArea);
        if (!message.paused && message.conversationKey) {
          lastFingerprints.delete(message.conversationKey);
        }
        return { ok: true, status, config: saved };
      }
      default:
        return { ok: false, error: `unknown message type: ${String(message.type)}` };
    }
  }

  return {
    handleMessage,
    handleIngest,
    refreshHealth,
    getStatus: () => ({ ...status }),
  };
}

// Wire up WebExtension runtime listener when running in a browser service worker.
const api = getExtensionApi();
if (api?.runtime?.onMessage) {
  const controller = createBackgroundController({
    storageArea: api.storage?.local,
  });

  api.runtime.onMessage.addListener((message, _sender, sendResponse) => {
    controller
      .handleMessage(message)
      .then((res) => sendResponse(res))
      .catch((err) =>
        sendResponse({
          ok: false,
          error: err instanceof Error ? err.message : "internal error",
        }),
      );
    return true;
  });
}
