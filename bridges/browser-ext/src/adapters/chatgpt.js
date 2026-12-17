/**
 * ChatGPT Web (`chatgpt.com`) passive DOM adapter.
 *
 * Emits surface `"chatgpt-web"` with stable external_id from `/c/<id>`.
 */

import {
  buildIngestPayload,
  cleanTitle,
  readAttr,
  readElementText,
} from "./common.js";

export const SURFACE = "chatgpt-web";

const ROLE_MAP = Object.freeze({
  user: "user",
  assistant: "assistant",
  tool: "tool",
  system: "system",
});

export function matchesUrl(url) {
  return url.hostname.toLowerCase() === "chatgpt.com";
}

export function extractExternalId(url) {
  const match = url.pathname.match(/\/c\/([^/?#]+)/);
  return match ? match[1] : null;
}

export function extractTurns(doc) {
  if (!doc || typeof doc.querySelectorAll !== "function") {
    return [];
  }

  const nodes = Array.from(doc.querySelectorAll("[data-message-author-role]"));
  const turns = [];

  for (const node of nodes) {
    if (readAttr(node, "data-is-streaming") === "true" || readAttr(node, "aria-busy") === "true") {
      continue;
    }
    const rawRole = (readAttr(node, "data-message-author-role") ?? "").toLowerCase();
    const role = ROLE_MAP[rawRole];
    if (!role) {
      continue;
    }
    const content = readElementText(node);
    if (!content) {
      continue;
    }
    turns.push({ role, content });
  }

  return turns;
}

export const chatgptAdapter = Object.freeze({
  surface: SURFACE,
  matchesUrl,
  extractExternalId,
  extract({ url, doc, now }) {
    const externalId = extractExternalId(url);
    if (!externalId) {
      return null;
    }
    const title = cleanTitle(doc?.title ?? "", [
      /\s*[|\-\u2013]\s*ChatGPT$/i,
      /^ChatGPT$/i,
    ]);
    const rawTurns = extractTurns(doc);
    return buildIngestPayload({
      surface: SURFACE,
      externalId,
      title,
      rawTurns,
      now,
    });
  },
});
