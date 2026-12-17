/**
 * Registry of supported web chat adapters (ChatGPT Web, Claude Web, Gemini Web).
 */

import { chatgptAdapter } from "./chatgpt.js";
import { claudeAdapter } from "./claude.js";
import { geminiAdapter } from "./gemini.js";

export const ADAPTERS = Object.freeze([
  chatgptAdapter,
  claudeAdapter,
  geminiAdapter,
]);

/**
 * Finds the adapter matching a URL string or URL instance.
 */
export function findAdapterForUrl(rawUrl) {
  let url;
  try {
    url = rawUrl instanceof URL ? rawUrl : new URL(String(rawUrl));
  } catch {
    return null;
  }
  return ADAPTERS.find((adapter) => adapter.matchesUrl(url)) ?? null;
}

/**
 * Extracts a normalized `IngestPayload` from the given page URL and document.
 * Returns `null` if the URL is unsupported, has no conversation ID, or has no turns.
 */
export function extractConversation({
  url: rawUrl,
  doc,
  now = () => Math.floor(Date.now() / 1000),
}) {
  let url;
  try {
    url = rawUrl instanceof URL ? rawUrl : new URL(String(rawUrl));
  } catch {
    return null;
  }
  const adapter = findAdapterForUrl(url);
  if (!adapter) {
    return null;
  }
  return adapter.extract({ url, doc, now });
}
