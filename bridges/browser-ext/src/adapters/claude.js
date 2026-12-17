/**
 * Claude Web (`claude.ai`) passive DOM adapter.
 *
 * Emits surface `"claude-web"` with stable external_id from `/chat/<id>`.
 */

import {
  buildIngestPayload,
  cleanTitle,
  readAttr,
  readElementText,
} from "./common.js";

export const SURFACE = "claude-web";

const TURN_SELECTOR = [
  '[data-testid="user-message"]',
  '[data-testid="assistant-message"]',
  ".font-user-message",
  ".font-claude-message",
].join(", ");

export function matchesUrl(url) {
  return url.hostname.toLowerCase() === "claude.ai";
}

export function extractExternalId(url) {
  const match = url.pathname.match(/^\/chat\/([^/?#]+)/);
  return match ? match[1] : null;
}

function inferRole(node) {
  const testId = (readAttr(node, "data-testid") ?? "").toLowerCase();
  if (testId === "user-message") {
    return "user";
  }
  if (testId === "assistant-message") {
    return "assistant";
  }
  const className = typeof node.className === "string" ? node.className : "";
  if (className.includes("font-user-message")) {
    return "user";
  }
  if (className.includes("font-claude-message")) {
    return "assistant";
  }
  return null;
}

function isStreaming(node) {
  if (readAttr(node, "data-is-streaming") === "true" || readAttr(node, "aria-busy") === "true") {
    return true;
  }
  if (typeof node.closest === "function") {
    const ancestor = node.closest('[data-is-streaming="true"], [aria-busy="true"]');
    if (ancestor) {
      return true;
    }
  }
  return false;
}

export function extractTurns(doc) {
  if (!doc || typeof doc.querySelectorAll !== "function") {
    return [];
  }

  const nodes = Array.from(doc.querySelectorAll(TURN_SELECTOR));
  const turns = [];

  for (const node of nodes) {
    if (isStreaming(node)) {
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

export const claudeAdapter = Object.freeze({
  surface: SURFACE,
  matchesUrl,
  extractExternalId,
  extract({ url, doc, now }) {
    const externalId = extractExternalId(url);
    if (!externalId) {
      return null;
    }
    const title = cleanTitle(doc?.title ?? "", [
      /\s*[|\-\u2013]\s*Claude$/i,
      /^Claude$/i,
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
