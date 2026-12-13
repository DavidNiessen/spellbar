// Runs once in every plugin context, before the SDK and any plugin code. It takes the native
// functions the host installed, hides them, and sets up console, timers, the bridge the SDK
// (`@spellbar/api`) uses, and what the host calls to run commands, callbacks, timers and the
// answers of host API calls.
(() => {
  const call = globalThis.__spellbarCall;
  const send = globalThis.__spellbarSend;
  const log = globalThis.__spellbarLog;
  const update = globalThis.__spellbarUpdate;
  const arm = globalThis.__spellbarTimer;
  const disarm = globalThis.__spellbarClearTimer;
  for (const name of [
    "__spellbarCall",
    "__spellbarSend",
    "__spellbarLog",
    "__spellbarUpdate",
    "__spellbarTimer",
    "__spellbarClearTimer",
  ]) {
    delete globalThis[name];
  }

  const describe = (value) => {
    if (typeof value === "string") return value;
    if (value instanceof Error) return value.stack ? `${value}\n${value.stack}` : String(value);
    try {
      return JSON.stringify(value) ?? String(value);
    } catch {
      return String(value);
    }
  };
  const logger =
    (level) =>
    (...values) =>
      log(level, values.map(describe).join(" "));
  globalThis.console = Object.freeze({
    log: logger("log"),
    info: logger("info"),
    warn: logger("warn"),
    error: logger("error"),
    debug: logger("debug"),
  });

  // Timers: the host keeps the deadlines and calls `fire` when one is due.
  const timers = new Map();
  let nextTimer = 1;
  const schedule = (callback, ms, args, repeat) => {
    if (typeof callback !== "function") throw new TypeError("the callback must be a function");
    const id = nextTimer++;
    const delay = Math.max(0, Number(ms) || 0);
    // Intervals run at most every 10 ms, so one cannot keep the plugin busy.
    timers.set(id, { callback, args, every: repeat ? Math.max(delay, 10) : 0 });
    arm(id, repeat ? Math.max(delay, 10) : delay);
    return id;
  };
  const clear = (id) => {
    if (timers.delete(id)) disarm(id);
  };
  globalThis.setTimeout = (callback, ms, ...args) => schedule(callback, ms, args, false);
  globalThis.setInterval = (callback, ms, ...args) => schedule(callback, ms, args, true);
  globalThis.clearTimeout = clear;
  globalThis.clearInterval = clear;
  const fire = (id) => {
    const timer = timers.get(id);
    if (!timer) return;
    if (timer.every) arm(id, timer.every);
    else timers.delete(id);
    try {
      timer.callback(...timer.args);
    } catch (error) {
      console.error(error);
    }
  };
  if (typeof globalThis.queueMicrotask !== "function") {
    globalThis.queueMicrotask = (callback) => {
      Promise.resolve()
        .then(callback)
        .catch((error) => console.error(error));
    };
  }
  if (typeof globalThis.performance !== "object") {
    const start = Date.now();
    globalThis.performance = Object.freeze({ now: () => Date.now() - start, timeOrigin: start });
  }

  // Host API calls. A synchronous call blocks the plugin until the app answers; an
  // asynchronous one returns a promise the answer settles later.
  const apiError = (answer) => {
    const error = new Error(answer.message);
    error.code = answer.code;
    return error;
  };
  const callSync = (method, params) => JSON.parse(call(method, JSON.stringify(params ?? {})));
  const waiting = new Map();
  const callAsync = (method, params) =>
    new Promise((resolve, reject) => {
      const id = send(method, JSON.stringify(params ?? {}));
      waiting.set(id, { resolve, reject });
    });
  const reply = (id, ok, json) => {
    const promise = waiting.get(id);
    if (!promise) return;
    waiting.delete(id);
    const value = JSON.parse(json);
    if (ok) promise.resolve(value);
    else promise.reject(apiError(value));
  };

  let renderer = null;
  const view = () => {
    if (!renderer) throw new TypeError("the plugin SDK did not load");
    return renderer;
  };
  const modules = new Map();

  const internals = {
    register(name, namespace) {
      modules.set(name, namespace);
    },
    // Runs a command: the component of a view or tray command or of a widget is rendered and
    // its view number returned; a tool's result is returned as JSON text; any other
    // command's function is called and awaited.
    async run(name, props, mode) {
      const command = modules.get(name)?.default;
      if (typeof command !== "function") {
        throw new TypeError("the command's module has no default export function");
      }
      if (mode === "widget") {
        // A widget is rendered with its name and the size of its placement.
        const widget = String(props.command).replace(/^widget:/, "");
        return view().mount(command, { widget, size: props.arguments?.size ?? "small" });
      }
      if (mode === "view" || mode === "tray") return view().mount(command, props);
      if (mode === "tool") {
        // A tool (`defineTool`) gets its input and answers a JSON value, sent as text.
        const result = await command(props.arguments ?? {});
        return JSON.stringify(result === undefined ? null : result);
      }
      await command(props);
      return null;
    },
    snapshot: (id) => view().snapshot(id),
    invoke: (id, handler, args) => view().invoke(id, handler, JSON.parse(args)),
    release(id) {
      renderer?.release(id);
    },
    reply,
    fire,
  };
  Object.defineProperty(globalThis, "__spellbar", { value: Object.freeze(internals) });
  Object.defineProperty(globalThis, "__spellbarApi", {
    value: Object.freeze({
      callSync,
      callAsync,
      update,
      setRenderer(value) {
        renderer = value;
      },
    }),
  });
})();
