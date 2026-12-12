import { describe, expect, it } from "vitest";
import bridge from "../../src-tauri/src/canvas_bridge.js?raw";

interface Bridge {
  size: string;
  visible: boolean;
  storage: { get(key: string): Promise<unknown> };
  fetch(
    url: string,
    init?: { method?: string; body?: string },
  ): Promise<{ status: number; text(): Promise<string> }>;
}

type Message = Record<string, unknown>;

/**
 * Runs the bridge against a stand-in for the frame's window: its parent records what the
 * bridge posts, its timers record their delays and animation frames run on request.
 */
function load() {
  const sent: Message[] = [];
  const delays: number[] = [];
  const frames: ((time: number) => void)[] = [];
  const parent = { postMessage: (message: Message) => sent.push(message) };
  const frame = Object.assign(new EventTarget(), {
    parent,
    setTimeout: (_handler: unknown, ms: number) => delays.push(ms),
    setInterval: (_handler: unknown, ms: number) => delays.push(ms),
    clearTimeout: () => {},
    clearInterval: () => {},
    requestAnimationFrame: (callback: (time: number) => void) => frames.push(callback),
    cancelAnimationFrame: () => {},
  }) as unknown as EventTarget & { spellbar?: Bridge };
  new Function("window", bridge)(frame);
  const receive = (data: Message, source: unknown = parent) =>
    frame.dispatchEvent(
      Object.assign(new Event("message"), { data: { spellbar: 1, ...data }, source }),
    );
  return { frame, api: frame.spellbar as Bridge, sent, delays, frames, receive };
}

describe("the canvas bridge", () => {
  it("says it is ready and answers calls through the window that shows it", async () => {
    const { api, sent, receive } = load();
    expect(sent).toEqual([{ spellbar: 1, type: "ready" }]);
    const value = api.storage.get("k");
    const call = sent.at(-1);
    expect(call).toMatchObject({ type: "call", method: "storage.get", params: { key: "k" } });
    receive({ type: "result", id: call?.id, result: 42 });
    await expect(value).resolves.toBe(42);
  });

  it("sends request bodies as base64 and reads answers back", async () => {
    const { api, sent, receive } = load();
    const response = api.fetch("https://api.example.com/", { method: "POST", body: "hi" });
    const call = sent.at(-1);
    expect(call?.params).toEqual({
      url: "https://api.example.com/",
      method: "POST",
      headers: [],
      body: btoa("hi"),
    });
    receive({
      type: "result",
      id: call?.id,
      result: { status: 200, headers: [], body: btoa("ok") },
    });
    const answer = await response;
    expect(answer.status).toBe(200);
    await expect(answer.text()).resolves.toBe("ok");
  });

  it("ignores messages from anywhere but its parent, and cannot be replaced", async () => {
    const { frame, api, sent, receive } = load();
    const value = api.storage.get("k");
    const id = sent.at(-1)?.id;
    receive({ type: "result", id, result: "forged" }, frame);
    receive({ type: "result", id, result: "real" });
    await expect(value).resolves.toBe("real");
    expect(() => {
      frame.spellbar = {} as Bridge;
    }).toThrow();
  });

  it("follows size and visibility, and answers pings", () => {
    const { api, sent, receive } = load();
    receive({ type: "size", size: "large" });
    receive({ type: "visibility", visible: false });
    expect(api.size).toBe("large");
    expect(api.visible).toBe(false);
    receive({ type: "ping", ping: 5 });
    expect(sent.at(-1)).toMatchObject({ type: "pong", ping: 5 });
  });

  it("keeps timers from running too often, and slower while hidden", () => {
    const { frame, delays, receive } = load();
    const run = frame as unknown as { setTimeout(h: () => void, ms: number): void };
    run.setTimeout(() => {}, 0);
    run.setTimeout(() => {}, 500);
    receive({ type: "visibility", visible: false });
    run.setTimeout(() => {}, 0);
    expect(delays).toEqual([100, 500, 1000]);
  });

  it("asks for no animation frames while hidden", () => {
    const { frame, frames, receive } = load();
    const animate = frame as unknown as { requestAnimationFrame(callback: () => void): number };
    receive({ type: "visibility", visible: false });
    let ran = 0;
    animate.requestAnimationFrame(() => ran++);
    expect(frames).toHaveLength(0);
    receive({ type: "visibility", visible: true });
    expect(frames).toHaveLength(1);
    frames[0]?.(1000);
    expect(ran).toBe(1);
  });
});
