/**
 * The tool end to end: `create` a plugin in a temporary folder, `lint` it, run its tests,
 * `build` it, and run the built commands in the real plugin host binary, speaking the host
 * protocol as the app does. The host is `SPELLBAR_PLUGIN_HOST`, or the debug build in Cargo's
 * target folder (`cargo build -p spellbar-plugin-host`); without one, the host part is skipped.
 */

import { type ChildProcessWithoutNullStreams, spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, symlinkSync } from "node:fs";
import { dirname, join } from "node:path";
import { describe, expect, it } from "vitest";
import { tempFolder } from "./fixtures.test-utils";
import { TEMPLATES } from "./templates";

const cli = join(import.meta.dirname, "..");
const repository = join(cli, "..", "..");
const binary = join(cli, "bin", "spellbar-plugin.js");

function hostProgram(): string | null {
  const name = process.platform === "win32" ? "spellbar-plugin-host.exe" : "spellbar-plugin-host";
  const candidates = [
    process.env.SPELLBAR_PLUGIN_HOST,
    process.env.CARGO_TARGET_DIR && join(process.env.CARGO_TARGET_DIR, "debug", name),
    join(repository, "target", "debug", name),
  ];
  return candidates.find((path): path is string => Boolean(path && existsSync(path))) ?? null;
}

/** Runs the command line in `cwd`. */
function tool(cwd: string, ...args: string[]): { status: number | null; output: string } {
  const result = spawnSync(process.execPath, [binary, ...args], {
    cwd,
    encoding: "utf8",
    env: { ...process.env, NO_COLOR: "1" },
  });
  return { status: result.status, output: `${result.stdout}${result.stderr}` };
}

/** Links what a plugin installs with npm to the repository's copies. */
function linkDependencies(root: string): void {
  const modules = join(root, "node_modules");
  const links: [string, string][] = [
    ["@spellbar/api", join(repository, "packages", "api")],
    ["@spellbar/cli", cli],
    ["react", join(repository, "packages", "api", "node_modules", "react")],
    ["vitest", join(cli, "node_modules", "vitest")],
  ];
  for (const [name, target] of links) {
    mkdirSync(dirname(join(modules, name)), { recursive: true });
    symlinkSync(target, join(modules, name), "dir");
  }
}

/**
 * The protocol version the host speaks, read from the Rust side so this test always speaks
 * the same one as the app.
 */
const PROTOCOL_VERSION = Number(
  /pub const PROTOCOL_VERSION: u32 = (\d+);/.exec(
    readFileSync(join(repository, "crates", "spellbar-plugin", "src", "ipc.rs"), "utf8"),
  )?.[1],
);

/** The app's side of the plugin host protocol, enough to run commands. */
class Host {
  private readonly child: ChildProcessWithoutNullStreams;
  private buffer = Buffer.alloc(0);
  private readonly waiting: {
    resolve: (message: Record<string, unknown>) => void;
    reject: (error: Error) => void;
  }[] = [];
  private readonly queue: Record<string, unknown>[] = [];
  /** Why the host can no longer answer: it exited or could not be started. */
  private ended: Error | null = null;
  private stderr = "";
  readonly api: { method: string; params: Record<string, unknown> }[] = [];
  readonly updates: Record<string, unknown>[] = [];
  readonly logs: string[] = [];
  private nextCall = 1;

  constructor(program: string) {
    this.child = spawn(program, [], { stdio: "pipe" });
    this.child.stdout.on("data", (chunk: Buffer) => {
      this.buffer = Buffer.concat([this.buffer, chunk]);
      while (this.buffer.length >= 4) {
        const length = this.buffer.readUInt32BE(0);
        if (this.buffer.length < 4 + length) break;
        const message = JSON.parse(this.buffer.subarray(4, 4 + length).toString("utf8"));
        this.buffer = this.buffer.subarray(4 + length);
        this.receive(message);
      }
    });
    // The host's own log; read so that it can never fill the pipe, and kept for failures.
    this.child.stderr.on("data", (chunk: Buffer) => {
      this.stderr += chunk.toString("utf8");
    });
    // Writing to a host that exited fails; the exit below reports why.
    this.child.stdin.on("error", () => {});
    this.child.on("error", (error) => this.end(error));
    // A host that exits answers nothing more: fail every wait at once instead of letting the
    // test run into its timeout.
    this.child.on("close", (code, signal) => {
      this.end(
        new Error(
          `the plugin host exited (${signal ?? `code ${code}`})${
            this.stderr ? `: ${this.stderr.trim()}` : ""
          }`,
        ),
      );
    });
  }

  private end(error: Error): void {
    this.ended ??= error;
    for (const waiter of this.waiting.splice(0)) waiter.reject(this.ended);
  }

  private send(message: object): void {
    if (this.ended) return;
    const body = Buffer.from(JSON.stringify(message), "utf8");
    const head = Buffer.alloc(4);
    head.writeUInt32BE(body.length, 0);
    this.child.stdin.write(Buffer.concat([head, body]));
  }

  private receive(message: Record<string, unknown>): void {
    if (message.type === "api") {
      const method = String(message.method);
      const params = message.params as Record<string, unknown>;
      this.api.push({ method, params });
      const answers: Record<string, unknown> = {
        preferences: {},
        environment: { pluginId: "acme.todo", pluginName: "Todo", pluginVersion: "1.0.0" },
      };
      this.send({ type: "apiReply", call: message.call, result: { Ok: answers[method] ?? null } });
      return;
    }
    if (message.type === "update") {
      this.updates.push(message);
      return;
    }
    if (message.type === "log") {
      this.logs.push(String(message.message));
      return;
    }
    const waiter = this.waiting.shift();
    if (waiter) waiter.resolve(message);
    else this.queue.push(message);
  }

  private next(): Promise<Record<string, unknown>> {
    const queued = this.queue.shift();
    if (queued) return Promise.resolve(queued);
    if (this.ended) return Promise.reject(this.ended);
    return new Promise((resolve, reject) => this.waiting.push({ resolve, reject }));
  }

  async hello(): Promise<Record<string, unknown>> {
    this.send({ type: "hello", protocol: PROTOCOL_VERSION });
    return this.next();
  }

  async run(command: string, mode: string, source: string): Promise<Record<string, unknown>> {
    this.send({
      type: "run",
      call: this.nextCall++,
      plugin: "acme.todo",
      command,
      mode,
      source,
      limits: { memoryBytes: 64 << 20, stackBytes: 1 << 20, sliceMs: 1000, timeoutMs: 10_000 },
      launch: { arguments: { name: "Ada" } },
    });
    return (await this.next()).outcome as Record<string, unknown>;
  }

  async action(
    view: number,
    handler: number,
    args: unknown[] = [],
  ): Promise<Record<string, unknown>> {
    this.send({ type: "action", call: this.nextCall++, plugin: "acme.todo", view, handler, args });
    return (await this.next()).outcome as Record<string, unknown>;
  }

  close(): void {
    this.send({ type: "shutdown" });
    this.child.stdin.end();
    if (!this.ended) this.child.kill();
  }
}

interface Node {
  type: string;
  props: Record<string, unknown>;
  children: Node[];
}

function find(node: Node, type: string, title?: string): Node | undefined {
  if (node.type === type && (title === undefined || node.props.title === title)) return node;
  for (const child of node.children) {
    const found = find(child, type, title);
    if (found) return found;
  }
  return undefined;
}

const program = hostProgram();

describe("a new plugin", () => {
  it.each(TEMPLATES)(
    "from the %s template passes lint and its tests, builds and packs",
    (template) => {
      const parent = tempFolder();
      const created = tool(
        parent,
        "create",
        "todo",
        "--yes",
        "--name",
        "Todo",
        "--author",
        "acme",
        "--template",
        template,
      );
      expect(created.status, created.output).toBe(0);
      const root = join(parent, "todo");
      linkDependencies(root);
      const lint = tool(root, "lint");
      expect(lint.status, lint.output).toBe(0);
      const test = tool(root, "test");
      expect(test.status, test.output).toBe(0);
      expect(test.output).toMatch(/passed/);
      const build = tool(root, "build");
      expect(build.status, build.output).toBe(0);
      const pack = tool(root, "pack", "--no-build");
      expect(pack.status, pack.output).toBe(0);
      expect(existsSync(join(root, "acme.todo-1.0.0.spellbar")), pack.output).toBe(true);
    },
  );

  it.skipIf(!program)("builds and runs in the plugin host", async () => {
    const parent = tempFolder();
    expect(
      tool(parent, "create", "todo", "--yes", "--name", "Todo", "--author", "acme").status,
    ).toBe(0);
    const root = join(parent, "todo");
    const built = tool(root, "build");
    expect(built.status, built.output).toBe(0);
    expect(built.output).toContain("built Todo: 1 command in dist/");
    const source = readFileSync(join(root, "dist", "search-fruit.js"), "utf8");
    expect(source).toContain('from "@spellbar/api"');

    const host = new Host(program as string);
    try {
      expect(await host.hello()).toMatchObject({ type: "hello", protocol: PROTOCOL_VERSION });
      const outcome = await host.run("search-fruit", "view", source);
      expect(outcome.type, JSON.stringify(outcome)).toBe("view");
      const tree = outcome.content as Node;
      expect(tree.type).toBe("list");
      expect(find(tree, "list-item")?.props.title).toBe("Apple");
      const pick = find(tree, "action", "Pick Fruit");
      expect(typeof pick?.props.onAction).toBe("number");
      const result = await host.action(outcome.view as number, pick?.props.onAction as number);
      expect(result).toEqual({ type: "done" });
      expect(host.api).toContainEqual({
        method: "showToast",
        params: expect.objectContaining({ style: "success", title: "Picked Apple" }),
      });
    } finally {
      host.close();
    }
  });

  it.skipIf(!program)("runs a no-view command built from the template", async () => {
    const parent = tempFolder();
    tool(
      parent,
      "create",
      "hello",
      "--yes",
      "--name",
      "Hello",
      "--author",
      "acme",
      "--template",
      "no-view",
    );
    const root = join(parent, "hello");
    expect(tool(root, "build").status).toBe(0);
    const host = new Host(program as string);
    try {
      await host.hello();
      const source = readFileSync(join(root, "dist", "say-hello.js"), "utf8");
      expect(await host.run("say-hello", "no-view", source)).toEqual({ type: "done" });
      expect(host.api).toContainEqual({ method: "showHud", params: { title: "Hello, Ada!" } });
    } finally {
      host.close();
    }
  });
});
