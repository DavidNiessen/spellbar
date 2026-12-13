/**
 * What a plugin's sources do, found without running them: the modules they import, the SDK
 * APIs they call, the web hosts they fetch from or open WebSockets to, and `eval`. Detection is textual, so it sees
 * what is written plainly (`fetch("https://api.example.com/…")`) and stays quiet about what
 * it cannot know (`fetch(url)`).
 */

import { readFileSync } from "node:fs";
import { SDK_PACKAGE } from "./brand";
import { isNodeBuiltin } from "./bundle";
import type { Capabilities } from "./manifest";
import type { Problem, Severity } from "./output";

/** A place in a source file. */
export interface Place {
  file: string;
  line: number;
  column: number;
}

/** What one or more source files use. */
export interface Usage {
  imports: (Place & { specifier: string })[];
  /** SDK and web APIs that need a capability, by capability key. */
  capabilities: Map<string, Place[]>;
  /** Hosts of URLs passed to `fetch`, `useFetch` or `new WebSocket` as literals. */
  hosts: (Place & { host: string; port: number | null })[];
  evals: (Place & { what: string })[];
}

/** Blanks comments out (keeping line breaks), so matches never come from them. */
export function stripComments(source: string): string {
  let out = "";
  let index = 0;
  let quote: string | null = null;
  while (index < source.length) {
    const char = source[index] ?? "";
    const next = source[index + 1];
    if (quote) {
      out += char;
      if (char === "\\") {
        out += next ?? "";
        index += 2;
        continue;
      }
      if (char === quote) quote = null;
      index++;
      continue;
    }
    if (char === '"' || char === "'" || char === "`") {
      quote = char;
      out += char;
      index++;
    } else if (char === "/" && next === "/") {
      while (index < source.length && source[index] !== "\n") {
        out += " ";
        index++;
      }
    } else if (char === "/" && next === "*") {
      const end = source.indexOf("*/", index + 2);
      const stop = end === -1 ? source.length : end + 2;
      out += source.slice(index, stop).replace(/[^\n]/g, " ");
      index = stop;
    } else {
      out += char;
      index++;
    }
  }
  return out;
}

function placeOf(file: string, text: string, offset: number): Place {
  const before = text.slice(0, offset);
  const line = before.split("\n").length;
  return { file, line, column: offset - before.lastIndexOf("\n") };
}

/** The SDK APIs that need a capability, by the capability they need. */
const SDK_CAPABILITIES: [RegExp, string][] = [
  [/\bclipboard\s*\.\s*(copy|paste)\s*\(/g, "clipboard.write"],
  [/\bclipboard\s*\.\s*readText\s*\(/g, "clipboard.read"],
  [/\bgetSelectedText\s*\(/g, "selection"],
  [/\bgetSystemStats\s*\(|\bspellbar\s*\.\s*system\s*\.\s*stats\s*\(/g, "system.stats"],
  [/(?<![.\w])(fetch|useFetch)\s*\(|\bnew\s+WebSocket\s*\(/g, "network"],
  [/\bAI\s*\.\s*(ask|stream)\s*\(|(?<![.\w])useAI\s*\(/g, "ai"],
  [/\bnew\s+OAuthClient\s*\(/g, "oauth"],
];

const URL_CALL =
  /(?<![.\w])(fetch|useFetch|new\s+WebSocket)\s*\(\s*(["'`])(https?|wss?):\/\/([^/"'`?#\s$]+)/g;
const IMPORT =
  /(?:\bimport\s+(?:[\w*{}\s,]+\s+from\s+)?|\bexport\s+[\w*{}\s,]+\s+from\s+|\bimport\s*\(\s*|\brequire\s*\(\s*)(["'])([^"']+)\1/g;
const EVAL = /(?<![.\w])(eval\s*\(|new\s+Function\s*\()/g;

/** Analyses source files. */
export function analyse(files: string[]): Usage {
  const usage: Usage = { imports: [], capabilities: new Map(), hosts: [], evals: [] };
  for (const file of files) {
    let text: string;
    try {
      text = stripComments(readFileSync(file, "utf8"));
    } catch {
      continue;
    }
    for (const match of text.matchAll(IMPORT)) {
      usage.imports.push({ ...placeOf(file, text, match.index), specifier: match[2] ?? "" });
    }
    for (const [pattern, capability] of SDK_CAPABILITIES) {
      for (const match of text.matchAll(pattern)) {
        const places = usage.capabilities.get(capability) ?? [];
        places.push(placeOf(file, text, match.index));
        usage.capabilities.set(capability, places);
      }
    }
    for (const match of text.matchAll(URL_CALL)) {
      const authority = (match[4] ?? "").replace(/^[^@]*@/, "").toLowerCase();
      const [host = "", port] = authority.split(":");
      usage.hosts.push({
        ...placeOf(file, text, match.index),
        host,
        port: port ? Number(port) : null,
      });
    }
    for (const match of text.matchAll(EVAL)) {
      usage.evals.push({
        ...placeOf(file, text, match.index),
        what: (match[1] ?? "").startsWith("eval") ? "eval" : "new Function",
      });
    }
  }
  return usage;
}

/** Whether a manifest host pattern (`api.example.com`, `*.example.org`, `*`) allows a host. */
export function hostAllowed(pattern: string, host: string, port: number | null): boolean {
  if (pattern === "*") return true;
  const [name = "", patternPort] = pattern.toLowerCase().split(":");
  if (patternPort !== undefined && Number(patternPort) !== port) return false;
  if (name.startsWith("*.")) return host.endsWith(name.slice(1)) && host !== name.slice(2);
  return host === name;
}

/** Whether the manifest declares what a capability key found in the code needs. */
function declares(capabilities: Capabilities, key: string): boolean {
  switch (key) {
    case "clipboard.write":
      return capabilities.clipboard?.includes("write") ?? false;
    case "clipboard.read":
      return capabilities.clipboard?.includes("read") ?? false;
    case "selection":
      return capabilities.selection === true;
    case "system.stats":
      return capabilities["system.stats"] === true;
    case "network":
      return (capabilities.network?.length ?? 0) > 0;
    case "ai":
      return capabilities.ai === true;
    case "oauth":
      return (capabilities.oauth?.length ?? 0) > 0;
    default:
      return true;
  }
}

const DESCRIPTIONS: Record<string, [string, string]> = {
  "clipboard.write": ["changes the clipboard", '"clipboard": ["write"]'],
  "clipboard.read": ["reads the clipboard", '"clipboard": ["read"]'],
  selection: ["reads the selected text", '"selection": true'],
  "system.stats": ["reads the system's load", '"system.stats": true'],
  network: ["sends web requests", '"network": ["<host>"]'],
  ai: ["asks the model", '"ai": true'],
  oauth: ["signs in with OAuth", '"oauth": ["<provider host>"]'],
};

/**
 * Compares what the code uses with what the manifest declares. `undeclared` is the severity
 * of an API used without its capability (it fails at run time); capabilities never used are
 * warnings, since the code may use them in ways the analysis cannot see.
 */
export function capabilityProblems(
  usage: Usage,
  capabilities: Capabilities,
  manifestFile: string,
  undeclared: Severity,
): Problem[] {
  const problems: Problem[] = [];
  for (const [key, places] of usage.capabilities) {
    if (declares(capabilities, key)) continue;
    const [what, declaration] = DESCRIPTIONS[key] ?? [key, key];
    for (const place of places) {
      problems.push({
        severity: undeclared,
        ...place,
        rule: "capability",
        message: `the plugin ${what}, but the manifest does not declare ${declaration}; the call will be refused`,
      });
    }
  }
  const network = capabilities.network ?? [];
  for (const use of usage.hosts) {
    if (
      network.length === 0 ||
      network.some((pattern) => hostAllowed(pattern, use.host, use.port))
    ) {
      continue;
    }
    problems.push({
      severity: "error",
      file: use.file,
      line: use.line,
      column: use.column,
      rule: "network",
      message: `${use.host} is not in the manifest's network capability (${network.join(", ")}); the request will be refused`,
    });
  }
  const used = (key: string): boolean => usage.capabilities.has(key);
  const unused: [boolean, string][] = [
    [network.length > 0 && !used("network"), "network"],
    [
      (capabilities.clipboard?.includes("write") ?? false) && !used("clipboard.write"),
      'clipboard "write"',
    ],
    [
      (capabilities.clipboard?.includes("read") ?? false) && !used("clipboard.read"),
      'clipboard "read"',
    ],
    [capabilities.selection === true && !used("selection"), "selection"],
    [capabilities["system.stats"] === true && !used("system.stats"), "system.stats"],
    [capabilities.ai === true && !used("ai"), "ai"],
    [(capabilities.oauth?.length ?? 0) > 0 && !used("oauth"), "oauth"],
  ];
  for (const [isUnused, name] of unused) {
    if (!isUnused) continue;
    problems.push({
      severity: "warning",
      file: manifestFile,
      path: "capabilities",
      rule: "capability",
      message: `${name} is declared but the code never seems to use it; users are asked for less when it goes`,
    });
  }
  return problems;
}

/** Imports a plugin cannot use, and `eval`. */
export function codeProblems(usage: Usage): Problem[] {
  const problems: Problem[] = [];
  for (const use of usage.imports) {
    if (isNodeBuiltin(use.specifier)) {
      problems.push({
        severity: "error",
        file: use.file,
        line: use.line,
        column: use.column,
        rule: "no-node",
        message: `"${use.specifier}" is a Node module; plugins run in ${SDK_PACKAGE}'s sandbox without Node`,
      });
    }
  }
  for (const use of usage.evals) {
    problems.push({
      severity: "error",
      file: use.file,
      line: use.line,
      column: use.column,
      rule: "no-eval",
      message: `${use.what} runs text as code; the marketplace does not accept it`,
    });
  }
  return problems;
}
