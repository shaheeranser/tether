/**
 * Localhost-only HTTP client for tetherd GET /health and POST /ingest.
 *
 * Never throws on daemon unreachability (M06-R3) and never targets any
 * non-127.0.0.1 host (M06-R4).
 */

import { buildLocalUrl } from "./config.js";

/**
 * Queries `GET http://127.0.0.1:<port>/health`.
 * Returns `{ online, version, status, error }` without throwing.
 */
export async function checkHealth({ port, fetchImpl = globalThis.fetch } = {}) {
  if (typeof fetchImpl !== "function") {
    return { online: false, version: null, status: 0, error: "fetch unavailable" };
  }

  let url;
  try {
    url = buildLocalUrl(port, "/health");
  } catch (err) {
    return { online: false, version: null, status: 0, error: err.message };
  }

  try {
    const response = await fetchImpl(url, {
      method: "GET",
      headers: { Accept: "application/json" },
    });
    if (!response.ok) {
      return {
        online: false,
        version: null,
        status: response.status,
        error: `health check returned HTTP ${response.status}`,
      };
    }
    const body = await response.json().catch(() => null);
    if (!body || body.status !== "ok") {
      return {
        online: false,
        version: null,
        status: response.status,
        error: "unexpected /health response payload",
      };
    }
    return {
      online: true,
      version: typeof body.version === "string" ? body.version : null,
      status: response.status,
      error: null,
    };
  } catch (err) {
    return {
      online: false,
      version: null,
      status: 0,
      error: err instanceof Error ? err.message : "daemon unreachable",
    };
  }
}

/**
 * Posts a normalized conversation payload to `POST http://127.0.0.1:<port>/ingest`
 * with `Authorization: Bearer <token>` (OD-06).
 *
 * Returns `{ ok, offline, status, sessionId, turnsWritten, error }` without throwing.
 */
export async function postIngest({
  port,
  token,
  payload,
  fetchImpl = globalThis.fetch,
} = {}) {
  if (typeof fetchImpl !== "function") {
    return {
      ok: false,
      offline: true,
      status: 0,
      sessionId: null,
      turnsWritten: 0,
      error: "fetch unavailable",
    };
  }

  const trimmedToken = typeof token === "string" ? token.trim() : "";
  if (!trimmedToken) {
    return {
      ok: false,
      offline: false,
      status: 401,
      sessionId: null,
      turnsWritten: 0,
      error: "missing bearer token (configure in extension popup)",
    };
  }

  let url;
  try {
    url = buildLocalUrl(port, "/ingest");
  } catch (err) {
    return {
      ok: false,
      offline: false,
      status: 0,
      sessionId: null,
      turnsWritten: 0,
      error: err.message,
    };
  }

  try {
    const response = await fetchImpl(url, {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Accept: "application/json",
        Authorization: `Bearer ${trimmedToken}`,
      },
      body: JSON.stringify(payload),
    });

    const body = await response.json().catch(() => null);
    if (!response.ok) {
      const serverError =
        body && typeof body.error === "string"
          ? body.error
          : `HTTP ${response.status}`;
      return {
        ok: false,
        offline: false,
        status: response.status,
        sessionId: null,
        turnsWritten: 0,
        error: serverError,
      };
    }

    return {
      ok: true,
      offline: false,
      status: response.status,
      sessionId: typeof body?.session_id === "string" ? body.session_id : null,
      turnsWritten:
        typeof body?.turns_written === "number" ? body.turns_written : 0,
      error: null,
    };
  } catch (err) {
    return {
      ok: false,
      offline: true,
      status: 0,
      sessionId: null,
      turnsWritten: 0,
      error: err instanceof Error ? err.message : "daemon unreachable",
    };
  }
}
