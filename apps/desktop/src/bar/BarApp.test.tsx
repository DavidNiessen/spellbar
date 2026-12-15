import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Backend } from "../ipc/backend";
import { createMockBackend } from "../ipc/mock";
import type { SearchResponse } from "../ipc/types";
import { BarApp, searchPlaceholder } from "./BarApp";

afterEach(cleanup);

function setup(backend: Backend = createMockBackend()) {
  const user = userEvent.setup();
  render(<BarApp backend={backend} platform="linux" vibrancy={false} startShown />);
  const input = screen.getByRole("combobox", { name: "Search for apps and commands" });
  return { user, backend, input };
}

/** The request the UI sends to run an action of a root result. */
function request(query: string, itemId: string, actionId: string, more: object = {}) {
  return expect.objectContaining({ query, itemId, actionId, ...more });
}

function results() {
  return within(screen.getByRole("listbox", { name: "Results" })).queryAllByRole("option");
}

function selectedTitle() {
  return results()
    .find((option) => option.getAttribute("aria-selected") === "true")
    ?.textContent?.trim();
}

describe("BarApp", () => {
  it("opens on the recent items with the first one selected", async () => {
    const { input } = setup();
    await waitFor(() => expect(results()).toHaveLength(5));
    expect(document.activeElement).toBe(input);
    expect(selectedTitle()).toMatch(/^Terminal/);
    expect(input.getAttribute("aria-activedescendant")).toBe(results()[0]?.id);
  });

  it("filters as you type and moves the selection with the keyboard", async () => {
    const { user, input } = setup();
    await user.type(input, "term");
    // Two apps, then the fallback commands.
    await waitFor(() => expect(results()).toHaveLength(3));
    expect(selectedTitle()).toMatch(/^Terminal/);

    await user.keyboard("{ArrowDown}");
    expect(selectedTitle()).toMatch(/^Telegram Desktop/);
    await user.keyboard("{ArrowDown}");
    expect(selectedTitle()).toMatch(/^Search the Web/);
    // Single steps wrap around at the ends.
    await user.keyboard("{ArrowDown}");
    expect(selectedTitle()).toMatch(/^Terminal/);
    await user.keyboard("{Control>}p{/Control}");
    expect(selectedTitle()).toMatch(/^Search the Web/);
    expect(input.getAttribute("aria-activedescendant")).toBe(results()[2]?.id);
  });

  it("runs the primary action on Enter and starts the next session empty", async () => {
    const backend = createMockBackend();
    const runAction = vi.spyOn(backend, "runAction");
    const { user, input } = setup(backend);
    await user.type(input, "notes");
    await waitFor(() => expect(selectedTitle()).toMatch(/^Notes/));

    await user.keyboard("{Enter}");
    expect(runAction).toHaveBeenCalledWith(request("notes", "apps:notes", "open"));
    await waitFor(() => expect(input).toHaveProperty("value", ""));
    expect(screen.getByRole("main", { name: "Spellbar" }).dataset.phase).toBe("hidden");

    act(() => backend.show());
    await waitFor(() => expect(selectedTitle()).toMatch(/^Notes/));
  });

  it("answers calculations inline", async () => {
    const backend = createMockBackend();
    const runAction = vi.spyOn(backend, "runAction");
    const { user, input } = setup(backend);
    await user.type(input, "12 * 7");
    const answer = await screen.findByRole("option", { name: "12 * 7 equals 84" });
    expect(answer.getAttribute("aria-selected")).toBe("true");

    // mod+Enter runs the secondary action (paste).
    await user.keyboard("{Control>}{Enter}{/Control}");
    expect(runAction).toHaveBeenCalledWith(request("12 * 7", "calculator:answer", "paste"));
  });

  it("clears the query on the first Escape and hides on the second", async () => {
    const backend = createMockBackend();
    const hideBar = vi.spyOn(backend, "hideBar");
    const { user, input } = setup(backend);
    await user.type(input, "mail");
    await user.keyboard("{Escape}");
    expect(input).toHaveProperty("value", "");
    expect(hideBar).not.toHaveBeenCalled();

    await user.keyboard("{Escape}");
    expect(screen.getByRole("main", { name: "Spellbar" }).dataset.phase).toBe("hiding");
    await waitFor(() => expect(hideBar).toHaveBeenCalledOnce());
  });

  it("opens the action panel, filters actions and returns focus when it closes", async () => {
    const backend = createMockBackend();
    const runAction = vi.spyOn(backend, "runAction");
    const { user, input } = setup(backend);
    await user.type(input, "term");
    await waitFor(() => expect(selectedTitle()).toMatch(/^Terminal/));

    await user.keyboard("{Control>}k{/Control}");
    const panel = screen.getByRole("dialog", { name: "Actions for Terminal" });
    const actionSearch = within(panel).getByRole("combobox", { name: "Search actions" });
    expect(document.activeElement).toBe(actionSearch);
    expect(
      within(panel)
        .getAllByRole("option")
        .map((option) => option.textContent),
    ).toEqual([
      "Open Application↵",
      expect.stringMatching(/^Show in File Manager/),
      expect.stringMatching(/^Copy Path/),
      expect.stringMatching(/^Add to Favorites/),
      "Set Alias…",
      "Set Hotkey…",
      expect.stringMatching(/^Copy Deep Link/),
    ]);

    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.activeElement).toBe(input);
    expect(input).toHaveProperty("value", "term");

    await user.keyboard("{Control>}k{/Control}");
    await user.keyboard("copy p");
    const options = within(screen.getByRole("dialog")).getAllByRole("option");
    expect(options).toHaveLength(1);
    await user.keyboard("{Enter}");
    expect(runAction).toHaveBeenCalledWith(request("term", "apps:terminal", "copy-path"));
  });

  it("runs an item's own shortcut without opening the panel", async () => {
    const backend = createMockBackend();
    const runAction = vi.spyOn(backend, "runAction");
    const { user, input } = setup(backend);
    await user.type(input, "term");
    await waitFor(() => expect(selectedTitle()).toMatch(/^Terminal/));
    await user.keyboard("{Control>}{Shift>}c{/Shift}{/Control}");
    expect(runAction).toHaveBeenCalledWith(request("term", "apps:terminal", "copy-path"));
  });

  it("runs the nth result with mod+digit", async () => {
    const backend = createMockBackend();
    const runAction = vi.spyOn(backend, "runAction");
    const { user, input } = setup(backend);
    await user.type(input, "term");
    await waitFor(() => expect(results()).toHaveLength(3));
    await user.keyboard("{Control>}2{/Control}");
    expect(runAction).toHaveBeenCalledWith(request("term", "apps:telegram-desktop", "open"));
  });

  it("shows a friendly empty state when not even a fallback is offered", async () => {
    const backend = createMockBackend();
    vi.spyOn(backend, "search").mockResolvedValue({ sections: [], scope: null });
    const { user, input } = setup(backend);
    await user.type(input, "xyzzy");
    expect(await screen.findByText("No results for “xyzzy”")).toBeTruthy();
  });

  it("reports a failed action in the footer and stays open", async () => {
    const backend = createMockBackend();
    vi.spyOn(backend, "runAction").mockRejectedValue({
      kind: "failed",
      message: "The application could not be started",
    });
    const { user, input } = setup(backend);
    await user.type(input, "maps");
    await waitFor(() => expect(selectedTitle()).toMatch(/^Maps/));
    await user.keyboard("{Enter}");
    expect(await screen.findByText("The application could not be started")).toBeTruthy();
    expect(screen.getByRole("main", { name: "Spellbar" }).dataset.phase).toBe("shown");
  });

  it("ignores responses that arrive after a newer query", async () => {
    const backend = createMockBackend();
    const pending = new Map<string, (response: SearchResponse) => void>();
    vi.spyOn(backend, "search").mockImplementation(
      (query) => new Promise((resolve) => pending.set(query, resolve)),
    );
    const { user, input } = setup(backend);
    await waitFor(() => expect(results()).toHaveLength(5));
    await user.type(input, "ab");
    // Answer with real responses for other queries so the winner is recognisable.
    const reference = createMockBackend();
    const newer = await reference.search("notes", null);
    const older = await reference.search("mail", null);

    await act(async () => pending.get("ab")?.(newer));
    await act(async () => pending.get("a")?.(older));
    expect(results().map((option) => option.textContent?.trim())).toEqual([
      expect.stringMatching(/^Notes/),
      expect.stringMatching(/^Search the Web/),
    ]);
  });

  it("appears when the bar was shown before the page could listen", async () => {
    const backend = createMockBackend();
    // As with `spellbar toggle` at startup: the window is shown while the page is still loading.
    backend.show();
    render(<BarApp backend={backend} platform="linux" vibrancy={false} />);
    await waitFor(() =>
      expect(screen.getByRole("main", { name: "Spellbar" }).dataset.phase).toBe("shown"),
    );
    expect(document.activeElement).toBe(
      screen.getByRole("combobox", { name: "Search for apps and commands" }),
    );
  });

  it("subscribes to window events once, not on every keystroke", async () => {
    const backend = createMockBackend();
    const onBarShown = vi.spyOn(backend, "onBarShown");
    const { user, input } = setup(backend);
    // The search and customize mode each listen once.
    const subscribed = onBarShown.mock.calls.length;
    expect(subscribed).toBeGreaterThan(0);
    await user.type(input, "calendar");
    expect(onBarShown).toHaveBeenCalledTimes(subscribed);
  });

  it("welcomes a first-time user instead of showing an empty list", async () => {
    const backend = createMockBackend();
    vi.spyOn(backend, "emptyState").mockResolvedValue({ sections: [], scope: null });
    setup(backend);
    expect(await screen.findByText("Welcome to Spellbar")).toBeTruthy();
  });
});

describe("searchPlaceholder", () => {
  it("adds one ellipsis to a title that may end with one", () => {
    expect(searchPlaceholder("Bookmarks")).toBe("Search Bookmarks…");
    expect(searchPlaceholder("Time In…")).toBe("Search Time In…");
    expect(searchPlaceholder("Time In...")).toBe("Search Time In…");
  });

  it("keeps the first result selected when the window appears under a resting pointer", async () => {
    const backend = createMockBackend();
    setup(backend);
    await waitFor(() => expect(results()).toHaveLength(5));
    const last = results().at(-1) as HTMLElement;
    const at = { screenX: 400, screenY: 300 };
    // A shown window gets moves that go nowhere: they select nothing.
    fireEvent.pointerMove(last, at);
    fireEvent.pointerMove(last, at);
    expect(selectedTitle()).toMatch(/^Terminal/);
    // A real move does.
    fireEvent.pointerMove(last, { screenX: 405, screenY: 300 });
    fireEvent.pointerMove(last, { screenX: 410, screenY: 300 });
    await waitFor(() => expect(results().at(-1)?.getAttribute("aria-selected")).toBe("true"));

    // Hidden (the window lost the focus) and shown again: the pointer is forgotten.
    act(() => {
      window.dispatchEvent(new Event("blur"));
      backend.show({ reset: true });
    });
    await waitFor(() => expect(selectedTitle()).toMatch(/^Terminal/));
    fireEvent.pointerMove(results().at(-1) as HTMLElement, { screenX: 410, screenY: 300 });
    fireEvent.pointerMove(results().at(-1) as HTMLElement, { screenX: 410, screenY: 300 });
    expect(selectedTitle()).toMatch(/^Terminal/);

    // Some window managers hide the bar without a blur: a pointer that moved before and
    // rests now still selects nothing when the window comes back under it.
    fireEvent.pointerMove(results().at(-1) as HTMLElement, { screenX: 415, screenY: 300 });
    act(() => backend.show({ reset: true }));
    await waitFor(() => expect(selectedTitle()).toMatch(/^Terminal/));
    fireEvent.pointerMove(results().at(-1) as HTMLElement, { screenX: 415, screenY: 300 });
    expect(selectedTitle()).toMatch(/^Terminal/);
  });
});
