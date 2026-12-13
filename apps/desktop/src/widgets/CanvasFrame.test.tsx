import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  CanvasFrame,
  MAX_MEMORY_BYTES,
  MAX_PENDING_CALLS,
  PING_MS,
  UNRESPONSIVE_MS,
} from "./CanvasFrame";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

function setup(call = vi.fn(async (): Promise<unknown> => "answer")) {
  render(
    <CanvasFrame
      instance="w7"
      url="/canvas/acme.widgets/orbit/index.html"
      title="Orbit"
      size="medium"
      visible
      call={call}
    />,
  );
  const frame = screen.getByTitle("Orbit") as HTMLIFrameElement;
  const target = frame.contentWindow as Window;
  const posted = vi.spyOn(target, "postMessage").mockImplementation(() => {});
  const send = (data: unknown, source: MessageEventSource | null = target) =>
    act(() => {
      window.dispatchEvent(new MessageEvent("message", { data, source }));
    });
  const sent = () => posted.mock.calls.map(([message]) => message as Record<string, unknown>);
  return { frame, call, send, sent };
}

describe("canvas frames", () => {
  it("are sandboxed to scripts alone, without a referrer", () => {
    const { frame } = setup();
    expect(frame.getAttribute("sandbox")).toBe("allow-scripts");
    expect(frame.getAttribute("referrerpolicy")).toBe("no-referrer");
    expect(frame.getAttribute("src")).toBe("/canvas/acme.widgets/orbit/index.html");
  });

  it("answer their bridge's calls for their own placement", async () => {
    const { call, send, sent } = setup();
    send({ spellbar: 1, type: "ready" });
    expect(sent().slice(0, 2)).toEqual([
      { spellbar: 1, type: "size", size: "medium" },
      { spellbar: 1, type: "visibility", visible: true },
    ]);
    send({ spellbar: 1, type: "call", id: 3, method: "storage.get", params: { key: "k" } });
    expect(call).toHaveBeenCalledWith("w7", "storage.get", { key: "k" });
    await waitFor(() =>
      expect(sent()).toContainEqual({ spellbar: 1, type: "result", id: 3, result: "answer" }),
    );
  });

  it("are told the window's theme, and again when it changes", async () => {
    const root = document.documentElement;
    root.dataset.theme = "light";
    root.dataset.themeId = "spellbar.ember";
    root.style.setProperty("--g-accent", "#c2410c");
    const { send, sent } = setup();
    send({ spellbar: 1, type: "ready" });
    expect(sent()).toContainEqual({
      spellbar: 1,
      type: "theme",
      theme: { appearance: "light", id: "spellbar.ember", tokens: { accent: "#c2410c" } },
    });
    root.dataset.theme = "dark";
    await waitFor(() =>
      expect(sent()).toContainEqual({
        spellbar: 1,
        type: "theme",
        theme: { appearance: "dark", id: "spellbar.ember", tokens: { accent: "#c2410c" } },
      }),
    );
    root.style.removeProperty("--g-accent");
    delete root.dataset.themeId;
  });

  it("pass failures back and ignore messages from anywhere else", async () => {
    const call = vi.fn(async (): Promise<unknown> => {
      throw { kind: "failed", message: "PermissionDenied: no" };
    });
    const { send, sent } = setup(call);
    send({ spellbar: 1, type: "call", id: 1, method: "fetch", params: {} }, window);
    send({ type: "call", id: 2, method: "fetch" });
    expect(call).not.toHaveBeenCalled();
    send({ spellbar: 1, type: "call", id: 4, method: "fetch", params: {} });
    await waitFor(() =>
      expect(sent()).toContainEqual({
        spellbar: 1,
        type: "result",
        id: 4,
        error: "PermissionDenied: no",
      }),
    );
  });

  it("refuse calls beyond the limit while others wait", () => {
    const call = vi.fn(() => new Promise<unknown>(() => {}));
    const { send, sent } = setup(call);
    for (let id = 1; id <= MAX_PENDING_CALLS + 1; id++)
      send({ spellbar: 1, type: "call", id, method: "environment", params: {} });
    expect(call).toHaveBeenCalledTimes(MAX_PENDING_CALLS);
    expect(sent()).toContainEqual({
      spellbar: 1,
      type: "result",
      id: MAX_PENDING_CALLS + 1,
      error: "Too many calls at once",
    });
  });

  it("are unloaded when they stop answering", () => {
    vi.useFakeTimers();
    const { send, sent } = setup();
    send({ spellbar: 1, type: "ready" });
    act(() => vi.advanceTimersByTime(PING_MS));
    expect(sent()).toContainEqual({ spellbar: 1, type: "ping", ping: 1 });
    send({ spellbar: 1, type: "pong", ping: 1, memory: null });
    act(() => vi.advanceTimersByTime(UNRESPONSIVE_MS + PING_MS * 2));
    expect(screen.queryByTitle("Orbit")).toBeNull();
    expect(screen.getByRole("status").textContent).toContain("Orbit stopped responding");
    act(() => screen.getByRole("button", { name: "Restart" }).click());
    expect(screen.getByTitle("Orbit")).toBeTruthy();
  });

  it("are unloaded when they use too much memory", () => {
    const { send } = setup();
    send({ spellbar: 1, type: "ready" });
    send({ spellbar: 1, type: "pong", ping: 1, memory: MAX_MEMORY_BYTES + 1 });
    expect(screen.getByRole("status").textContent).toContain("used too much memory");
  });
});
