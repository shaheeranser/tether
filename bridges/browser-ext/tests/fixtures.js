/**
 * Minimal sanitized DOM fixture builders for offline adapter testing.
 * Zero external dependencies; mirrors the real DOM subset queried by adapters.
 */

export function createMockNode({
  tagName = "div",
  attrs = {},
  className = "",
  text = "",
  streamingAncestor = false,
} = {}) {
  return {
    tagName: tagName.toUpperCase(),
    className,
    textContent: text,
    innerText: text,
    getAttribute(name) {
      return Object.prototype.hasOwnProperty.call(attrs, name)
        ? String(attrs[name])
        : null;
    },
    closest(selector) {
      if (
        streamingAncestor &&
        (selector.includes('data-is-streaming="true"') ||
          selector.includes('aria-busy="true"'))
      ) {
        return { tagName: "DIV" };
      }
      return null;
    },
  };
}

function matchesSimpleSelector(node, selector) {
  const s = selector.trim();
  if (s === "[data-message-author-role]") {
    return node.getAttribute("data-message-author-role") !== null;
  }
  const attrEq = s.match(/^\[([a-zA-Z0-9_-]+)="([^"]+)"\]$/);
  if (attrEq) {
    return node.getAttribute(attrEq[1]) === attrEq[2];
  }
  if (s.startsWith(".")) {
    const cls = s.slice(1);
    return node.className.split(/\s+/).includes(cls);
  }
  return node.tagName.toLowerCase() === s.toLowerCase();
}

export function createMockDocument({ title = "", nodes = [] } = {}) {
  const doc = {
    title,
    body: { tagName: "BODY" },
    nodes: [...nodes],
    querySelectorAll(selectorList) {
      const parts = selectorList.split(",").map((part) => part.trim());
      return doc.nodes.filter((node) =>
        parts.some((part) => matchesSimpleSelector(node, part)),
      );
    },
  };
  return doc;
}

export function chatgptFixtureDoc({ includeFollowUp = false, includeStreaming = false } = {}) {
  const nodes = [
    createMockNode({
      attrs: { "data-message-author-role": "user" },
      text: "Design a local-first context engine in Rust.",
    }),
    createMockNode({
      attrs: { "data-message-author-role": "assistant" },
      text: "Use SQLite WAL + FTS5 with a single-line NDJSON UDS protocol.",
    }),
  ];
  if (includeFollowUp) {
    nodes.push(
      createMockNode({
        attrs: { "data-message-author-role": "user" },
        text: "How should browser chats authenticate to /ingest?",
      }),
      createMockNode({
        attrs: { "data-message-author-role": "assistant" },
        text: "Bind strictly to 127.0.0.1 with a 256-bit bearer token and extension Origin check.",
      }),
    );
  }
  if (includeStreaming) {
    nodes.push(
      createMockNode({
        attrs: {
          "data-message-author-role": "assistant",
          "data-is-streaming": "true",
        },
        text: "Partial streaming token...",
      }),
    );
  }
  return createMockDocument({
    title: "Local-first context engine | ChatGPT",
    nodes,
  });
}

export function claudeFixtureDoc({ includeStreaming = false } = {}) {
  const nodes = [
    createMockNode({
      attrs: { "data-testid": "user-message" },
      text: "Compare WAL vs DELETE journal mode for concurrent readers.",
    }),
    createMockNode({
      attrs: { "data-testid": "assistant-message" },
      text: "WAL allows concurrent readers without blocking single-writer ingestion.",
    }),
    createMockNode({
      className: "font-user-message",
      text: "Should we add busy_timeout=5000?",
    }),
    createMockNode({
      className: "font-claude-message",
      text: "Yes, PRAGMA busy_timeout = 5000 prevents transient SQLITE_BUSY errors.",
    }),
  ];
  if (includeStreaming) {
    nodes.push(
      createMockNode({
        attrs: { "data-testid": "assistant-message" },
        text: "Still typing...",
        streamingAncestor: true,
      }),
    );
  }
  return createMockDocument({
    title: "SQLite WAL design - Claude",
    nodes,
  });
}

export function geminiFixtureDoc({ includeBusy = false } = {}) {
  const nodes = [
    createMockNode({
      tagName: "user-query",
      text: "How should branch-lineage filtering handle sibling worktrees?",
    }),
    createMockNode({
      tagName: "model-response",
      text: "Exclude unmerged sibling branches and surface active file overlaps via branch_leases.",
    }),
  ];
  if (includeBusy) {
    nodes.push(
      createMockNode({
        tagName: "model-response",
        attrs: { "aria-busy": "true" },
        text: "Generating...",
      }),
    );
  }
  return createMockDocument({
    title: "Branch lineage filtering - Google Gemini",
    nodes,
  });
}
