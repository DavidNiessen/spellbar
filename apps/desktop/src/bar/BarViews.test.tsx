import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Backend } from "../ipc/backend";
import { createMockBackend } from "../ipc/mock";
import type { ListItem, View } from "../ipc/types";
import { BarApp } from "./BarApp";

afterEach(cleanup);

type MockBackend = ReturnType<typeof createMockBackend>;

function setup(backend: MockBackend = createMockBackend()) {
  const user = userEvent.setup();
  render(<BarApp backend={backend} platform="linux" vibrancy={false} startShown />);
  return { user, backend };
}

/** The bar's search field, whatever screen is showing. */
function field(): HTMLInputElement {
  const main = screen.getByRole("main", { name: "Spellbar" });
  return within(main).getAllByRole("combobox")[0] as HTMLInputElement;
}

function options() {
  return within(screen.getByRole("listbox", { name: "Results" })).queryAllByRole("option");
}

function selected() {
  return options().find((option) => option.getAttribute("aria-selected") === "true");
}

async function search(user: ReturnType<typeof userEvent.setup>, text: string, first: RegExp) {
  await user.type(field(), text);
  await waitFor(() => expect(selected()?.textContent).toMatch(first));
}

describe("inline arguments", () => {
  it("asks for required values before running and remembers them", async () => {
    const { user, backend } = setup();
    const runAction = vi.spyOn(backend, "runAction");
    await search(user, "search the web", /^Search the Web/);
    const query = screen.getByRole("textbox", { name: "Query" });

    // Enter without a value points at the field instead of running.
    await user.keyboard("{Enter}");
    await waitFor(() => expect(document.activeElement).toBe(query));
    expect(query.getAttribute("aria-invalid")).toBe("true");
    expect(runAction).not.toHaveBeenCalled();

    await user.keyboard("rust traits{Enter}");
    expect(runAction).toHaveBeenCalledWith(
      expect.objectContaining({ itemId: "web:search", arguments: ["rust traits"] }),
    );
    expect(screen.getByRole("main").dataset.phase).toBe("hidden");

    // The next time, the field starts with the value it ran with.
    act(() => backend.show());
    await search(user, "search the web", /^Search the Web/);
    await waitFor(() =>
      expect(screen.getByRole("textbox", { name: "Query" })).toHaveProperty("value", "rust traits"),
    );
  });

  it("moves between the search field and the arguments with Tab and Escape", async () => {
    const { user } = setup();
    await search(user, "search the web", /^Search the Web/);
    await user.keyboard("{Tab}");
    const query = screen.getByRole("textbox", { name: "Query" });
    expect(document.activeElement).toBe(query);
    await user.keyboard("{Escape}");
    expect(document.activeElement).toBe(field());
    await user.keyboard("{Tab}x{Backspace}{Backspace}");
    expect(document.activeElement).toBe(field());
  });

  it("runs a fallback with the query", async () => {
    const { user, backend } = setup();
    const runAction = vi.spyOn(backend, "runAction");
    await user.type(field(), "xyzzy");
    await waitFor(() => expect(screen.getByText("Use “xyzzy” with…")).toBeTruthy());
    expect(selected()?.textContent).toMatch(/^Search the Web/);
    // Fallbacks take the query, so they show no fields of their own.
    expect(screen.queryByRole("textbox", { name: "Query" })).toBeNull();

    await user.keyboard("{Enter}");
    expect(runAction).toHaveBeenCalledWith(
      expect.objectContaining({ itemId: "web:search", arguments: ["xyzzy"] }),
    );
  });
});

describe("confirmations and toasts", () => {
  it("asks before a destructive command and runs it once confirmed", async () => {
    const { user, backend } = setup();
    const runAction = vi.spyOn(backend, "runAction");
    await search(user, "restart", /^Restart/);
    await user.keyboard("{Enter}");
    const dialog = await screen.findByRole("alertdialog", { name: "Restart your computer?" });
    expect(runAction).toHaveBeenLastCalledWith(expect.objectContaining({ confirmed: false }));

    // Escape cancels and nothing else happens.
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(document.activeElement).toBe(field());
    expect(runAction).toHaveBeenCalledOnce();

    await user.keyboard("{Enter}");
    await screen.findByRole("alertdialog");
    expect(document.activeElement).toBe(
      within(screen.getByRole("alertdialog")).getByRole("button", { name: /^Restart/ }),
    );
    expect(dialog.isConnected).toBe(false);
    await user.keyboard("{Enter}");
    expect(runAction).toHaveBeenLastCalledWith(
      expect.objectContaining({ itemId: "system:restart", confirmed: true }),
    );
    await waitFor(() => expect(screen.getByRole("main").dataset.phase).toBe("hidden"));
  });

  it("shows a success toast and stays open", async () => {
    const { user } = setup();
    await search(user, "empty trash", /^Empty Trash/);
    await user.keyboard("{Enter}");
    await screen.findByRole("alertdialog", { name: "Empty the Trash?" });
    await user.click(screen.getByRole("button", { name: /^Empty Trash/ }));
    expect(await screen.findByText("Trash emptied")).toBeTruthy();
    expect(screen.getByRole("main").dataset.phase).toBe("shown");
  });
});

describe("views", () => {
  async function openEmoji(user: ReturnType<typeof userEvent.setup>) {
    await search(user, "emoji", /^Search Emoji & Symbols/);
    await user.keyboard("{Enter}");
    await waitFor(() => expect(field().getAttribute("aria-label")).toBe("Search Emoji & Symbols"));
  }

  it("opens a grid view, searches it and runs a tile's action", async () => {
    const { user, backend } = setup();
    const viewAction = vi.spyOn(backend, "viewAction");
    await openEmoji(user);
    expect(field()).toHaveProperty("value", "");
    expect(field().placeholder).toBe("Search emoji and symbols…");
    expect(screen.getByRole("region", { name: "Smileys & Emotion" })).toBeTruthy();
    expect(selected()?.getAttribute("aria-label")).toBe("grinning face");

    // Arrows move through the grid.
    await user.keyboard("{ArrowRight}");
    expect(selected()?.getAttribute("aria-label")).toBe("face with tears of joy");

    await user.type(field(), "pizza");
    await waitFor(() => expect(options()).toHaveLength(1));
    expect(selected()?.getAttribute("aria-label")).toBe("pizza");
    await user.keyboard("{Enter}");
    expect(viewAction).toHaveBeenCalledWith(
      expect.objectContaining({ itemId: "🍕", actionId: "paste", query: "pizza" }),
    );
    // Pasting hides the bar; the next session starts at the root and the view is closed.
    await waitFor(() => expect(screen.getByRole("main").dataset.phase).toBe("hidden"));
    expect(backend.openViews()).toBe(0);
    act(() => backend.show());
    await waitFor(() =>
      expect(field().getAttribute("aria-label")).toBe("Search for apps and commands"),
    );
  });

  it("goes back with Escape or Backspace and keeps the root query", async () => {
    const { user, backend } = setup();
    await openEmoji(user);
    expect(backend.openViews()).toBe(1);
    expect(screen.getByRole("button", { name: "Back to Search" })).toBeTruthy();

    await user.type(field(), "x");
    await user.keyboard("{Escape}");
    expect(field()).toHaveProperty("value", "");
    await user.keyboard("{Escape}");
    await waitFor(() => expect(field()).toHaveProperty("value", "emoji"));
    expect(backend.openViews()).toBe(0);
    expect(selected()?.textContent).toMatch(/^Search Emoji & Symbols/);

    await user.keyboard("{Enter}");
    await waitFor(() => expect(backend.openViews()).toBe(1));
    await user.keyboard("{Backspace}");
    await waitFor(() => expect(field()).toHaveProperty("value", "emoji"));
    expect(backend.openViews()).toBe(0);
  });

  it("filters by the view's dropdown", async () => {
    const { user } = setup();
    await openEmoji(user);
    await user.selectOptions(screen.getByRole("combobox", { name: "Category" }), "food");
    await waitFor(() => expect(options()).toHaveLength(3));
    expect(screen.getByRole("region", { name: "Food & Drink" })).toBeTruthy();

    // mod+P reaches the dropdown from the keyboard; Escape returns to the search field.
    await user.keyboard("{Control>}p{/Control}");
    expect(document.activeElement).toBe(screen.getByRole("combobox", { name: "Category" }));
    await user.keyboard("{Escape}");
    expect(document.activeElement).toBe(field());
  });

  it("shows a list view with a detail pane and opens its links", async () => {
    const backend = createMockBackend();
    const row = (id: string, title: string, markdown: string): ListItem => ({
      id,
      title,
      subtitle: null,
      icon: { type: "none" },
      keywords: [],
      accessories: [],
      actions: [{ id: "open", title: "Open", shortcut: "Enter", style: "regular" }],
      detail: { markdown, metadata: [{ type: "label", title: "Size", text: "2 KB" }] },
      matchRanges: [],
    });
    const view: View = {
      type: "list",
      search: { placeholder: "Filter notes…", filtering: true, dropdown: null },
      sections: [
        {
          title: "Notes",
          items: [
            row("a", "Groceries", "# Groceries\n\nSee [the list](https://example.com/list)."),
            row("b", "Ideas", "Nothing yet"),
          ],
        },
      ],
      empty: null,
      showDetail: true,
      loading: false,
      selected: "b",
      pagination: null,
    };
    vi.spyOn(backend, "runAction").mockResolvedValue({
      type: "push",
      view: { id: 7, title: "Notes", view, query: "" },
    });
    const openUrl = vi.spyOn(backend, "openUrl");
    const { user } = setup(backend);
    await search(user, "notes", /^Notes/);
    await user.keyboard("{Enter}");

    // The view asked for the second row to be selected.
    await waitFor(() => expect(selected()?.textContent).toMatch(/^Ideas/));
    expect(field().placeholder).toBe("Filter notes…");
    expect(screen.getByText("Nothing yet")).toBeTruthy();
    expect(screen.getByText("2 KB")).toBeTruthy();

    await user.keyboard("{ArrowUp}");
    expect(screen.getByRole("heading", { name: "Groceries" })).toBeTruthy();
    await user.click(screen.getByRole("link", { name: "the list" }));
    expect(openUrl).toHaveBeenCalledWith("https://example.com/list");
  });
});

describe("detail views", () => {
  it("renders Markdown and metadata and runs the view's actions", async () => {
    const backend: Backend = createMockBackend();
    vi.spyOn(backend, "runAction").mockResolvedValue({
      type: "push",
      view: {
        id: 3,
        title: "About",
        query: "",
        view: {
          type: "detail",
          markdown:
            "## Release notes\n\n<script>alert(1)</script>\n\n![remote](https://x.test/a.png)",
          metadata: [{ type: "tags", title: "Platforms", tags: ["macOS", "Linux"] }],
          actions: [{ id: "copy", title: "Copy Notes", shortcut: "Enter", style: "regular" }],
          loading: false,
        },
      },
    });
    const viewAction = vi.spyOn(backend, "viewAction").mockResolvedValue({ type: "keepOpen" });
    const { user } = setup(backend as MockBackend);
    await search(user, "notes", /^Notes/);
    await user.keyboard("{Enter}");

    expect(await screen.findByRole("heading", { name: "Release notes" })).toBeTruthy();
    expect(screen.getByText("Linux")).toBeTruthy();
    // Raw HTML is not rendered and remote images are not loaded.
    expect(document.querySelector("script")).toBeNull();
    expect(document.querySelector('img[src^="https:"]')).toBeNull();
    expect(screen.getByText("remote")).toBeTruthy();

    expect(field().readOnly).toBe(true);
    await user.keyboard("{Enter}");
    expect(viewAction).toHaveBeenCalledWith(
      expect.objectContaining({ viewId: 3, itemId: "", actionId: "copy" }),
    );
  });
});

describe("clipboard history", () => {
  it("shows color swatches and media previews, and blocks other images", async () => {
    const backend = createMockBackend();
    const mediaUrl = vi.spyOn(backend, "mediaUrl");
    const { user } = setup(backend);
    await search(user, "clipboard history", /^Clipboard History/);
    await user.keyboard("{Enter}");
    await waitFor(() => expect(selected()?.textContent).toMatch(/^git switch/));

    // Pinned clips come first, in their own section.
    expect(screen.getByText("Pinned")).toBeTruthy();

    // A color row draws its swatch; its preview loads from media:color.
    await user.type(field(), "7c5cff");
    await waitFor(() => expect(selected()?.textContent).toMatch(/^#7c5cff/));
    const swatch = selected()?.querySelector("span[style*='background']") as HTMLElement | null;
    expect(swatch?.style.background).toMatch(/rgb\(124, 92, 255\)|#7c5cff/);
    await waitFor(() => expect(mediaUrl).toHaveBeenCalledWith("color/7c5cff"));
    expect(document.querySelector('img[src^="data:image/svg+xml"]')).toBeTruthy();

    // An image clip's preview loads from media:clipboard.
    await user.clear(field());
    await user.type(field(), "image");
    await waitFor(() => expect(selected()?.textContent).toMatch(/^Image/));
    await waitFor(() => expect(mediaUrl).toHaveBeenCalledWith("clipboard/1"));
  });

  it("refuses media paths that could leave the scheme", async () => {
    const backend: Backend = createMockBackend();
    vi.spyOn(backend, "runAction").mockResolvedValue({
      type: "push",
      view: {
        id: 4,
        title: "Images",
        query: "",
        view: {
          type: "detail",
          markdown: "![escape](media:../secrets)\n\n![fine](media:color/ff8800)",
          metadata: [],
          actions: [],
          loading: false,
        },
      },
    });
    const { user } = setup(backend as MockBackend);
    await search(user, "notes", /^Notes/);
    await user.keyboard("{Enter}");
    expect(await screen.findByText("escape")).toBeTruthy();
    expect(screen.getByAltText("fine").getAttribute("src")).toMatch(/^data:image\/svg\+xml/);
  });
});

describe("views and results that change on their own", () => {
  it("fetches a view again that changed before it arrived", async () => {
    const backend = createMockBackend();
    let changed: ((viewId: number) => void) | null = null;
    const listen = backend.onViewChanged.bind(backend);
    vi.spyOn(backend, "onViewChanged").mockImplementation((listener) => {
      changed = listener;
      return listen(listener);
    });
    const detail = (markdown: string, loading: boolean): View => ({
      type: "detail",
      markdown,
      metadata: [],
      actions: [],
      loading,
    });
    // The view finishes its work and reports it before the action that opened it answers.
    vi.spyOn(backend, "runAction").mockImplementation(async () => {
      changed?.(41);
      return {
        type: "push",
        view: { id: 41, title: "History", view: detail("Reading…", true), query: "" },
      };
    });
    const viewSearch = vi
      .spyOn(backend, "viewSearch")
      .mockResolvedValue(detail("Everything read", false));
    const { user } = setup(backend);
    await search(user, "notes", /^Notes/);
    await user.keyboard("{Enter}");
    expect(await screen.findByText("Everything read")).toBeTruthy();
    expect(viewSearch).toHaveBeenCalledWith(41, "");
  });

  it("shows a running script's output as it arrives", async () => {
    const { user, backend } = setup();
    await search(user, "build project", /^Build Project/);
    await user.keyboard("{Enter}");
    await waitFor(() => expect(screen.getByText("Waiting for output…")).toBeTruthy());

    act(() => backend.advanceScripts({ line: "Compiling spellbar" }));
    await waitFor(() => expect(screen.getByText(/Compiling spellbar/)).toBeTruthy());
    act(() => backend.advanceScripts({ line: "Finished in 2.1 s", finish: true }));
    await waitFor(() => expect(screen.getByText(/Finished in 2\.1 s/)).toBeTruthy());
    expect(screen.getByText("Finished")).toBeTruthy();
  });

  it("goes back with a toast when a reloaded plugin closes the open view", async () => {
    const { user, backend } = setup();
    const runAction = vi.spyOn(backend, "runAction");
    await search(user, "build project", /^Build Project/);
    await user.keyboard("{Enter}");
    await waitFor(() => expect(screen.getByText("Waiting for output…")).toBeTruthy());
    const outcome = await runAction.mock.results[0]?.value;
    expect(outcome.type).toBe("push");
    const closeView = vi.spyOn(backend, "closeView");

    // Views of other plugins are none of its business.
    act(() => backend.closeViews({ views: [9999], style: "success", message: "Reloaded" }));
    expect(screen.getByText("Waiting for output…")).toBeTruthy();

    act(() =>
      backend.closeViews({ views: [outcome.view.id], style: "success", message: "Reloaded Todo" }),
    );
    await waitFor(() => expect(screen.queryByText("Waiting for output…")).toBeNull());
    expect(screen.getByText("Reloaded Todo")).toBeTruthy();
    expect(closeView).toHaveBeenCalledWith(outcome.view.id);
    expect(field().value).toBe("build project");
  });

  it("refreshes root search in place and keeps the selection", async () => {
    const { user, backend } = setup();
    await user.type(field(), "script");
    // Build Project, Weather and the web search fallback.
    await waitFor(() => expect(options().length).toBe(3));
    await user.keyboard("{ArrowDown}");
    expect(selected()?.textContent).toMatch(/Weather/);
    expect(selected()?.textContent).toMatch(/Sunny, 21°/);

    act(() => backend.advanceScripts({ inline: "Rain, 14°" }));
    await waitFor(() => expect(selected()?.textContent).toMatch(/Rain, 14°/));
    expect(selected()?.textContent).toMatch(/Weather/);
  });
});
