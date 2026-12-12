/**
 * The bridge to the app. The plugin host installs `globalThis.__spellbarApi` in every plugin
 * runtime before the SDK loads; tests install a fake with {@link installBridge}.
 *
 * Every call goes to the app, which checks it against the plugin's capabilities. A refused
 * call throws (or rejects with) an `Error` whose `code` is `PermissionDenied`.
 */

/** What the SDK hands the host so it can render views and run their callbacks. */
export interface Renderer {
  /** Renders a view command's component with its launch properties; returns the view. */
  mount(component: unknown, props: object): number;
  /** The latest rendering of a view, which from now on is sent as updates. */
  snapshot(view: number): string | null;
  /** Runs a callback of a view with its arguments. */
  invoke(view: number, handler: number, args: unknown[]): Promise<void>;
  /** The app closed a view. */
  release(view: number): void;
}

/** The functions the plugin host provides. */
export interface Bridge {
  /** Calls a host API and waits for the answer. */
  callSync(method: string, params: object): unknown;
  /** Calls a host API without blocking the plugin. */
  callAsync(method: string, params: object): Promise<unknown>;
  /** Sends a new rendering of a view the app shows. */
  update(view: number, json: string): void;
  /** Makes the SDK the renderer of view commands. */
  setRenderer(renderer: Renderer): void;
}

/** An error a host API call failed with. */
export interface ApiError extends Error {
  code: "PermissionDenied" | "InvalidArgument" | "Unsupported" | "Failed";
}

declare global {
  var __spellbarApi: Bridge | undefined;
}

let installed: Bridge | undefined;

/** Uses `bridge` instead of the plugin host's; for tests and the mock host. */
export function installBridge(bridge: Bridge | undefined): void {
  installed = bridge;
}

/** The bridge in use. */
export function bridge(): Bridge {
  const current = installed ?? globalThis.__spellbarApi;
  if (!current) {
    throw new Error("@spellbar/api only works inside Spellbar's plugin host");
  }
  return current;
}

export const callSync = (method: string, params: object = {}): unknown =>
  bridge().callSync(method, params);

export const callAsync = (method: string, params: object = {}): Promise<unknown> =>
  bridge().callAsync(method, params);
