/**
 * Reading and checking `spellbar.json`: first against the manifest's JSON Schema (the same
 * file editors and the app's tests use), then the rules the schema cannot express, which
 * the app checks too. Every problem names the path of the value, like the app does:
 * `commands[1].mode: unknown variant "viw", expected one of "view", "no-view", …`.
 */

import { existsSync, readFileSync } from "node:fs";
import { extname, join } from "node:path";
import type { ErrorObject } from "ajv";
import Ajv2020 from "ajv/dist/2020.js";
import schema from "../../../schemas/plugin-manifest.v1.json" with { type: "json" };
import { API_VERSION, MANIFEST_FILE } from "./brand";
import type { Problem } from "./output";

export type CommandMode = "view" | "no-view" | "background" | "tray";

export interface ManifestArgument {
  name: string;
  type: "text" | "password" | "dropdown";
  placeholder?: string;
  required?: boolean;
  options?: { value: string; title: string }[];
}

export interface ManifestPreference {
  name: string;
  type: string;
  title: string;
  default?: unknown;
  options?: { value: string; title: string }[];
}

export interface ManifestCommand {
  name: string;
  title: string;
  mode: CommandMode;
  description?: string;
  subtitle?: string;
  icon?: string;
  keywords?: string[];
  interval?: string;
  arguments?: ManifestArgument[];
  preferences?: ManifestPreference[];
}

/** A widget (EXT-5): a template rendered from `src/widgets/<name>.tsx`, or a canvas page. */
export interface ManifestWidget {
  name: string;
  title: string;
  description?: string;
  kind?: "template" | "canvas";
  /** The canvas widget's HTML page, relative to the plugin folder. */
  entry?: string;
  sizes: ("small" | "medium" | "large")[];
  interval?: string;
  preferences?: ManifestPreference[];
}

/** A tool the on-device model may call (AI-5), built from `src/tools/<name>.ts`. */
export interface ManifestTool {
  name: string;
  title: string;
  /** What the tool does, for the model. */
  description: string;
  /** JSON Schema of its input: an object. */
  input?: Record<string, unknown>;
  /** Keys of the plugin's capabilities it uses. */
  capabilities?: string[];
  approval?: "ask" | "ask-once" | "allow";
  confirm?: boolean;
}

export interface Capabilities {
  network?: string[];
  "fs.read"?: string[];
  "fs.write"?: string[];
  clipboard?: ("read" | "write")[];
  "clipboard.history"?: boolean;
  shell?: { cmd: string; args?: string }[];
  selection?: boolean;
  apps?: boolean;
  windows?: boolean;
  notifications?: boolean;
  "system.stats"?: boolean;
  ai?: boolean;
  "ai.tools"?: boolean;
  oauth?: string[];
}

export interface Manifest {
  id: string;
  name: string;
  version: string;
  description: string;
  author: string;
  license?: string;
  icon?: string;
  engine: string;
  categories?: string[];
  platforms?: string[];
  capabilities?: Capabilities;
  preferences?: ManifestPreference[];
  commands?: ManifestCommand[];
  widgets?: ManifestWidget[];
  tools?: ManifestTool[];
}

/** A manifest as read, with every problem found in it. */
export interface CheckedManifest {
  /** The manifest, when it is at least an object. */
  manifest: Manifest | null;
  problems: Problem[];
}

const ajv = new Ajv2020({ allErrors: true, strict: false, verbose: true });
ajv.addFormat("regex", (text: string) => {
  try {
    new RegExp(text, "u");
    return true;
  } catch {
    return false;
  }
});
const validate = ajv.compile(schema);

/** `/commands/1/mode` → `commands[1].mode`. */
export function valuePath(pointer: string): string {
  return pointer
    .split("/")
    .slice(1)
    .map((part) => part.replaceAll("~1", "/").replaceAll("~0", "~"))
    .reduce(
      (path, part) => (/^\d+$/.test(part) ? `${path}[${part}]` : path ? `${path}.${part}` : part),
      "",
    );
}

const quote = (value: unknown): string => JSON.stringify(value);

/** Turns schema errors into one message per value, in the app's words. */
function schemaProblems(errors: ErrorObject[], file: string): Problem[] {
  const seen = new Set<string>();
  const problems: Problem[] = [];
  // `oneOf`/`anyOf` report every branch; the branch errors say more.
  for (const error of errors) {
    if (error.keyword === "oneOf" || error.keyword === "anyOf" || error.keyword === "if") continue;
    // `not` forbids an interval for some modes and a default for passwords; the rules below
    // say so in words.
    if (error.keyword === "not") continue;
    let path = valuePath(error.instancePath);
    let message: string;
    switch (error.keyword) {
      case "additionalProperties": {
        const field = (error.params as { additionalProperty: string }).additionalProperty;
        message = `unknown field ${quote(field)}`;
        break;
      }
      case "required": {
        const field = (error.params as { missingProperty: string }).missingProperty;
        message = `missing field ${quote(field)}`;
        break;
      }
      case "enum": {
        const allowed = (error.params as { allowedValues: unknown[] }).allowedValues;
        message = `unknown variant ${quote(error.data)}, expected one of ${allowed.map(quote).join(", ")}`;
        break;
      }
      case "const":
        message = `must be ${quote((error.params as { allowedValue: unknown }).allowedValue)}`;
        break;
      case "pattern":
        message = `${quote(error.data)} has the wrong form`;
        break;
      default:
        message = error.message ?? "is not valid";
    }
    if (!path) path = "(manifest)";
    const key = `${path}\u0000${message}`;
    if (seen.has(key)) continue;
    seen.add(key);
    problems.push({ severity: "error", file, path, rule: "manifest", message });
  }
  return problems;
}

/** Seconds of an interval such as `15m`. */
export function intervalSeconds(interval: string): number | null {
  const match = /^(\d+)([smhd])$/.exec(interval);
  if (!match) return null;
  const units = { s: 1, m: 60, h: 3600, d: 86400 } as const;
  return Number(match[1]) * units[match[2] as keyof typeof units];
}

/** Whether a semver range like `^1.0.0` or `>=1.0.0 <2` includes `version`. */
export function rangeIncludes(range: string, version: string): boolean {
  const parse = (text: string): number[] | null => {
    const match = /^v?(\d+)(?:\.(\d+|x|\*))?(?:\.(\d+|x|\*))?(?:-[\w.-]+)?$/.exec(text.trim());
    if (!match) return null;
    return [1, 2, 3].map((index) => {
      const part = match[index];
      return part === undefined || part === "x" || part === "*" ? -1 : Number(part);
    });
  };
  const target = parse(version);
  if (!target) return false;
  const compare = (a: number[], b: number[]): number => {
    for (let index = 0; index < 3; index++) {
      const difference = (a[index] ?? 0) - (b[index] ?? 0);
      if (difference !== 0) return difference;
    }
    return 0;
  };
  const filled = (parts: number[]): number[] => parts.map((part) => Math.max(part, 0));
  return range.split("||").some((alternative) =>
    alternative
      .trim()
      .split(/\s+/)
      .filter(Boolean)
      .every((comparator) => {
        if (comparator === "*" || comparator === "x") return true;
        const match = /^(\^|~|>=|<=|>|<|=)?(.*)$/.exec(comparator);
        const operator = match?.[1] ?? "=";
        const bound = parse(match?.[2] ?? "");
        if (!bound) return false;
        const low = filled(bound);
        const order = compare(target, low);
        switch (operator) {
          case "^": {
            const [major = 0, minor = 0] = low;
            const high =
              major > 0
                ? [major + 1, 0, 0]
                : minor > 0
                  ? [0, minor + 1, 0]
                  : [0, 0, (low[2] ?? 0) + 1];
            return order >= 0 && compare(target, high) < 0;
          }
          case "~": {
            const high =
              bound[1] === -1 ? [(low[0] ?? 0) + 1, 0, 0] : [low[0] ?? 0, (low[1] ?? 0) + 1, 0];
            return order >= 0 && compare(target, high) < 0;
          }
          case ">=":
            return order >= 0;
          case "<=":
            return order <= 0;
          case ">":
            return order > 0;
          case "<":
            return order < 0;
          default:
            // `1` or `1.2` match the whole major or minor.
            return bound.every((part, index) => part === -1 || part === target[index]);
        }
      }),
  );
}

/** The rules the schema cannot express. */
function ruleProblems(manifest: Manifest, root: string, file: string): Problem[] {
  const problems: Problem[] = [];
  const add = (path: string, message: string): void => {
    problems.push({ severity: "error", file, path, rule: "manifest", message });
  };
  if (typeof manifest.engine === "string" && !rangeIncludes(manifest.engine, API_VERSION)) {
    add("engine", `${quote(manifest.engine)} does not include the plugin API ${API_VERSION}`);
  }
  const asset = (path: string, relative: string | undefined): void => {
    if (typeof relative !== "string") return;
    const extension = extname(relative).toLowerCase();
    if (extension !== ".png" && extension !== ".svg") {
      add(path, `${quote(relative)} must be a PNG or SVG file`);
    } else if (!existsSync(join(root, relative))) {
      add(path, `${quote(relative)} does not exist`);
    }
  };
  asset("icon", manifest.icon);
  const unique = (path: string, kind: string, names: (string | undefined)[]): void => {
    const seen = new Set<string>();
    names.forEach((name, index) => {
      if (typeof name !== "string") return;
      if (seen.has(name))
        add(`${path}[${index}].name`, `another ${kind} is already named ${quote(name)}`);
      seen.add(name);
    });
  };
  const preferences = Array.isArray(manifest.preferences) ? manifest.preferences : [];
  unique(
    "preferences",
    "preference",
    preferences.map((preference) => preference?.name),
  );
  const pluginPreferences = new Set(preferences.map((preference) => preference?.name));
  const commands = Array.isArray(manifest.commands) ? manifest.commands : [];
  unique(
    "commands",
    "command",
    commands.map((command) => command?.name),
  );
  commands.forEach((command, index) => {
    if (!command || typeof command !== "object") return;
    const path = `commands[${index}]`;
    asset(`${path}.icon`, command.icon);
    const takesInterval = command.mode === "background" || command.mode === "tray";
    if (command.interval !== undefined) {
      const seconds = intervalSeconds(command.interval);
      if (!takesInterval) add(`${path}.interval`, `${command.mode} commands have no interval`);
      else if (seconds !== null && seconds < 60) {
        add(`${path}.interval`, `interval ${quote(command.interval)} is shorter than one minute`);
      }
    }
    const args = Array.isArray(command.arguments) ? command.arguments : [];
    if (args.length > 0 && command.mode !== "view" && command.mode !== "no-view") {
      add(`${path}.arguments`, `${command.mode} commands take no arguments`);
    }
    unique(
      `${path}.arguments`,
      "argument",
      args.map((argument) => argument?.name),
    );
    args.forEach((argument, at) => {
      if (argument?.type === "dropdown" && !argument.options?.length) {
        add(`${path}.arguments[${at}].options`, "a dropdown needs options");
      }
    });
    const own = Array.isArray(command.preferences) ? command.preferences : [];
    unique(
      `${path}.preferences`,
      "preference",
      own.map((preference) => preference?.name),
    );
    own.forEach((preference, at) => {
      if (pluginPreferences.has(preference?.name)) {
        add(
          `${path}.preferences[${at}].name`,
          `${quote(preference.name)} is already a preference of the plugin`,
        );
      }
    });
  });
  const widgets = Array.isArray(manifest.widgets) ? manifest.widgets : [];
  unique(
    "widgets",
    "widget",
    widgets.map((widget) => widget?.name),
  );
  widgets.forEach((widget, index) => {
    if (!widget || typeof widget !== "object") return;
    const path = `widgets[${index}]`;
    const sizes = Array.isArray(widget.sizes) ? widget.sizes : [];
    if (new Set(sizes).size !== sizes.length) add(`${path}.sizes`, "a size is listed twice");
    if (widget.interval !== undefined) {
      const seconds = intervalSeconds(widget.interval);
      if (seconds !== null && seconds < 60) {
        add(`${path}.interval`, `interval ${quote(widget.interval)} is shorter than one minute`);
      }
    }
    if (widget.kind === "canvas" && typeof widget.entry === "string") {
      if (!existsSync(join(root, widget.entry))) {
        add(`${path}.entry`, `${quote(widget.entry)} does not exist`);
      }
    }
    const own = Array.isArray(widget.preferences) ? widget.preferences : [];
    unique(
      `${path}.preferences`,
      "preference",
      own.map((preference) => preference?.name),
    );
    own.forEach((preference, at) => {
      if (pluginPreferences.has(preference?.name)) {
        add(
          `${path}.preferences[${at}].name`,
          `${quote(preference.name)} is already a preference of the plugin`,
        );
      }
    });
  });
  const tools = Array.isArray(manifest.tools) ? manifest.tools : [];
  unique(
    "tools",
    "tool",
    tools.map((tool) => tool?.name),
  );
  if (tools.length > 0 && !manifest.capabilities?.["ai.tools"]) {
    add("capabilities", `tools need the ${quote("ai.tools")} capability`);
  }
  const declared = new Set(Object.keys(manifest.capabilities ?? {}));
  tools.forEach((tool, index) => {
    if (!tool || typeof tool !== "object") return;
    (Array.isArray(tool.capabilities) ? tool.capabilities : []).forEach((key, at) => {
      if (typeof key === "string" && !declared.has(key)) {
        add(
          `tools[${index}].capabilities[${at}]`,
          `${quote(key)} is not a capability the plugin declares`,
        );
      }
    });
  });
  return problems;
}

/** Reads and checks the manifest of the plugin at `root`. */
export function readManifest(root: string): CheckedManifest {
  const file = join(root, MANIFEST_FILE);
  let text: string;
  try {
    text = readFileSync(file, "utf8");
  } catch {
    return {
      manifest: null,
      problems: [
        {
          severity: "error",
          file,
          rule: "manifest",
          message: `no ${MANIFEST_FILE}: run this in a plugin folder or create one`,
        },
      ],
    };
  }
  return checkManifest(text, root, file);
}

/** Checks manifest text; `root` is the plugin folder its paths are relative to. */
export function checkManifest(
  text: string,
  root: string,
  file = join(root, MANIFEST_FILE),
): CheckedManifest {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch (error) {
    return {
      manifest: null,
      problems: [
        {
          severity: "error",
          file,
          rule: "manifest",
          message: `not valid JSON: ${(error as Error).message}`,
        },
      ],
    };
  }
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return {
      manifest: null,
      problems: [{ severity: "error", file, rule: "manifest", message: "must be a JSON object" }],
    };
  }
  const problems = validate(value) ? [] : schemaProblems(validate.errors ?? [], file);
  const manifest = value as Manifest;
  problems.push(...ruleProblems(manifest, root, file));
  return { manifest, problems };
}
