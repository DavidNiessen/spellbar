/**
 * Host APIs: feedback in the bar, the clipboard, storage, navigation outside views and the
 * system. Each call goes to the app, which checks it against the plugin's capabilities.
 */

import { callAsync, callSync } from "./bridge";

// ---------------------------------------------------------------------------------------
// Feedback

/** Closes the bar and shows a short message. */
export async function showHud(title: string): Promise<void> {
  await callAsync("showHud", { title: String(title) });
}

/** How a toast looks. */
export type ToastStyle = "animated" | "success" | "failure";

export interface ToastOptions {
  /** `animated` shows progress, for work that is still going on. Defaults to `success`. */
  style?: ToastStyle;
  title: string;
  message?: string;
}

let nextToast = 1;

/** A toast in the bar. Changing its properties updates it in place. */
export class Toast {
  static readonly Style = {
    Animated: "animated",
    Success: "success",
    Failure: "failure",
  } as const satisfies Record<string, ToastStyle>;

  readonly id = nextToast++;
  #style: ToastStyle;
  #title: string;
  #message: string | undefined;
  #updating = false;

  constructor(options: ToastOptions) {
    this.#style = options.style ?? "success";
    this.#title = String(options.title);
    this.#message = options.message;
  }

  get style(): ToastStyle {
    return this.#style;
  }
  set style(style: ToastStyle) {
    this.#style = style;
    this.#update();
  }
  get title(): string {
    return this.#title;
  }
  set title(title: string) {
    this.#title = String(title);
    this.#update();
  }
  get message(): string | undefined {
    return this.#message;
  }
  set message(message: string | undefined) {
    this.#message = message;
    this.#update();
  }

  /** Changes made one after another (style, then title) go to the app as one update. */
  #update(): void {
    if (this.#updating) return;
    this.#updating = true;
    queueMicrotask(() => {
      this.#updating = false;
      void this.show();
    });
  }

  /** Shows the toast, or updates it. */
  async show(): Promise<void> {
    await callAsync("showToast", {
      id: this.id,
      style: this.#style,
      title: this.#title,
      ...(this.#message === undefined ? {} : { message: this.#message }),
    });
  }

  /** Hides the toast. */
  async hide(): Promise<void> {
    await callAsync("hideToast", { id: this.id });
  }
}

/** Shows a toast in the bar and returns it, so it can be updated. */
export async function showToast(options: ToastOptions): Promise<Toast> {
  const toast = new Toast(options);
  await toast.show();
  return toast;
}

/** Options of {@link confirmAlert}. */
export interface AlertOptions {
  title: string;
  message?: string;
  primaryAction?: { title?: string; style?: "default" | "destructive" };
}

/** Asks the user to confirm; resolves `true` when they do. */
export async function confirmAlert(options: AlertOptions): Promise<boolean> {
  const answer = await callAsync("confirmAlert", {
    title: String(options.title),
    ...(options.message ? { message: options.message } : {}),
    confirmTitle: options.primaryAction?.title ?? "OK",
    destructive: options.primaryAction?.style === "destructive",
  });
  return answer === true;
}

/** Closes the bar. */
export async function closeBar(): Promise<void> {
  await callAsync("closeBar");
}

/** Goes back to root search with the bar open. */
export async function popToRoot(): Promise<void> {
  await callAsync("popToRoot");
}

// ---------------------------------------------------------------------------------------
// Clipboard and selection

/** The clipboard; needs the `clipboard` capability. */
export const clipboard = Object.freeze({
  /** Puts text on the clipboard (`clipboard: ["write"]`). */
  copy: async (text: string | number): Promise<void> => {
    await callAsync("clipboard.copy", { text: String(text) });
  },
  /** Pastes text into the app the user worked in (`clipboard: ["write"]`). */
  paste: async (text: string | number): Promise<void> => {
    await callAsync("clipboard.paste", { text: String(text) });
  },
  /** The clipboard's text, or `undefined` (`clipboard: ["read"]`). */
  readText: async (): Promise<string | undefined> =>
    ((await callAsync("clipboard.readText")) as string | null) ?? undefined,
});

/** The text selected in the frontmost app; needs the `selection` capability. */
export async function getSelectedText(): Promise<string> {
  const text = (await callAsync("selection.text")) as string | null;
  if (text === null || text === undefined) {
    throw Object.assign(new Error("No text is selected"), { code: "Failed" });
  }
  return text;
}

// ---------------------------------------------------------------------------------------
// System

/** How busy the computer is. A part is `null` where the system cannot be read. */
export interface SystemStats {
  /** When the reading was taken, in milliseconds since the Unix epoch. */
  timestamp: number;
  /** Processor use over all cores, 0 to 100, since the reading before. */
  cpu: { usage: number } | null;
  /** Memory in use and in all, in bytes. */
  memory: { used: number; total: number } | null;
  /** Network throughput over all interfaces but loopback, in bytes. */
  network: {
    receivedPerSecond: number;
    transmittedPerSecond: number;
    receivedTotal: number;
    transmittedTotal: number;
  } | null;
}

/**
 * Reads CPU, memory and network use; needs the `system.stats` capability. Readings less than a
 * second apart are the same reading, and rates are measured since the reading before, so the
 * first one after the app starts reports no CPU or network use.
 */
export async function getSystemStats(): Promise<SystemStats> {
  return (await callAsync("system.stats")) as SystemStats;
}

// ---------------------------------------------------------------------------------------
// Opening things and other commands

/** Opens a web or mail link, or a file or folder (which needs `fs.read` for its path). */
export async function open(target: string): Promise<void> {
  await callAsync("open", { target: String(target) });
}

/** Shows a file or folder in the file manager; needs `fs.read` for its path. */
export async function reveal(path: string): Promise<void> {
  await callAsync("reveal", { path: String(path) });
}

/** Options of {@link launchCommand}. */
export interface LaunchOptions {
  /** The name of a command of this plugin. */
  name: string;
  /** Values of its arguments, by name. */
  arguments?: Record<string, string>;
}

/**
 * Runs another command of this plugin once the current action finishes: a view command opens
 * on top of the current view, other commands run in the background.
 */
export async function launchCommand(options: LaunchOptions): Promise<void> {
  await callAsync("launchCommand", {
    name: String(options.name),
    arguments: options.arguments ?? {},
  });
}

/**
 * Sets the subtitle of a command in root search; for background commands that report
 * something, such as a count. `null` restores the manifest's subtitle.
 */
export async function updateCommandMetadata(metadata: { subtitle?: string | null }): Promise<void> {
  await callAsync("updateCommandMetadata", { subtitle: metadata.subtitle ?? null });
}

// ---------------------------------------------------------------------------------------
// Preferences and environment

/** The values of the plugin's and the running command's preferences, by name. */
export function getPreferenceValues<T extends object = Record<string, unknown>>(): T {
  return callSync("preferences") as T;
}

/** About the running command and the app. */
export interface Environment {
  readonly pluginId: string;
  readonly pluginName: string;
  readonly pluginVersion: string;
  readonly commandName: string;
  readonly commandMode: "view" | "no-view" | "background" | "tray";
  /** `userInitiated` when the user started the command, `background` for scheduled runs. */
  readonly launchType: "userInitiated" | "background";
  readonly apiVersion: string;
  readonly platform: "macos" | "windows" | "linux";
  readonly isDevelopment: boolean;
}

const environmentKeys = [
  "pluginId",
  "pluginName",
  "pluginVersion",
  "commandName",
  "commandMode",
  "launchType",
  "apiVersion",
  "platform",
  "isDevelopment",
] as const;

/** About the running command and the app; read when a property is used. */
export const environment: Environment = Object.freeze(
  Object.defineProperties(
    {},
    Object.fromEntries(
      environmentKeys.map((key) => [
        key,
        {
          enumerable: true,
          get: () => (callSync("environment") as Record<string, unknown>)[key],
        },
      ]),
    ),
  ),
) as Environment;

// ---------------------------------------------------------------------------------------
// Storage

/** A value {@link LocalStorage} keeps. */
export type StorageValue = string | number | boolean;

/** The plugin's own key-value storage, kept by the app; needs no capability. */
export const LocalStorage = Object.freeze({
  async getItem<T extends StorageValue = StorageValue>(key: string): Promise<T | undefined> {
    const value = await callAsync("storage.get", { key: String(key) });
    return (value ?? undefined) as T | undefined;
  },
  async setItem(key: string, value: StorageValue): Promise<void> {
    await callAsync("storage.set", { key: String(key), value });
  },
  async removeItem(key: string): Promise<void> {
    await callAsync("storage.remove", { key: String(key) });
  },
  async allItems(): Promise<Record<string, StorageValue>> {
    return (await callAsync("storage.all")) as Record<string, StorageValue>;
  },
  async clear(): Promise<void> {
    await callAsync("storage.clear");
  },
});

/**
 * A synchronous, size-limited cache of strings, kept by the app between runs. The oldest
 * entries go first when the plugin's cache is full.
 */
export class Cache {
  readonly #namespace: string;

  constructor(options: { namespace?: string } = {}) {
    this.#namespace = options.namespace ?? "";
  }

  #key(key: string): string {
    return this.#namespace ? `${this.#namespace}/${key}` : String(key);
  }

  get(key: string): string | undefined {
    return (callSync("cache.get", { key: this.#key(key) }) as string | null) ?? undefined;
  }

  has(key: string): boolean {
    return this.get(key) !== undefined;
  }

  set(key: string, value: string): void {
    callSync("cache.set", { key: this.#key(key), value: String(value) });
  }

  remove(key: string): void {
    callSync("cache.remove", { key: this.#key(key) });
  }

  clear(): void {
    callSync("cache.clear", { prefix: this.#namespace ? `${this.#namespace}/` : "" });
  }
}
