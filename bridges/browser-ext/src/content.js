/**
 * Content-script bootstrap for supported web chat surfaces
 * (chatgpt.com, claude.ai, gemini.google.com).
 *
 * Site adapters and DOM observation are wired in M06-T02 via src/capture.js.
 * Fails silently in the page if the extension context or daemon is unavailable (M06-R3).
 */
(() => {
  const api = globalThis.browser ?? globalThis.chrome;
  if (!api?.runtime?.getURL) {
    return;
  }

  import(api.runtime.getURL("src/capture.js"))
    .then((mod) => {
      if (typeof mod?.startCapture === "function") {
        mod.startCapture({
          doc: globalThis.document,
          win: globalThis.window,
          sendMessage: (msg) =>
            new Promise((resolve) => {
              try {
                api.runtime.sendMessage(msg, (response) => {
                  // Ignore chrome.runtime.lastError so page UI is never disrupted (M06-R3).
                  void api.runtime.lastError;
                  resolve(response ?? null);
                });
              } catch {
                resolve(null);
              }
            }),
        });
      }
    })
    .catch(() => {
      // M06-R3: never throw or disrupt host chat UI.
    });
})();
