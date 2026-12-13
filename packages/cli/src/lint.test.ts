import { describe, expect, it } from "vitest";
import { hostAllowed, stripComments } from "./analysis";
import { manifest, plugin } from "./fixtures.test-utils";
import { checkProject } from "./lint";
import { placeholderIcon } from "./png";
import { findProject } from "./project";

const README = "# Todo\n";
const icon = placeholderIcon("#000000", "#ffffff");

/** The problems of a plugin as `rule severity where: message`. */
function lint(files: Record<string, string | object | Buffer>): string[] {
  const root = plugin({ "README.md": README, "assets/icon.png": icon, ...files });
  return checkProject(findProject(root)).map((problem) => {
    const where = problem.path ?? `${problem.file.slice(root.length + 1)}:${problem.line ?? ""}`;
    return `${problem.rule} ${problem.severity} ${where}: ${problem.message}`;
  });
}

const view = (body: string) =>
  `import { List } from "@spellbar/api";\n${body}\nexport default function Todos() { return <List />; }\n`;

describe("lint", () => {
  it("passes a clean plugin", () => {
    expect(
      lint({ "spellbar.json": manifest({ icon: "assets/icon.png" }), "src/todos.tsx": view("") }),
    ).toEqual([]);
  });

  it("needs a source per command, a README and a square icon", () => {
    const problems = lint({
      "spellbar.json": manifest({ icon: "assets/small.png" }),
      "assets/small.png": placeholderIcon("#000000", "#ffffff", 128),
      "README.md": undefined as unknown as string,
    }).filter((line) => !line.startsWith("readme"));
    expect(problems).toEqual([
      "source error commands[0]: no src/todos.tsx or src/todos.ts for this command",
      "icon error assets/small.png:: is 128×128; icons are square and at least 256×256 (512×512 is best)",
    ]);
  });

  it("refuses Node modules and eval", () => {
    expect(
      lint({
        "spellbar.json": manifest({ icon: "assets/icon.png" }),
        "src/todos.tsx": view(
          'import { readFileSync } from "node:fs";\nconst path = require("path");\nconst f = new Function("x", "return x");\n// eval("in a comment")\n',
        ),
      }),
    ).toEqual([
      'no-node error src/todos.tsx:2: "node:fs" is a Node module; plugins run in @spellbar/api\'s sandbox without Node',
      'no-node error src/todos.tsx:3: "path" is a Node module; plugins run in @spellbar/api\'s sandbox without Node',
      "no-eval error src/todos.tsx:4: new Function runs text as code; the marketplace does not accept it",
    ]);
  });

  it("compares web requests and APIs with the declared capabilities", () => {
    expect(
      lint({
        "spellbar.json": manifest({
          icon: "assets/icon.png",
          capabilities: { network: ["api.example.com", "*.cdn.example.org"], selection: true },
        }),
        "src/todos.tsx": view(
          [
            'import { clipboard, fetch, useFetch } from "@spellbar/api";',
            'const a = () => fetch("https://api.example.com/todos");',
            // A template literal in the plugin's source.
            `const b = () => useFetch(\`https://img.cdn.example.org/\${1}\`);`,
            'const c = () => fetch("https://evil.example.net/steal");',
            'const d = () => clipboard.copy("x");',
          ].join("\n"),
        ),
      }),
    ).toEqual([
      'capability error src/todos.tsx:6: the plugin changes the clipboard, but the manifest does not declare "clipboard": ["write"]; the call will be refused',
      "network error src/todos.tsx:5: evil.example.net is not in the manifest's network capability (api.example.com, *.cdn.example.org); the request will be refused",
      "capability warning capabilities: selection is declared but the code never seems to use it; users are asked for less when it goes",
    ]);
  });

  it("checks WebSockets, AI and sign-ins against the capabilities", () => {
    expect(
      lint({
        "spellbar.json": manifest({
          icon: "assets/icon.png",
          capabilities: { network: ["chat.example.com"], oauth: ["example.com"] },
        }),
        "src/todos.tsx": view(
          [
            'import { AI, WebSocket } from "@spellbar/api";',
            'const a = () => new WebSocket("wss://chat.example.com/live");',
            'const b = () => new WebSocket("wss://other.example.net");',
            'const c = () => AI.ask("hi");',
          ].join("\n"),
        ),
      }),
    ).toEqual([
      'capability error src/todos.tsx:5: the plugin asks the model, but the manifest does not declare "ai": true; the call will be refused',
      "network error src/todos.tsx:4: other.example.net is not in the manifest's network capability (chat.example.com); the request will be refused",
      "capability warning capabilities: oauth is declared but the code never seems to use it; users are asked for less when it goes",
    ]);
  });

  it("checks canvas widget scripts against the capabilities too", () => {
    const widget = {
      name: "load",
      title: "Load",
      kind: "canvas",
      entry: "assets/load/index.html",
      sizes: ["small"],
    };
    const files = {
      "assets/load/index.html": '<script src="load.js"></script>',
      "assets/load/load.js": "window.spellbar.system.stats().then(draw);\neval('1');\n",
    };
    expect(
      lint({
        "spellbar.json": manifest({ icon: "assets/icon.png", commands: [], widgets: [widget] }),
        ...files,
      }),
    ).toEqual([
      "no-eval error assets/load/load.js:2: eval runs text as code; the marketplace does not accept it",
      'capability error assets/load/load.js:1: the plugin reads the system\'s load, but the manifest does not declare "system.stats": true; the call will be refused',
    ]);
    expect(
      lint({
        "spellbar.json": manifest({
          icon: "assets/icon.png",
          commands: [],
          widgets: [widget],
          capabilities: { "system.stats": true },
        }),
        ...files,
      }).filter((line) => !line.startsWith("no-eval")),
    ).toEqual([]);
  });

  it("reports manifest problems with their paths", () => {
    expect(
      lint({
        "spellbar.json": manifest({ commands: [{ name: "todos", title: "T", mode: "list" }] }),
        "src/todos.tsx": view(""),
      }),
    ).toContain(
      'manifest error commands[0].mode: unknown variant "list", expected one of "view", "no-view", "background", "tray"',
    );
  });
});

describe("analysis helpers", () => {
  it("matches host patterns like the broker", () => {
    expect(hostAllowed("api.example.com", "api.example.com", null)).toBe(true);
    expect(hostAllowed("*.example.org", "a.example.org", null)).toBe(true);
    expect(hostAllowed("*.example.org", "example.org", null)).toBe(false);
    expect(hostAllowed("localhost:8080", "localhost", 8080)).toBe(true);
    expect(hostAllowed("localhost:8080", "localhost", null)).toBe(false);
    expect(hostAllowed("*", "anything.test", 443)).toBe(true);
  });

  it("blanks comments but not strings that look like them", () => {
    expect(stripComments('a // b\nc /* d */ "// e"')).toBe('a     \nc         "// e"');
  });
});
