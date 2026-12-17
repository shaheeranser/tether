import test from "node:test";
import assert from "node:assert/strict";

import { createBackgroundController } from "../src/background.js";
import { startCapture } from "../src/capture.js";
import { chatgptFixtureDoc, claudeFixtureDoc } from "./fixtures.js";

function createMemoryStorage(initial = {}) {
  const store = { ...initial };
  return {
    async get(key) {
      return { [key]: store[key] };
    },
    async set(obj) {
      Object.assign(store, obj);
    },
    snapshot() {
      return { ...store };
    },
  };
}

test("background controller deduplicates identical payloads and sends bearer token strictly to 127.0.0.1 (M06-R1, M06-R2, M06-R4)", async () => {
  const storageArea = createMemoryStorage();
  const requests = [];

  const fetchImpl = async (url, init) => {
    requests.push({ url, init });
    if (url.endsWith("/health")) {
      return {
        ok: true,
        status: 200,
        async json() {
          return { status: "ok", version: "0.1.0" };
        },
      };
    }
    const parsed = JSON.parse(init.body);
    return {
      ok: true,
      status: 200,
      async json() {
        return {
          session_id: `${parsed.surface}:${parsed.external_id}`,
          turns_written: parsed.turns.length,
        };
      },
    };
  };

  const controller = createBackgroundController({
    storageArea,
    fetchImpl,
    now: () => 1_797_498_500,
  });

  await controller.handleMessage({
    type: "TETHER_SAVE_CONFIG",
    port: 7337,
    token: "test-local-bearer-token",
  });

  const doc = chatgptFixtureDoc({ includeFollowUp: false });
  const win = { location: { href: "https://chatgpt.com/c/conv-idempotent" } };
  const capture = startCapture({
    doc,
    win,
    debounceMs: 10_000,
    now: () => 1_797_498_500,
    sendMessage: (msg) => controller.handleMessage(msg),
  });

  // First flush sends POST /ingest.
  const firstRes = await capture.flush();
  assert.equal(firstRes.ok, true);
  assert.equal(firstRes.skipped, false);

  // Second flush with unchanged DOM is deduplicated cleanly.
  const dupRes = await capture.flush();
  assert.equal(dupRes, null);

  // Also verify background-level dedup if content script replays the same payload.
  const bgDup = await controller.handleIngest({
    surface: "chatgpt-web",
    external_id: "conv-idempotent",
    title: "Local-first context engine",
    updated_at: 1_797_498_501,
    turns: [
      {
        seq: 0,
        role: "user",
        content: "Design a local-first context engine in Rust.",
        timestamp: 1_797_498_500,
      },
      {
        seq: 1,
        role: "assistant",
        content: "Use SQLite WAL + FTS5 with a single-line NDJSON UDS protocol.",
        timestamp: 1_797_498_500,
      },
    ],
  });
  assert.equal(bgDup.ok, true);
  assert.equal(bgDup.skipped, true);
  assert.equal(bgDup.reason, "unchanged");

  // Mutating the conversation with new turns triggers a single incremental POST.
  const updatedDoc = chatgptFixtureDoc({ includeFollowUp: true });
  doc.nodes = updatedDoc.nodes;
  const secondRes = await capture.flush();
  assert.equal(secondRes.ok, true);
  assert.equal(secondRes.skipped, false);

  capture.stop();

  const ingestReqs = requests.filter((r) => r.url.endsWith("/ingest"));
  assert.equal(ingestReqs.length, 2);
  for (const req of ingestReqs) {
    assert.equal(req.url, "http://127.0.0.1:7337/ingest");
    assert.equal(req.init.headers.Authorization, "Bearer test-local-bearer-token");
  }
  const secondBody = JSON.parse(ingestReqs[1].init.body);
  assert.equal(secondBody.external_id, "conv-idempotent");
  assert.deepEqual(
    secondBody.turns.map((t) => t.seq),
    [0, 1, 2, 3],
  );
});

test("offline tetherd fails silently in page capture and surfaces offline status in popup (M06-R3)", async () => {
  const storageArea = createMemoryStorage();
  let daemonOnline = false;

  const fetchImpl = async (url) => {
    if (!daemonOnline) {
      throw new TypeError("fetch failed: ECONNREFUSED 127.0.0.1:7337");
    }
    if (url.endsWith("/health")) {
      return {
        ok: true,
        status: 200,
        async json() {
          return { status: "ok", version: "0.1.0" };
        },
      };
    }
    return {
      ok: true,
      status: 200,
      async json() {
        return { session_id: "claude-web:conv-offline", turns_written: 4 };
      },
    };
  };

  const controller = createBackgroundController({
    storageArea,
    fetchImpl,
    now: () => 1_797_498_600,
  });

  await controller.handleMessage({
    type: "TETHER_SAVE_CONFIG",
    port: 7337,
    token: "offline-test-token",
  });

  const capture = startCapture({
    doc: claudeFixtureDoc(),
    win: { location: { href: "https://claude.ai/chat/conv-offline" } },
    debounceMs: 10_000,
    now: () => 1_797_498_600,
    sendMessage: (msg) => controller.handleMessage(msg),
  });

  // Must resolve cleanly without throwing when tetherd is unreachable.
  const offlineRes = await capture.flush();
  assert.equal(offlineRes.ok, false);
  assert.equal(offlineRes.offline, true);

  const popupStatus = await controller.handleMessage({ type: "TETHER_GET_STATUS" });
  assert.equal(popupStatus.status.online, false);
  assert.match(popupStatus.status.lastError, /ECONNREFUSED/);

  // Once daemon starts, the next flush succeeds without needing a page reload.
  daemonOnline = true;
  const recoveredRes = await capture.flush();
  assert.equal(recoveredRes.ok, true);
  assert.equal(recoveredRes.sessionId, "claude-web:conv-offline");

  const recoveredStatus = await controller.handleMessage({ type: "TETHER_GET_STATUS" });
  assert.equal(recoveredStatus.status.online, true);
  assert.equal(recoveredStatus.status.lastError, null);

  capture.stop();
});

test("per-conversation pause toggle suppresses ingestion until resumed", async () => {
  const storageArea = createMemoryStorage();
  let postCount = 0;

  const fetchImpl = async (url) => {
    if (url.endsWith("/health")) {
      return {
        ok: true,
        status: 200,
        async json() {
          return { status: "ok", version: "0.1.0" };
        },
      };
    }
    postCount += 1;
    return {
      ok: true,
      status: 200,
      async json() {
        return { session_id: "chatgpt-web:conv-paused", turns_written: 2 };
      },
    };
  };

  const controller = createBackgroundController({ storageArea, fetchImpl });
  await controller.handleMessage({
    type: "TETHER_SAVE_CONFIG",
    port: 7337,
    token: "pause-test-token",
  });

  await controller.handleMessage({
    type: "TETHER_TOGGLE_PAUSE",
    conversationKey: "chatgpt-web:conv-paused",
    paused: true,
  });

  const payload = {
    surface: "chatgpt-web",
    external_id: "conv-paused",
    updated_at: 1_797_498_700,
    turns: [{ seq: 0, role: "user", content: "Private brainstorm", timestamp: 1_797_498_700 }],
  };

  const skipped = await controller.handleIngest(payload);
  assert.equal(skipped.ok, true);
  assert.equal(skipped.skipped, true);
  assert.equal(skipped.reason, "paused");
  assert.equal(postCount, 0);

  await controller.handleMessage({
    type: "TETHER_TOGGLE_PAUSE",
    conversationKey: "chatgpt-web:conv-paused",
    paused: false,
  });

  const resumed = await controller.handleIngest(payload);
  assert.equal(resumed.ok, true);
  assert.equal(resumed.skipped, false);
  assert.equal(postCount, 1);
});
