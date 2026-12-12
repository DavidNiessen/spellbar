import { createServer, type Socket } from "node:net";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { controlEndpoint, DevSession, NotRunningError } from "./control";
import { tempFolder } from "./fixtures.test-utils";

describe("control socket", () => {
  it("finds the app's socket like the app does", () => {
    expect(controlEndpoint({ XDG_RUNTIME_DIR: "/run/user/1000" }, "linux")).toBe(
      "/run/user/1000/spellbar/control.sock",
    );
    expect(controlEndpoint({ XDG_RUNTIME_DIR: "relative", TMPDIR: "/tmp" }, "darwin")).toMatch(
      /^\/tmp\/spellbar-\d+\/control\.sock$/,
    );
    expect(controlEndpoint({ USERNAME: "Ada Lovelace" }, "win32")).toBe(
      "\\\\.\\pipe\\spellbar-control-Ada_Lovelace",
    );
  });

  it("opens a development session, streams logs and reloads", async () => {
    const path = join(tempFolder(), "control.sock");
    const received: unknown[] = [];
    let client: Socket | undefined;
    const server = createServer((socket) => {
      client = socket;
      socket.setEncoding("utf8");
      let buffer = "";
      socket.on("data", (chunk: string) => {
        buffer += chunk;
        for (let at = buffer.indexOf("\n"); at >= 0; at = buffer.indexOf("\n")) {
          const message = JSON.parse(buffer.slice(0, at));
          buffer = buffer.slice(at + 1);
          received.push(message);
          const status = {
            plugin: { id: "acme.todo", name: "Todo", version: "1.0.0", commands: [] },
            problems: [],
            rendered: message.type === "reload" ? 1 : 0,
            closed: 0,
          };
          socket.write(`${JSON.stringify({ type: "status", status })}\n`);
          if (message.version) {
            socket.write(
              `${JSON.stringify({ type: "log", log: { plugin: "acme.todo", level: "log", message: "hi" } })}\n`,
            );
          }
        }
      });
    });
    await new Promise<void>((resolve) => server.listen(path, resolve));
    try {
      const { session, status } = await DevSession.open(path, "/plugins/todo");
      expect(status.plugin?.name).toBe("Todo");
      const log = await new Promise((resolve) => {
        session.onLog = resolve;
      });
      expect(log).toEqual({ plugin: "acme.todo", level: "log", message: "hi" });
      const reloaded = new Promise((resolve) => {
        session.onStatus = resolve;
      });
      session.reload();
      expect(await reloaded).toMatchObject({ rendered: 1 });
      const closed = new Promise((resolve) => {
        session.onClose = resolve;
      });
      client?.end();
      expect(await closed).toBeNull();
      expect(received).toEqual([
        { version: 1, message: { type: "develop", folder: "/plugins/todo" } },
        { type: "reload" },
      ]);
    } finally {
      server.close();
    }
  });

  it("tells when the app does not run, and passes on its refusals", async () => {
    await expect(DevSession.open(join(tempFolder(), "none.sock"), "/x")).rejects.toBeInstanceOf(
      NotRunningError,
    );
    const path = join(tempFolder(), "control.sock");
    const server = createServer((socket) => {
      socket.write(`${JSON.stringify({ type: "failed", message: "/x has no spellbar.json" })}\n`);
    });
    await new Promise<void>((resolve) => server.listen(path, resolve));
    try {
      await expect(DevSession.open(path, "/x")).rejects.toThrow("/x has no spellbar.json");
    } finally {
      server.close();
    }
  });
});
