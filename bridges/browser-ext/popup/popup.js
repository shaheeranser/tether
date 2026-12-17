/**
 * Extension popup UI controller.
 *
 * Displays GET /health status, configures localhost port + bearer token (OD-06),
 * and provides a per-conversation "Exclude / Pause" toggle for the active tab.
 */

import {
  DEFAULT_PORT,
  conversationKey,
  getExtensionApi,
  isConversationPaused,
  normalizePort,
} from "../src/config.js";

/**
 * Derives a conversation key from a supported chat tab URL, or returns null
 * if the tab is not on a recognized conversation page.
 */
export function resolveConversationKeyFromUrl(rawUrl) {
  if (typeof rawUrl !== "string" || !rawUrl) {
    return null;
  }
  let parsed;
  try {
    parsed = new URL(rawUrl);
  } catch {
    return null;
  }
  const host = parsed.hostname.toLowerCase();
  const path = parsed.pathname;

  if (host === "chatgpt.com") {
    const match = path.match(/^\/c\/([^/?#]+)/);
    return match ? conversationKey("chatgpt-web", match[1]) : null;
  }
  if (host === "claude.ai") {
    const match = path.match(/^\/chat\/([^/?#]+)/);
    return match ? conversationKey("claude-web", match[1]) : null;
  }
  if (host === "gemini.google.com") {
    const match = path.match(/^\/(?:u\/\d+\/)?app\/([^/?#]+)/);
    return match ? conversationKey("gemini-web", match[1]) : null;
  }
  return null;
}

function sendRuntimeMessage(api, message) {
  return new Promise((resolve) => {
    try {
      api.runtime.sendMessage(message, (response) => {
        void api.runtime.lastError;
        resolve(response ?? null);
      });
    } catch {
      resolve(null);
    }
  });
}

async function queryActiveTabUrl(api) {
  if (!api?.tabs?.query) {
    return null;
  }
  try {
    const tabs = await api.tabs.query({ active: true, currentWindow: true });
    return tabs?.[0]?.url ?? null;
  } catch {
    return null;
  }
}

function renderState(elements, { status, config, activeKey }) {
  const port = normalizePort(config?.port ?? DEFAULT_PORT);
  elements.endpointDisplay.textContent = `http://127.0.0.1:${port}`;
  elements.portInput.value = String(port);
  elements.tokenInput.value = config?.token ?? "";

  if (status?.online) {
    elements.healthBadge.textContent = "Online";
    elements.healthBadge.className = "badge badge-online";
    elements.daemonVersion.textContent = status.version
      ? `tetherd v${status.version}`
      : "tetherd online";
  } else {
    elements.healthBadge.textContent = "Offline";
    elements.healthBadge.className = "badge badge-offline";
    elements.daemonVersion.textContent = "Daemon unreachable";
  }

  if (status?.lastSyncAt) {
    const date = new Date(status.lastSyncAt * 1000);
    elements.lastSync.textContent = date.toLocaleTimeString();
  } else {
    elements.lastSync.textContent = "Never";
  }

  if (status?.lastError) {
    elements.statusError.textContent = status.lastError;
    elements.statusError.classList.remove("hidden");
  } else {
    elements.statusError.textContent = "";
    elements.statusError.classList.add("hidden");
  }

  if (activeKey) {
    elements.conversationCard.classList.remove("hidden");
    elements.activeChatKey.textContent = activeKey;
    elements.pauseToggle.checked = isConversationPaused(config, activeKey);
  } else {
    elements.conversationCard.classList.add("hidden");
  }
}

async function initPopup() {
  const api = getExtensionApi();
  if (!api || typeof document === "undefined") {
    return;
  }

  const elements = {
    healthBadge: document.getElementById("health-badge"),
    endpointDisplay: document.getElementById("endpoint-display"),
    daemonVersion: document.getElementById("daemon-version"),
    lastSync: document.getElementById("last-sync"),
    statusError: document.getElementById("status-error"),
    conversationCard: document.getElementById("conversation-card"),
    activeChatKey: document.getElementById("active-chat-key"),
    pauseToggle: document.getElementById("pause-toggle"),
    settingsForm: document.getElementById("settings-form"),
    portInput: document.getElementById("port-input"),
    tokenInput: document.getElementById("token-input"),
    refreshBtn: document.getElementById("refresh-btn"),
    saveFeedback: document.getElementById("save-feedback"),
  };

  const tabUrl = await queryActiveTabUrl(api);
  const activeKey = resolveConversationKeyFromUrl(tabUrl);

  const initial = await sendRuntimeMessage(api, { type: "TETHER_CHECK_HEALTH" });
  renderState(elements, {
    status: initial?.status,
    config: initial?.config,
    activeKey,
  });

  elements.settingsForm.addEventListener("submit", async (event) => {
    event.preventDefault();
    const res = await sendRuntimeMessage(api, {
      type: "TETHER_SAVE_CONFIG",
      port: normalizePort(elements.portInput.value),
      token: elements.tokenInput.value.trim(),
    });
    renderState(elements, {
      status: res?.status,
      config: res?.config,
      activeKey,
    });
    elements.saveFeedback.textContent = res?.status?.online
      ? "Saved and connected to tetherd."
      : "Saved. Start tetherd to resume syncing.";
    elements.saveFeedback.classList.remove("hidden");
  });

  elements.refreshBtn.addEventListener("click", async () => {
    const res = await sendRuntimeMessage(api, { type: "TETHER_CHECK_HEALTH" });
    renderState(elements, {
      status: res?.status,
      config: res?.config,
      activeKey,
    });
  });

  elements.pauseToggle.addEventListener("change", async () => {
    if (!activeKey) {
      return;
    }
    const res = await sendRuntimeMessage(api, {
      type: "TETHER_TOGGLE_PAUSE",
      conversationKey: activeKey,
      paused: elements.pauseToggle.checked,
    });
    renderState(elements, {
      status: res?.status,
      config: res?.config,
      activeKey,
    });
  });
}

if (typeof document !== "undefined") {
  document.addEventListener("DOMContentLoaded", () => {
    void initPopup();
  });
}
