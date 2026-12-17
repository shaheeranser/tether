/**
 * Gemini Web (`gemini.google.com`) passive DOM adapter.
 *
 * Emits surface `"gemini-web"` with stable external_id from `/app/<id>` or `/u/<n>/app/<id>`.
 */

import {
  buildIngestPayload,
  cleanTitle,
  readAttr,
  readElementText,
} from "./common.js";

export const SURFACE = "gemini-web";

const TURN_SELECTOR = [
  "user-query",
  "model-response",
  '[data-turn-role="user"]',
  '[data-turn-role="assistant"]',
].join(", ");

export function matchesUrl(url) {
  return url.hostname.toLowerCase() === "gemini.google.com";
}

export function extractExternalId(url) {
  const match = url.pathname.match(/^\/(?:u\/\d+\/)?app\/([^/?#]+)/);
  return match ? match[1] : null;
}

function inferRole(node) {
  const attrRole = (readAttr(node, "data-turn-role") ?? "").toLowerCase();
  if (attrRole === "user" || attrRole === "assistant") {
    return attrRole;
  }
  const tag = typeof node.tagName === "string" ? node.tagName.toLowerCase() : "";
  if (tag === "user-query") {
    return "user";
  }
  if (tag === "model-response") {
    return "assistant";
  }
  return null;
}

export function extractTurns(doc) {
  if (!doc || typeof doc.querySelectorAll !== "function") {
    return [];
  }

  const nodes = Array.from(doc.querySelectorAll(TURN_SELECTOR));
  const turns = [];

  for (const node of nodes) {
    if (readAttr(node, "aria-busy") === "true" || readAttr(node, "data-is-streaming") === "true") {
      continue;
    }
    const role = inferRole(node);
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

export const geminiAdapter = Object.freeze({
  surface: SURFACE,
  matchesUrl,
  extractExternalId,
  extract({ url, doc, now }) {
    const externalId = extractExternalId(url);
    if (!externalId) {
      return null;
    }
    const title = cleanTitle(doc?.title ?? "", [
      /\s*[|\-\u2013]\s*(?:Google\s+)?Gemini$/i,
      /^(?:Google\s+)?Gemini\s*[|\-\u2013]\s*/i,
      /^(?:Google\s+)?Gemini$/i,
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
