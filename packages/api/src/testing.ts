/**
 * `@spellbar/api/testing`: renders plugin commands in Node the way the plugin host does, with a
 * mock of the app behind the host APIs, so a plugin's tests run without the app.
 *
 * ```tsx
 * import { render } from "@spellbar/api/testing";
 * import Todos from "./todos";
 *
 * test("adds a to-do", async () => {
 *   const { view, host } = await render(Todos, { storage: { todos: "[]" } });
 *   await view.action("Add To-do");
 *   expect(view.find("list-item")?.props.title).toBe("New to-do");
 *   expect(host.toasts.at(-1)?.title).toBe("Added");
 * });
 * ```
 *
 * A view is the protocol tree the app receives (`{ type, props, children }`, element props in
 * `slot` children); `toJSON()` gives it with handler numbers replaced, for snapshots.
 */

import type { StorageValue, SystemStats } from "./api";
import { type ApiError, type Bridge, installBridge } from "./bridge";
import { fetch as sdkFetch } from "./fetch";
import { fromBase64, toBase64, Utf8Decoder, Utf8Encoder } from "./polyfills";
import { openViews, renderer, viewJson } from "./runtime";
import {
  type ConnectionOptions,
  MockConnections,
  type MockSocketServer,
} from "./testing-connections";
import type { WidgetProps, WidgetSize } from "./widgets";

/** A node of a rendered view. */
export interface ViewNode {
  type: string;
  props: Record<string, unknown>;
  children: ViewNode[];
}

export type { ConnectionOptions, MockSocketServer };

/** A request a plugin sent with `fetch`. */
export interface MockRequest {
  url: string;
  method: string;
  headers: Record<string, string>;
  /** The body as text. */
  body: string | undefined;
}

/** What a mocked `fetch` answers: JSON for objects, text for strings. */
export interface MockResponse {
  status?: number;
  statusText?: string;
  headers?: Record<string, string>;
  body?: string | object;
}

/** A toast as the plugin last showed it. */
export interface MockToast {
  id: number;
  style: "animated" | "success" | "failure";
  title: string;
  message: string | undefined;
}

/** How the mock app behaves. */
export interface HostOptions extends ConnectionOptions {
  /** The values `getPreferenceValues()` returns. */
  preferences?: Record<string, unknown>;
  /** Overrides of `environment`. */
  environment?: Record<string, unknown>;
  /** What `LocalStorage` holds at the start. */
  storage?: Record<string, StorageValue>;
  /** What `Cache` holds at the start. */
  cache?: Record<string, string>;
  /** The clipboard's text at the start. */
  clipboard?: string;
  /** What `getSelectedText()` returns; without it, the call fails as with no selection. */
  selectedText?: string;
  /**
   * What `getSystemStats()` returns: a fixed reading or one per call (for charts over time);
   * without it, the call fails as on a system that cannot be read.
   */
  systemStats?: SystemStats | (() => SystemStats);
  /** Answers web requests; without it every request fails. */
  fetch?: (request: MockRequest) => MockResponse | Promise<MockResponse>;
  /** What `confirmAlert` answers: a fixed answer or a function of its options. */
  confirm?: boolean | ((options: Record<string, unknown>) => boolean);
  /** Host APIs to refuse with `PermissionDenied`, such as `"clipboard.copy"` or `"fetch"`. */
  deny?: string[];
}

/** A host API call the plugin made. */
export interface HostCall {
  method: string;
  params: Record<string, unknown>;
}

function apiError(code: ApiError["code"], message: string): ApiError {
  return Object.assign(new Error(message), { code });
}

const settleTimers = (): Promise<void> =>
  new Promise((resolve) => {
    setTimeout(() => resolve(), 0);
  });

/** Waits until promises, effects and timers due now have run. */
export async function settle(rounds = 3): Promise<void> {
  for (let round = 0; round < rounds; round++) await settleTimers();
}

/** Replaces handler numbers with `"[handler]"`, so snapshots do not depend on them. */
function sanitize(node: ViewNode): ViewNode {
  const props: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(node.props)) {
    props[key] = /^on[A-Z]/.test(key) && typeof value === "number" ? "[handler]" : value;
  }
  return { type: node.type, props, children: node.children.map(sanitize) };
}

function walk(node: ViewNode, visit: (node: ViewNode) => void): void {
  visit(node);
  for (const child of node.children) walk(child, visit);
}

/** A view the plugin rendered, as the app would show it. */
export class TestView {
  /** Set when the plugin rejected a form submission. */
  rejection: { errors: Record<string, string>; message?: string } | null = null;

  constructor(
    readonly host: MockHost,
    /** The view's number in the plugin's runtime. */
    readonly id: number,
  ) {}

  /** The latest rendering. */
  get tree(): ViewNode {
    const json = viewJson(this.id);
    if (json === null) throw new Error("the view is closed");
    return JSON.parse(json) as ViewNode;
  }

  /** The rendering for snapshots: handler numbers replaced. */
  toJSON(): ViewNode {
    return sanitize(this.tree);
  }

  /** Every node of `type` (and matching `props`, when given), in tree order. */
  findAll(type: string, props: Record<string, unknown> = {}): ViewNode[] {
    const found: ViewNode[] = [];
    walk(this.tree, (node) => {
      if (
        node.type === type &&
        Object.entries(props).every(([key, value]) => node.props[key] === value)
      ) {
        found.push(node);
      }
    });
    return found;
  }

  /** The first node of `type` (and matching `props`), or `undefined`. */
  find(type: string, props: Record<string, unknown> = {}): ViewNode | undefined {
    return this.findAll(type, props)[0];
  }

  /** The titles of every action in the view (and of tray menu items). */
  actionTitles(): string[] {
    return [...this.findAll("action"), ...this.findAll("tray-item")].map((node) =>
      String(node.props.title ?? ""),
    );
  }

  /** Runs a handler of the view by its node and prop, then waits for the plugin to settle. */
  async invoke(node: ViewNode, prop: string, ...args: unknown[]): Promise<void> {
    const handler = node.props[prop];
    if (typeof handler !== "number") {
      throw new Error(`${node.type} has no ${prop} handler`);
    }
    await this.host.within(this, () => renderer.invoke(this.id, handler, args));
  }

  /**
   * Runs the action (or tray menu item) titled `title`: of the first row that has one when
   * `item` is not given, else of the row with that `id`. Presets the app carries out (copy, open…) are
   * recorded on the host instead.
   */
  async action(
    title: string,
    { item, values }: { item?: string; values?: Record<string, unknown> } = {},
  ): Promise<void> {
    const scope = item === undefined ? this.tree : this.findRow(item);
    const action = (() => {
      let found: ViewNode | undefined;
      walk(scope, (node) => {
        const isAction = node.type === "action" || node.type === "tray-item";
        if (!found && isAction && node.props.title === title) found = node;
      });
      return found;
    })();
    if (!action) {
      throw new Error(`no action “${title}”; the view has ${JSON.stringify(this.actionTitles())}`);
    }
    switch (action.props.kind) {
      case "copy":
        this.host.clipboard = String(action.props.content ?? "");
        return;
      case "paste":
        this.host.pasted.push(String(action.props.content ?? ""));
        return;
      case "openUrl":
        this.host.opened.push(String(action.props.url ?? ""));
        return;
      case "open":
        this.host.opened.push(String(action.props.target ?? ""));
        return;
      case "reveal":
        this.host.revealed.push(String(action.props.path ?? ""));
        return;
      case "submit":
        await this.invoke(action, "onAction", values ?? {});
        return;
      default:
        await this.invoke(action, "onAction");
    }
  }

  /** Submits the form with `values` through its first submit action. */
  async submit(values: Record<string, unknown>): Promise<void> {
    const action = this.find("action", { kind: "submit" });
    if (!action) throw new Error("the view has no submit action");
    this.rejection = null;
    await this.invoke(action, "onAction", values);
  }

  /** Types `text` into the search bar of a list or grid that handles search itself. */
  async search(text: string): Promise<void> {
    const root = this.tree;
    if (typeof root.props.onSearchTextChange !== "number") {
      throw new Error(`the ${root.type} filters by itself; it has no onSearchTextChange`);
    }
    await this.invoke(root, "onSearchTextChange", text);
  }

  /** Picks `value` in the search bar's dropdown. */
  async selectDropdown(value: string): Promise<void> {
    const dropdown = this.find("search-dropdown") ?? this.find("dropdown");
    if (!dropdown) throw new Error("the view has no dropdown");
    await this.invoke(dropdown, "onChange", value);
  }

  /** The row with this `id`. */
  findRow(id: string): ViewNode {
    const row =
      this.find("list-item", { id }) ??
      this.find("grid-item", { id }) ??
      this.find("widget-list-item", { id }) ??
      this.find("widget-timer", { id });
    if (!row) throw new Error(`no row “${id}”`);
    return row;
  }

  /** Waits for the plugin to settle, as after a state change or a load. */
  async settle(): Promise<void> {
    await this.host.within(this, settle);
  }

  /** Closes the view, as the app does when the user leaves it. */
  close(): void {
    renderer.release(this.id);
    this.host.views = this.host.views.filter((view) => view !== this);
  }
}

/** The mock app: what the plugin asked of it, and its state. */
export class MockHost {
  readonly calls: HostCall[] = [];
  readonly huds: string[] = [];
  readonly toasts: MockToast[] = [];
  readonly pasted: string[] = [];
  readonly opened: string[] = [];
  readonly revealed: string[] = [];
  readonly launched: Record<string, unknown>[] = [];
  readonly requests: MockRequest[] = [];
  clipboard: string | undefined;
  storage: Map<string, StorageValue>;
  cache: Map<string, string>;
  /** What the command reported with `updateCommandMetadata`. */
  subtitle: string | null | undefined;
  /** Whether the plugin asked to close the bar (or pop to root). */
  closed = false;
  /** The views on the bar's stack, the command's first. */
  views: TestView[] = [];
  /** The view a callback runs in; pushes and form errors go to it. */
  private current: TestView | null = null;
  /** WebSockets, sign-ins and AI answers: what the plugin sent and asked. */
  readonly connections: MockConnections;

  constructor(readonly options: HostOptions = {}) {
    this.clipboard = options.clipboard;
    this.storage = new Map(Object.entries(options.storage ?? {}));
    this.cache = new Map(Object.entries(options.cache ?? {}));
    this.connections = new MockConnections(options);
  }

  /** The view on top of the stack. */
  get top(): TestView | undefined {
    return this.views.at(-1);
  }

  /** Runs `fn` as a callback of `view`, then lets the plugin settle. */
  async within(view: TestView | null, fn: () => unknown): Promise<void> {
    const previous = this.current;
    this.current = view;
    try {
      await fn();
      await settle();
    } finally {
      this.current = previous;
    }
  }

  private environment(): Record<string, unknown> {
    return {
      pluginId: "test.plugin",
      pluginName: "Test",
      pluginVersion: "1.0.0",
      commandName: "test",
      commandMode: "view",
      launchType: "userInitiated",
      apiVersion: "1.0.0",
      platform: "linux",
      isDevelopment: true,
      ...this.options.environment,
    };
  }

  /** Answers a host API call. */
  async answer(method: string, params: Record<string, unknown>): Promise<unknown> {
    if (this.options.deny?.includes(method)) {
      throw apiError("PermissionDenied", `the test refuses ${method}`);
    }
    if (MockConnections.handles(method)) return this.connections.answer(method, params);
    if (method !== "fetch") return this.answerSync(method, params);
    const handler = this.options.fetch;
    const headers: Record<string, string> = {};
    for (const [name, value] of (params.headers as [string, string][]) ?? []) headers[name] = value;
    const request: MockRequest = {
      url: String(params.url),
      method: String(params.method),
      headers,
      body:
        typeof params.body === "string"
          ? new Utf8Decoder().decode(fromBase64(params.body))
          : undefined,
    };
    this.requests.push(request);
    if (!handler) throw apiError("Failed", `no response for ${request.method} ${request.url}`);
    const response = await handler(request);
    const { body } = response;
    const json = typeof body === "object";
    const text = typeof body === "string" ? body : json ? JSON.stringify(body) : "";
    const responseHeaders = Object.entries({
      ...(json ? { "content-type": "application/json" } : {}),
      ...response.headers,
    });
    return {
      url: request.url,
      status: response.status ?? 200,
      statusText: response.statusText ?? "",
      headers: responseHeaders,
      body: toBase64(new Utf8Encoder().encode(text)),
    };
  }

  /** Answers a synchronous host API call. */
  answerSync(method: string, params: Record<string, unknown>): unknown {
    if (this.options.deny?.includes(method)) {
      throw apiError("PermissionDenied", `the test refuses ${method}`);
    }
    switch (method) {
      case "showHud":
        this.huds.push(String(params.title));
        return null;
      case "showToast": {
        const toast: MockToast = {
          id: Number(params.id),
          style: params.style as MockToast["style"],
          title: String(params.title),
          message: params.message === undefined ? undefined : String(params.message),
        };
        const index = this.toasts.findIndex((other) => other.id === toast.id);
        if (index >= 0) this.toasts[index] = toast;
        else this.toasts.push(toast);
        return null;
      }
      case "hideToast":
        return null;
      case "confirmAlert": {
        const confirm = this.options.confirm ?? true;
        return typeof confirm === "function" ? confirm(params) : confirm;
      }
      case "closeBar":
      case "popToRoot":
        this.closed = true;
        return null;
      case "clipboard.copy":
        this.clipboard = String(params.text);
        return null;
      case "clipboard.paste":
        this.pasted.push(String(params.text));
        return null;
      case "clipboard.readText":
        return this.clipboard ?? null;
      case "selection.text":
        if (this.options.selectedText === undefined)
          throw apiError("Failed", "no text is selected");
        return this.options.selectedText;
      case "system.stats": {
        const stats = this.options.systemStats;
        if (stats === undefined) throw apiError("Failed", "the system load cannot be read");
        return typeof stats === "function" ? stats() : stats;
      }
      case "open":
        this.opened.push(String(params.target));
        return null;
      case "reveal":
        this.revealed.push(String(params.path));
        return null;
      case "launchCommand":
        this.launched.push(params);
        return null;
      case "updateCommandMetadata":
        this.subtitle = (params.subtitle as string | null | undefined) ?? null;
        return null;
      case "preferences":
        return this.options.preferences ?? {};
      case "environment":
        return this.environment();
      case "storage.get":
        return this.storage.get(String(params.key)) ?? null;
      case "storage.set":
        this.storage.set(String(params.key), params.value as StorageValue);
        return null;
      case "storage.remove":
        this.storage.delete(String(params.key));
        return null;
      case "storage.all":
        return Object.fromEntries(this.storage);
      case "storage.clear":
        this.storage.clear();
        return null;
      case "cache.get":
        return this.cache.get(String(params.key)) ?? null;
      case "cache.set":
        this.cache.set(String(params.key), String(params.value));
        return null;
      case "cache.remove":
        this.cache.delete(String(params.key));
        return null;
      case "cache.clear": {
        const prefix = String(params.prefix ?? "");
        for (const key of [...this.cache.keys()])
          if (key.startsWith(prefix)) this.cache.delete(key);
        return null;
      }
      case "navigation.push": {
        const view = new TestView(this, Number(params.view));
        this.views.push(view);
        return null;
      }
      case "navigation.pop":
        if (this.views.length > 1) this.views.pop()?.close();
        return null;
      case "form.reject": {
        const target = this.current ?? this.top;
        if (target) {
          target.rejection = {
            errors: (params.errors as Record<string, string>) ?? {},
            ...(typeof params.message === "string" ? { message: params.message } : {}),
          };
        }
        return null;
      }
      default:
        throw apiError("Unsupported", `${method} is not a host API the mock knows`);
    }
  }

  /** The bridge the SDK talks to. */
  bridge(): Bridge {
    return {
      callSync: (method, params) => {
        this.calls.push({ method, params: params as Record<string, unknown> });
        return this.answerSync(method, params as Record<string, unknown>);
      },
      callAsync: async (method, params) => {
        this.calls.push({ method, params: params as Record<string, unknown> });
        return this.answer(method, params as Record<string, unknown>);
      },
      update: () => {},
      setRenderer: () => {},
    };
  }
}

let active: { host: MockHost; fetch: unknown } | null = null;

/** Makes `host` the app the SDK talks to, with `fetch` going to it too. */
function activate(host: MockHost): void {
  deactivate();
  installBridge(host.bridge());
  const global = globalThis as Record<string, unknown>;
  active = { host, fetch: global.fetch };
  global.fetch = sdkFetch;
}

function deactivate(): void {
  for (const view of openViews()) renderer.release(view);
  installBridge(undefined);
  if (active) (globalThis as Record<string, unknown>).fetch = active.fetch;
  active = null;
}

/** Closes every view and detaches the mock host; call it after each test (`afterEach`). */
export function cleanup(): void {
  deactivate();
}

/** What {@link render} and {@link run} take: the mock app and the command's arguments. */
export interface LaunchOptions extends HostOptions {
  /** Values of the command's arguments. */
  arguments?: Record<string, string>;
  /** A host made earlier, to share its state between runs. */
  host?: MockHost;
}

/**
 * Renders a view command (its default export) as the plugin host does and waits for it to
 * settle. The view stays mounted until {@link cleanup}.
 */
export async function render(
  command: (props: { arguments: Record<string, string> }) => unknown,
  options: LaunchOptions = {},
): Promise<{ view: TestView; host: MockHost }> {
  const host = options.host ?? new MockHost(options);
  activate(host);
  const id = renderer.mount(command, { arguments: options.arguments ?? {} });
  const view = new TestView(host, id);
  // The first commit is the run's result, as in the host.
  renderer.snapshot(id);
  host.views.push(view);
  await host.within(view, settle);
  return { view, host };
}

/** What {@link renderWidget} takes: the mock app, and the placement's size. */
export interface WidgetOptions extends HostOptions {
  /** The size of the placement; `small` when left out. */
  size?: WidgetSize;
  /** The widget's name, as in the manifest. */
  widget?: string;
  /** A host made earlier, to share its state between runs. */
  host?: MockHost;
}

/**
 * Renders a widget (its default export) as the plugin host does and waits for it to settle.
 * The widget stays mounted until {@link cleanup}; timers and loads render it again.
 */
export async function renderWidget(
  widget: (props: WidgetProps) => unknown,
  options: WidgetOptions = {},
): Promise<{ view: TestView; host: MockHost }> {
  const host = options.host ?? new MockHost(options);
  activate(host);
  const props: WidgetProps = { widget: options.widget ?? "widget", size: options.size ?? "small" };
  const id = renderer.mount(widget, props);
  const view = new TestView(host, id);
  renderer.snapshot(id);
  host.views.push(view);
  await host.within(view, settle);
  return { view, host };
}

/**
 * Runs a `no-view` or `background` command (its default export) and waits for it to finish;
 * the host records what it asked for.
 */
export async function run(
  command: (props: { arguments: Record<string, string> }) => unknown,
  options: LaunchOptions = {},
): Promise<MockHost> {
  const host = options.host ?? new MockHost(options);
  activate(host);
  await host.within(null, () => command({ arguments: options.arguments ?? {} }));
  return host;
}
