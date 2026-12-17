import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { buildLocalUrl } from "../src/config.js";
import { extractConversation } from "../src/adapters/index.js";
import { resolveConversationKeyFromUrl } from "../popup/popup.js";
import {
  chatgptFixtureDoc,
  claudeFixtureDoc,
  geminiFixtureDoc,
} from "./fixtures.js";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const MANIFEST_PATH = path.resolve(__dirname, "../manifest.json");

test("manifest.json restricts host permissions strictly to target sites and 127.0.0.1 (M06-R4)", () => {
  const manifest = JSON.parse(fs.readFileSync(MANIFEST_PATH, "utf8"));
  assert.equal(manifest.manifest_version, 3);

  const expectedHosts = [
    "https://chatgpt.com/*",
    "https://claude.ai/*",
    "https://gemini.google.com/*",
    "http://127.0.0.1/*",
  ];
  assert.deepEqual(manifest.host_permissions, expectedHosts);

  for (const host of manifest.host_permissions) {
    assert.ok(!host.includes("<all_urls>"), "must not request <all_urls>");
    assert.ok(!host.startsWith("*://"), "must not request wildcard hosts");
  }
});

test("buildLocalUrl enforces strict 127.0.0.1 loopback targeting (M06-R4)", () => {
  assert.equal(buildLocalUrl(7337, "/ingest"), "http://127.0.0.1:7337/ingest");
  assert.equal(buildLocalUrl(8080, "/health"), "http://127.0.0.1:8080/health");
  assert.equal(buildLocalUrl("invalid", "/health"), "http://127.0.0.1:7337/health");

  assert.throws(() => buildLocalUrl(7337, "//evil.example/ingest"));
  assert.throws(() => buildLocalUrl(7337, "https://evil.example/ingest"));
});

test("ChatGPT adapter emits stable idempotent payload across multi-turn updates (M06-R1, M06-R2)", () => {
  const fixedNow = () => 1_797_498_000;
  const url = "https://chatgpt.com/c/conv-chatgpt-001";

  const first = extractConversation({
    url,
    doc: chatgptFixtureDoc({ includeFollowUp: false, includeStreaming: true }),
    now: fixedNow,
  });

  assert.deepEqual(first, {
    surface: "chatgpt-web",
    external_id: "conv-chatgpt-001",
    title: "Local-first context engine",
    updated_at: 1_797_498_000,
    turns: [
      {
        seq: 0,
        role: "user",
        content: "Design a local-first context engine in Rust.",
        timestamp: 1_797_498_000,
      },
      {
        seq: 1,
        role: "assistant",
        content: "Use SQLite WAL + FTS5 with a single-line NDJSON UDS protocol.",
        timestamp: 1_797_498_000,
      },
    ],
  });

  const updated = extractConversation({
    url,
    doc: chatgptFixtureDoc({ includeFollowUp: true, includeStreaming: false }),
    now: () => 1_797_498_060,
  });

  assert.equal(updated.surface, first.surface);
  assert.equal(updated.external_id, first.external_id);
  assert.deepEqual(
    updated.turns.map((t) => t.seq),
    [0, 1, 2, 3],
  );
  assert.equal(updated.turns[0].content, first.turns[0].content);
  assert.equal(updated.turns[1].content, first.turns[1].content);
  assert.equal(updated.turns[3].role, "assistant");
});

test("Claude adapter extracts ordered turns and skips streaming ancestors", () => {
  const payload = extractConversation({
    url: "https://claude.ai/chat/conv-claude-002",
    doc: claudeFixtureDoc({ includeStreaming: true }),
    now: () => 1_797_498_100,
  });

  assert.equal(payload.surface, "claude-web");
  assert.equal(payload.external_id, "conv-claude-002");
  assert.equal(payload.title, "SQLite WAL design");
  assert.equal(payload.turns.length, 4);
  assert.deepEqual(
    payload.turns.map((t) => [t.seq, t.role]),
    [
      [0, "user"],
      [1, "assistant"],
      [2, "user"],
      [3, "assistant"],
    ],
  );
});

test("Gemini adapter extracts multi-account /u/0/app/<id> turns and skips busy nodes", () => {
  const payload = extractConversation({
    url: "https://gemini.google.com/u/0/app/conv-gemini-003",
    doc: geminiFixtureDoc({ includeBusy: true }),
    now: () => 1_797_498_200,
  });

  assert.equal(payload.surface, "gemini-web");
  assert.equal(payload.external_id, "conv-gemini-003");
  assert.equal(payload.title, "Branch lineage filtering");
  assert.equal(payload.turns.length, 2);
  assert.deepEqual(
    payload.turns.map((t) => [t.seq, t.role]),
    [
      [0, "user"],
      [1, "assistant"],
    ],
  );
});

test("adapters return null on landing pages without a stable conversation ID", () => {
  assert.equal(
    extractConversation({
      url: "https://chatgpt.com/",
      doc: chatgptFixtureDoc(),
    }),
    null,
  );
  assert.equal(
    extractConversation({
      url: "https://claude.ai/new",
      doc: claudeFixtureDoc(),
    }),
    null,
  );
  assert.equal(
    extractConversation({
      url: "https://gemini.google.com/app",
      doc: geminiFixtureDoc(),
    }),
    null,
  );
  assert.equal(
    extractConversation({
      url: "https://example.com/c/123",
      doc: chatgptFixtureDoc(),
    }),
    null,
  );
});

test("popup resolveConversationKeyFromUrl resolves keys for all three supported sites", () => {
  assert.equal(
    resolveConversationKeyFromUrl("https://chatgpt.com/c/abc-123"),
    "chatgpt-web:abc-123",
  );
  assert.equal(
    resolveConversationKeyFromUrl("https://claude.ai/chat/def-456"),
    "claude-web:def-456",
  );
  assert.equal(
    resolveConversationKeyFromUrl("https://gemini.google.com/u/1/app/ghi-789"),
    "gemini-web:ghi-789",
  );
  assert.equal(resolveConversationKeyFromUrl("https://github.com/org/repo"), null);
});
