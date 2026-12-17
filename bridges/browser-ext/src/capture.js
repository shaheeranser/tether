/**
 * Passive debounced DOM & SPA navigation capture loop for supported web chats.
 *
 * Extracts normalized payloads via the adapter registry and forwards them to
 * the background service worker. Never throws or mutates the host chat UI (M06-R3).
 */

import { extractConversation } from "./adapters/index.js";

const DEFAULT_DEBOUNCE_MS = 1200;

function payloadFingerprint(payload) {
  return JSON.stringify({
    surface: payload.surface,
    external_id: payload.external_id,
    title: payload.title ?? null,
    turns: payload.turns.map((t) => [t.seq, t.role, t.content]),
  });
}

/**
 * Starts passive capture on the current page.
 * Returns a `{ flush, stop }` handle for lifecycle cleanup and deterministic testing.
 */
export function startCapture({
  doc,
  win,
  sendMessage,
  debounceMs = DEFAULT_DEBOUNCE_MS,
  now = () => Math.floor(Date.now() / 1000),
} = {}) {
  let timer = null;
  let stopped = false;
  let lastFingerprint = null;

  async function flush() {
    if (stopped || !doc || !win?.location?.href || typeof sendMessage !== "function") {
      return null;
    }
    try {
      const payload = extractConversation({
        url: win.location.href,
        doc,
        now,
      });
      if (!payload) {
        return null;
      }
      const fp = payloadFingerprint(payload);
      if (fp === lastFingerprint) {
        return null;
      }
      const result = await sendMessage({
        type: "TETHER_INGEST_PAYLOAD",
        payload,
      });
      if (result && result.ok) {
        lastFingerprint = fp;
      }
      return result ?? null;
    } catch {
      // M06-R3: fail silently in the page without disrupting chat UI.
      return null;
    }
  }

  function scheduleFlush() {
    if (stopped) {
      return;
    }
    if (timer !== null) {
      clearTimeout(timer);
    }
    timer = setTimeout(() => {
      timer = null;
      void flush();
    }, debounceMs);
  }

  let observer = null;
  if (typeof globalThis.MutationObserver === "function" && doc?.body) {
    try {
      observer = new globalThis.MutationObserver(() => {
        scheduleFlush();
      });
      observer.observe(doc.body, {
        childList: true,
        subtree: true,
        characterData: true,
      });
    } catch {
      observer = null;
    }
  }

  const onPopState = () => {
    lastFingerprint = null;
    scheduleFlush();
  };
  if (win && typeof win.addEventListener === "function") {
    win.addEventListener("popstate", onPopState);
  }

  // Trigger initial capture shortly after idle.
  scheduleFlush();

  return {
    flush,
    stop() {
      stopped = true;
      if (timer !== null) {
        clearTimeout(timer);
        timer = null;
      }
      if (observer) {
        observer.disconnect();
        observer = null;
      }
      if (win && typeof win.removeEventListener === "function") {
        win.removeEventListener("popstate", onPopState);
      }
    },
  };
}
