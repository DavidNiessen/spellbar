// Static checks of a plugin's files that need no build: readable (not minified or obfuscated)
// source, no code built from text, web requests only to declared hosts, no secrets, no
// unexpected files, and size limits. Every finding is `{ severity, file, line?, rule, message }`.

import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { extname, join, relative, sep } from "node:path";
import { SIGN_OFF_CAPABILITIES, sensitive } from "./capabilities.mjs";

/** Size limits, in bytes. */
export const LIMITS = {
  /** A source file under `src/` or a canvas widget's folder. */
  sourceFile: 256 * 1024,
  /** A built module in `dist/`. */
  bundle: 1024 * 1024,
  /** The whole `.spellbar` package. */
  package: 5 * 1024 * 1024,
  /** One screenshot. */
  screenshot: 2 * 1024 * 1024,
  /** The icon. */
  icon: 512 * 1024,
};

/** The longest line readable source has; longer ones are what minifiers write. */
export const MAX_LINE = 400;

const CODE = new Set([".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs"]);
const TEXT = new Set([...CODE, ".html", ".css", ".json", ".md", ".svg", ".txt"]);
const ASSETS = new Set([
  ".png",
  ".jpg",
  ".jpeg",
  ".webp",
  ".gif",
  ".svg",
  ".woff",
  ".woff2",
  ".ttf",
  ".otf",
]);

/** Patterns of credentials that must never be committed. */
const SECRETS = [
  [/\bgh[pousr]_[A-Za-z0-9]{36,}\b/, "a GitHub token"],
  [/\bgithub_pat_[A-Za-z0-9_]{60,}\b/, "a GitHub token"],
  [/\bAKIA[0-9A-Z]{16}\b/, "an AWS access key"],
  [/\bxox[abprs]-[A-Za-z0-9-]{10,}/, "a Slack token"],
  [/\bsk-[A-Za-z0-9]{32,}\b/, "an API secret key"],
  [/\bAIza[0-9A-Za-z_-]{35}\b/, "a Google API key"],
  [/-----BEGIN (?:RSA |EC |OPENSSH |DSA )?PRIVATE KEY-----/, "a private key"],
];

/** Code that runs text as code. */
const DYNAMIC_CODE = [
  [/(?<![.\w$])eval\s*\(/, "eval"],
  [/\bnew\s+Function\s*\(/, "new Function"],
  [/(?<![.\w$])(?<!new\s+)Function\s*\(\s*["'`]/, "Function()"],
  [/\b(?:setTimeout|setInterval)\s*\(\s*["'`]/, "a timer with a string of code"],
  [/(?<![.\w$])import\s*\(\s*(?!["'`])/, "import() of a computed name"],
  [/\bdocument\s*\.\s*write\s*\(/, "document.write"],
];

/** Calls that send web requests, with their URL as the first argument. */
const REQUEST =
  /(?<![\w$])(?:fetch|useFetch|new\s+WebSocket|new\s+EventSource|spellbar\s*\.\s*fetch|XMLHttpRequest[\s\S]{0,40}?\.open\s*\(\s*["'`]\w+["'`]\s*,)\s*\(?\s*(["'`])((?:https?|wss?):\/\/[^"'`\s]+)/g;
/** Remote resources a page would load. */
const REMOTE_RESOURCE =
  /\b(?:src|href)\s*=\s*["']((?:https?:)?\/\/[^"']+)["']|@import\s+(?:url\()?["']?((?:https?:)?\/\/[^"')\s]+)|url\(\s*["']?((?:https?:)?\/\/[^"')\s]+)/g;

/** Blanks comments out, keeping strings and line breaks, so matches never come from comments. */
export function stripComments(source) {
  let out = "";
  let index = 0;
  let quote = null;
  while (index < source.length) {
    const char = source[index];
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
    } else if (char === '"' || char === "'" || char === "`") {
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

const lineOf = (text, offset) => text.slice(0, offset).split("\n").length;

/** Whether a host pattern of the manifest (`api.example.com`, `*.example.org`, `*`) allows a host. */
export function hostAllowed(pattern, host) {
  const name = pattern.toLowerCase().split(":")[0];
  if (name === "*") return true;
  if (name.startsWith("*.")) return host.endsWith(name.slice(1)) && host !== name.slice(2);
  return host === name;
}

/** The host of a URL, lowercase, without credentials or port. */
export function urlHost(url) {
  // A template literal's `${…}` ends the host as a path would.
  const authority = url.replace(/^[a-z]+:\/\//i, "").split(/[/?#$]/)[0] ?? "";
  return authority
    .replace(/^[^@]*@/, "")
    .replace(/:\d+$/, "")
    .toLowerCase();
}

/**
 * Signs that code was minified or obfuscated: very long lines, the hex names obfuscators
 * give, runs of escaped characters, or code hidden in long encoded strings.
 */
export function readabilityProblems(text) {
  const problems = [];
  const lines = text.split("\n");
  const long = lines.findIndex((line) => line.length > MAX_LINE);
  if (long !== -1) {
    problems.push({
      line: long + 1,
      message: `a line of ${lines[long].length} characters: commit readable source, not minified code (lines up to ${MAX_LINE})`,
    });
  }
  const hexNames = text.match(/\b_0x[0-9a-f]{4,}\b/g) ?? [];
  if (hexNames.length >= 3) {
    problems.push({
      message: "names like _0x1a2b are an obfuscator's: commit the original source",
    });
  }
  const escapes = text.match(/\\x[0-9a-fA-F]{2}|\\u[0-9a-fA-F]{4}/g) ?? [];
  if (escapes.length > 64 && escapes.length * 4 > text.length / 10) {
    problems.push({ message: "mostly escaped characters: commit readable source" });
  }
  const encoded = /(?:atob|fromCharCode|Buffer\.from)\s*\(\s*["'`][A-Za-z0-9+/=]{200,}/.exec(text);
  if (encoded) {
    problems.push({
      line: lineOf(text, encoded.index),
      message: "decodes a long encoded string at run time: commit what it decodes to instead",
    });
  }
  return problems;
}

/** Every file under `folder`, relative paths with `/`, dotfiles and node_modules left out. */
export function listFiles(folder, base = folder) {
  if (!existsSync(folder)) return [];
  const out = [];
  for (const name of readdirSync(folder).sort()) {
    if (name.startsWith(".") || name === "node_modules") continue;
    const path = join(folder, name);
    if (statSync(path).isDirectory()) out.push(...listFiles(path, base));
    else out.push(relative(base, path).split(sep).join("/"));
  }
  return out;
}

/** The folders of the plugin's canvas widgets, relative to its root. */
function canvasFolders(manifest) {
  return (manifest?.widgets ?? [])
    .filter((widget) => widget?.kind === "canvas" && typeof widget.entry === "string")
    .map((widget) => widget.entry.split("/").slice(0, -1).join("/"))
    .filter((folder) => folder !== "");
}

/** What a broad grant of each capability that needs a sign-off is called in a warning. */
const BROAD = {
  network: 'network to any host ("*")',
  "fs.read": "reading the whole home folder or disk",
  "fs.write": "changing the whole home folder or disk",
  shell: "running programs",
  "clipboard.history": "the clipboard history",
};

/**
 * The static checks of the plugin at `root` with `manifest`. `signOffs` is its catalogue
 * entry's maintainer sign-offs: capability → why the plugin needs it.
 */
export function staticChecks(root, manifest, signOffs = {}) {
  const problems = [];
  const add = (severity, file, rule, message, line) =>
    problems.push({ severity, file, rule, message, ...(line ? { line } : {}) });
  const network = manifest?.capabilities?.network ?? [];
  for (const key of SIGN_OFF_CAPABILITIES) {
    const value = manifest?.capabilities?.[key];
    const values = Array.isArray(value) ? value : value ? [value] : [];
    const broad = sensitive(key, values);
    if (broad && !signOffs?.[key]) {
      add(
        "warning",
        "spellbar.json",
        key,
        `${BROAD[key]} needs a maintainer's sign-off: narrow it, or a maintainer records why the plugin needs it under signOffs in spellbar-marketplace.json`,
      );
    } else if (!broad && signOffs?.[key]) {
      add(
        "warning",
        "spellbar-marketplace.json",
        key,
        `signs off ${key}, but the plugin no longer asks for it broadly: remove the sign-off`,
      );
    }
  }
  const canvas = canvasFolders(manifest);
  const files = listFiles(root).filter((file) => !file.startsWith("dist/"));
  for (const file of files) {
    const extension = extname(file).toLowerCase();
    const inSource = file.startsWith("src/");
    const inCanvas = canvas.some((folder) => file.startsWith(`${folder}/`));
    const path = join(root, file);
    const size = statSync(path).size;
    if (/\.min\.(js|css)$/.test(file)) {
      add("error", file, "readable-source", "minified files are not accepted: commit the source");
    }
    if (inSource && !CODE.has(extension) && !TEXT.has(extension) && !ASSETS.has(extension)) {
      add(
        "error",
        file,
        "unexpected-file",
        `${extension || "files without an extension"} do not belong in src/`,
      );
    }
    if ([".wasm", ".node", ".so", ".dll", ".dylib", ".exe"].includes(extension)) {
      add("error", file, "unexpected-file", "native code and WebAssembly are not accepted");
    }
    if (!TEXT.has(extension)) continue;
    const text = readFileSync(path, "utf8");
    for (const [pattern, what] of SECRETS) {
      const match = pattern.exec(text);
      if (match) {
        add(
          "error",
          file,
          "secret",
          `looks like ${what}: remove it and revoke it`,
          lineOf(text, match.index),
        );
      }
    }
    if (!(inSource || inCanvas)) continue;
    if (size > LIMITS.sourceFile) {
      add(
        "error",
        file,
        "size",
        `${Math.ceil(size / 1024)} KB; source files stay under ${LIMITS.sourceFile / 1024} KB`,
      );
    }
    if (CODE.has(extension) || extension === ".html") {
      for (const problem of readabilityProblems(text)) {
        add("error", file, "readable-source", problem.message, problem.line);
      }
    }
    if (!CODE.has(extension) && extension !== ".html" && extension !== ".css") continue;
    const code = CODE.has(extension) ? stripComments(text) : text;
    if (CODE.has(extension)) {
      for (const [pattern, what] of DYNAMIC_CODE) {
        const match = pattern.exec(code);
        if (match) {
          add(
            "error",
            file,
            "no-eval",
            `${what} runs text as code; the marketplace does not accept it`,
            lineOf(code, match.index),
          );
        }
      }
      for (const match of code.matchAll(REQUEST)) {
        const host = urlHost(match[2]);
        if (!network.some((pattern) => hostAllowed(pattern, host))) {
          add(
            "error",
            file,
            "network",
            `requests ${host}, which the manifest's network capability does not list (${network.join(", ") || "none"})`,
            lineOf(code, match.index),
          );
        }
      }
    }
    if (inCanvas && (extension === ".html" || extension === ".css")) {
      for (const match of code.matchAll(REMOTE_RESOURCE)) {
        add(
          "error",
          file,
          "remote-resource",
          `loads ${match[1] ?? match[2] ?? match[3]}: canvas widgets load only their own files`,
          lineOf(code, match.index),
        );
      }
    }
  }
  return problems;
}
