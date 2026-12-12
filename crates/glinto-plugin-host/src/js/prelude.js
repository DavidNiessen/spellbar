// Runs once in every plugin context, before any plugin code. It takes the two native
// functions the host installed, hides them, and sets up console, the bridge the
// "@glinto/api" module uses, and what the host calls to run commands and actions.
(() => {
  const call = globalThis.__glintoCall;
  const log = globalThis.__glintoLog;
  delete globalThis.__glintoCall;
  delete globalThis.__glintoLog;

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

  const callSync = (method, params) => JSON.parse(call(method, JSON.stringify(params ?? {})));
  const callAsync = (method, params) =>
    new Promise((resolve, reject) => {
      try {
        resolve(callSync(method, params));
      } catch (error) {
        reject(error);
      }
    });

  const modules = new Map();
  const views = new Map();
  let nextView = 1;
  let nextHandler = 1;

  // A view is plain data. The only functions allowed in it are action handlers under the
  // key "onAction"; each is replaced by a number the app sends back to run it.
  const render = (view) => {
    const handlers = new Map();
    const json = JSON.stringify(view, (key, value) => {
      if (typeof value !== "function") return value;
      if (key !== "onAction") {
        throw new TypeError(`"${key}" is a function; only "onAction" may be one in a view`);
      }
      const id = nextHandler++;
      handlers.set(id, value);
      return id;
    });
    const id = nextView++;
    views.set(id, handlers);
    return [id, json];
  };

  const internals = {
    register(name, namespace) {
      modules.set(name, namespace);
    },
    async run(name, props) {
      const command = modules.get(name)?.default;
      if (typeof command !== "function") {
        throw new TypeError("the command's module has no default export function");
      }
      return command(props);
    },
    render(view) {
      if (view === undefined || view === null || typeof view !== "object") return null;
      return render(view);
    },
    async invoke(view, handler) {
      const action = views.get(view)?.get(handler);
      if (typeof action !== "function")
        throw new ReferenceError("the action is no longer available");
      await action();
    },
    release(view) {
      views.delete(view);
    },
  };
  Object.defineProperty(globalThis, "__glinto", { value: Object.freeze(internals) });
  Object.defineProperty(globalThis, "__glintoApi", {
    value: Object.freeze({ callSync, callAsync }),
  });
})();
