// The bridge of a canvas widget's frame (EXT-5). Spellbar loads it before the widget's own
// scripts. It gives the frame a narrow API over postMessage, which the window that shows the
// frame answers, and keeps the frame cheap: animation frames stop while it is hidden and are
// capped at 30 per second, and timers run no more often than every 100 ms (every second
// while hidden). The window that shows the frame pings it and unloads a frame that stops
// answering.
(() => {
  // biome-ignore lint/suspicious/noRedundantUseStrict: the page loads this as a classic script, not a module
  "use strict";
  const parentWindow = window.parent;
  const MIN_TIMER_MS = 100;
  const HIDDEN_TIMER_MS = 1000;
  const FRAME_MS = 1000 / 30;
  let visible = true;
  let size = "medium";
  let nextId = 1;
  const pending = new Map();
  const sizeListeners = new Set();
  const themeListeners = new Set();
  let theme = { appearance: "dark", id: "spellbar.default", tokens: {} };
  // The page's own root gets the theme as `--spellbar-*` custom properties and `data-theme`,
  // so a stylesheet can follow the app's look without script.
  let themed = [];
  const applyTheme = () => {
    const root = document.documentElement;
    for (const name of themed) root.style.removeProperty(name);
    themed = [];
    for (const [key, value] of Object.entries(theme.tokens)) {
      const name = `--spellbar-${key}`;
      root.style.setProperty(name, value);
      themed.push(name);
    }
    root.dataset.theme = theme.appearance;
    root.style.colorScheme = theme.appearance;
  };

  const post = (message) => parentWindow.postMessage({ spellbar: 1, ...message }, "*");

  const call = (method, params) =>
    new Promise((resolve, reject) => {
      const id = nextId++;
      pending.set(id, { resolve, reject });
      post({ type: "call", id, method, params: params ?? {} });
    });

  // Timers: never more often than every 100 ms, and every second while hidden.
  const nativeSetTimeout = window.setTimeout.bind(window);
  const nativeSetInterval = window.setInterval.bind(window);
  const nativeClearTimeout = window.clearTimeout.bind(window);
  const nativeClearInterval = window.clearInterval.bind(window);
  const clamp = (ms) => Math.max(Number(ms) || 0, visible ? MIN_TIMER_MS : HIDDEN_TIMER_MS);
  window.setTimeout = (handler, ms, ...args) => nativeSetTimeout(handler, clamp(ms), ...args);
  window.setInterval = (handler, ms, ...args) => nativeSetInterval(handler, clamp(ms), ...args);
  window.clearTimeout = nativeClearTimeout;
  window.clearInterval = nativeClearInterval;

  // Animation frames: at most 30 a second, none while hidden.
  const nativeRequestFrame = window.requestAnimationFrame.bind(window);
  const nativeCancelFrame = window.cancelAnimationFrame.bind(window);
  let waiting = new Map();
  let lastFrame = 0;
  let scheduled = 0;
  let nextFrameId = 1;
  const tick = (time) => {
    scheduled = 0;
    if (!visible || !waiting.size) return;
    if (time - lastFrame < FRAME_MS - 1) {
      scheduled = nativeRequestFrame(tick);
      return;
    }
    lastFrame = time;
    const callbacks = waiting;
    waiting = new Map();
    for (const callback of callbacks.values()) {
      try {
        callback(time);
      } catch (error) {
        console.error(error);
      }
    }
  };
  const schedule = () => {
    if (visible && !scheduled && waiting.size) scheduled = nativeRequestFrame(tick);
  };
  window.requestAnimationFrame = (callback) => {
    const id = nextFrameId++;
    waiting.set(id, callback);
    schedule();
    return id;
  };
  window.cancelAnimationFrame = (id) => {
    waiting.delete(id);
  };

  window.addEventListener("message", (event) => {
    if (event.source !== parentWindow) return;
    const message = event.data;
    if (message?.spellbar !== 1) return;
    switch (message.type) {
      case "result": {
        const call = pending.get(message.id);
        if (!call) return;
        pending.delete(message.id);
        if (message.error) call.reject(new Error(message.error));
        else call.resolve(message.result);
        return;
      }
      case "visibility":
        visible = Boolean(message.visible);
        if (visible) schedule();
        else if (scheduled) {
          nativeCancelFrame(scheduled);
          scheduled = 0;
        }
        return;
      case "size":
        size = String(message.size);
        for (const listener of sizeListeners) listener(size);
        return;
      case "theme": {
        const next = message.theme ?? {};
        const tokens = {};
        for (const [key, value] of Object.entries(next.tokens ?? {}))
          if (/^[a-z0-9-]+$/.test(key)) tokens[key] = String(value);
        theme = Object.freeze({
          appearance: next.appearance === "light" ? "light" : "dark",
          id: String(next.id ?? "spellbar.default"),
          tokens: Object.freeze(tokens),
        });
        applyTheme();
        for (const listener of themeListeners) listener(theme);
        return;
      }
      case "ping": {
        const memory = performance.memory ? performance.memory.usedJSHeapSize : null;
        post({ type: "pong", ping: message.ping, memory });
        return;
      }
    }
  });

  const api = {
    /** The widget's size: "small", "medium" or "large". */
    get size() {
      return size;
    },
    /** Calls `listener` with the new size when the widget is resized. */
    onResize(listener) {
      sizeListeners.add(listener);
      return () => sizeListeners.delete(listener);
    },
    /**
     * The app's look: `appearance` ("light" or "dark"), the theme's `id` and its design
     * `tokens` (such as `accent`, `text`, `panel`, `radius-md`), which the page's root also
     * has as `--spellbar-<token>` custom properties.
     */
    get theme() {
      return theme;
    },
    /** Calls `listener` with the new look when the user switches theme or appearance. */
    onThemeChange(listener) {
      themeListeners.add(listener);
      return () => themeListeners.delete(listener);
    },
    /** Whether the widget is on screen; animations pause while it is not. */
    get visible() {
      return visible;
    },
    storage: {
      get: (key) => call("storage.get", { key }),
      set: (key, value) => call("storage.set", { key, value }),
      remove: (key) => call("storage.remove", { key }),
      all: () => call("storage.all", {}),
    },
    preferences: () => call("preferences", {}),
    environment: () => call("environment", {}),
    /** A web request, allowed by the plugin's `network` capability. */
    fetch: async (url, init = {}) => {
      const body =
        init.body == null
          ? null
          : btoa(String.fromCharCode(...new TextEncoder().encode(String(init.body))));
      const response = await call("fetch", {
        url: String(url),
        method: init.method ?? "GET",
        headers: Object.entries(init.headers ?? {}).map(([name, value]) => [name, String(value)]),
        body,
      });
      const bytes = Uint8Array.from(atob(response.body ?? ""), (char) => char.charCodeAt(0));
      const text = new TextDecoder().decode(bytes);
      return {
        status: response.status,
        ok: response.status >= 200 && response.status < 300,
        headers: response.headers,
        text: async () => text,
        json: async () => JSON.parse(text),
      };
    },
    /** Opens a web or mail link in the browser. */
    open: (url) => call("open", { url: String(url) }),
    system: {
      /** CPU, memory and network use, allowed by the plugin's `system.stats` capability. */
      stats: () => call("system.stats", {}),
    },
  };
  Object.freeze(api.storage);
  Object.freeze(api.system);
  Object.defineProperty(window, "spellbar", { value: Object.freeze(api) });
  post({ type: "ready" });
})();
