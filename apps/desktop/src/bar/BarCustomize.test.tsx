import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import { createMockBackend } from "../ipc/mock";
import { BarApp } from "./BarApp";

afterEach(cleanup);

type User = ReturnType<typeof userEvent.setup>;

function setup(backend = createMockBackend()) {
  const user = userEvent.setup();
  render(<BarApp backend={backend} platform="linux" vibrancy={false} startShown />);
  const input = screen.getByRole("combobox", { name: "Search for apps and commands" });
  return { user, backend, input };
}

function list() {
  return screen.getByRole("listbox", { name: "Results" });
}

/** Headings and result titles of the list, in order; headings in brackets. */
/** The list's lines: section headers as `[Title]`, then each option's title. */
function lines(): string[] {
  const line = (child: Element): string[] => {
    if (child.getAttribute("role") === "group") {
      const header = document.getElementById(child.getAttribute("aria-labelledby") ?? "");
      return [`[${header?.textContent}]`, ...Array.from(child.children).flatMap(line)];
    }
    const option =
      child.getAttribute("role") === "option" ? child : child.querySelector('[role="option"]');
    const title = option?.querySelector("[class*=title]")?.textContent;
    return title ? [title] : [];
  };
  return Array.from(list().children).flatMap(line);
}

function selectedTitle() {
  return within(list())
    .queryAllByRole("option")
    .find((option) => option.getAttribute("aria-selected") === "true")
    ?.querySelector("[class*=title]")?.textContent;
}

/** Runs an action of the selected result from the action panel. */
async function runFromPanel(user: User, title: string) {
  await user.keyboard("{Control>}k{/Control}");
  const panel = screen.getByRole("dialog");
  await user.click(within(panel).getByRole("option", { name: new RegExp(`^${title}`) }));
}

describe("favorites", () => {
  it("lists favorites first in the empty state, in their order, then recent items", async () => {
    setup(createMockBackend({ favorites: ["apps:music", "apps:calendar"] }));
    await waitFor(() => expect(lines()[0]).toBe("[Favorites]"));
    expect(lines()).toEqual([
      "[Favorites]",
      "Music",
      "Calendar",
      "[Recent]",
      "Terminal",
      "Web Browser",
      "Notes",
      "Code Editor",
    ]);
    expect(selectedTitle()).toBe("Music");
  });

  it("adds, moves and removes favorites from the action panel", async () => {
    const { user } = setup(createMockBackend({ favorites: ["apps:music"] }));
    await waitFor(() => expect(lines()).toContain("Notes"));

    // Notes is the fourth result: Music, Terminal, Web Browser, Notes.
    await user.keyboard("{ArrowDown}{ArrowDown}{ArrowDown}");
    expect(selectedTitle()).toBe("Notes");
    await user.keyboard("{Control>}{Shift>}a{/Shift}{/Control}");
    await waitFor(() =>
      expect(lines().slice(0, 4)).toEqual(["[Favorites]", "Music", "Notes", "[Recent]"]),
    );
    // The selection follows the item into its new place.
    expect(selectedTitle()).toBe("Notes");
    expect(screen.getByRole("status").textContent).toMatch(/Added to Favorites/);

    await runFromPanel(user, "Move Up in Favorites");
    await waitFor(() => expect(lines().slice(1, 3)).toEqual(["Notes", "Music"]));
    expect(selectedTitle()).toBe("Notes");

    await runFromPanel(user, "Remove from Favorites");
    await waitFor(() => expect(lines().slice(0, 3)).toEqual(["[Favorites]", "Music", "[Recent]"]));
  });
});

describe("aliases", () => {
  it("names the item that has the alias already, and shows a saved alias as a tag", async () => {
    const { user, input } = setup();
    await user.type(input, "music");
    await waitFor(() => expect(selectedTitle()).toBe("Music"));
    await runFromPanel(user, "Set Alias…");
    const form = await screen.findByRole("form", { name: "Set Alias" });
    const alias = within(form).getByRole("textbox", { name: "Alias" });
    await user.type(alias, "mu{Enter}");
    await waitFor(() => expect(screen.queryByRole("form")).toBeNull());
    // Back at the results, which show the alias.
    await waitFor(() => expect(within(list()).getByText("mu")).toBeTruthy());

    await user.clear(input);
    await user.type(input, "notes");
    await waitFor(() => expect(selectedTitle()).toBe("Notes"));
    await runFromPanel(user, "Set Alias…");
    const second = await screen.findByRole("form", { name: "Set Alias" });
    const field = within(second).getByRole("textbox", { name: "Alias" });
    await user.type(field, "MU{Enter}");
    await waitFor(() => expect(field.getAttribute("aria-describedby")).toBeTruthy());
    expect(within(second).getByText("“MU” is already the alias of Music")).toBeTruthy();
    await user.clear(field);
    await user.type(field, "my notes{Enter}");
    expect(await within(second).findByText("An alias can't contain spaces")).toBeTruthy();
  });
});

describe("hotkey recorder", () => {
  async function openRecorder(user: User, input: HTMLElement, query: string) {
    await user.type(input, query);
    await waitFor(() => expect(selectedTitle()).toBeTruthy());
    await runFromPanel(user, "Set Hotkey…");
    const form = await screen.findByRole("form", { name: "Set Hotkey" });
    const recorder = within(form).getByRole("textbox", { name: "Hotkey" });
    await waitFor(() => expect(document.activeElement).toBe(recorder));
    return { form, recorder };
  }

  it("records a chord, shows held modifiers, clears with Backspace and saves", async () => {
    const { user, input } = setup();
    const { form, recorder } = await openRecorder(user, input, "terminal");
    expect(recorder.textContent).toBe("Press a key combination");

    await user.keyboard("{Control>}{Alt>}");
    expect(recorder.textContent).toBe("Ctrl + Alt + …");
    await user.keyboard("t{/Alt}{/Control}");
    expect(recorder.dataset.hotkey).toBe("Ctrl+Alt+T");
    expect(within(recorder).getByRole("img").getAttribute("aria-label")).toBe("Ctrl Alt T");

    // Shortcuts of the bar don't fire while recording: Ctrl+K records instead.
    await user.keyboard("{Control>}k{/Control}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(recorder.dataset.hotkey).toBe("Ctrl+K");

    await user.keyboard("{Backspace}");
    expect(recorder.dataset.hotkey).toBeUndefined();

    await user.keyboard("{Control>}{Alt>}t{/Alt}{/Control}{Enter}");
    await waitFor(() => expect(screen.queryByRole("form")).toBeNull());
    expect(form.isConnected).toBe(false);
    // The result shows its hotkey.
    await waitFor(() =>
      expect(within(list()).getByRole("img", { name: "Ctrl Alt T" })).toBeTruthy(),
    );
  });

  it("reports conflicts under the field", async () => {
    const { user, input } = setup();
    const { form } = await openRecorder(user, input, "terminal");
    await user.keyboard("{Alt>} {/Alt}{Enter}");
    expect(await within(form).findByText("Alt+Space opens Spellbar")).toBeTruthy();
    await user.keyboard("{Shift>}t{/Shift}{Enter}");
    expect(
      await within(form).findByText(
        "Add Ctrl, Alt or Super, or the hotkey would fire while typing",
      ),
    ).toBeTruthy();
  });

  it("goes back without saving on Escape", async () => {
    const { user, input } = setup();
    await openRecorder(user, input, "terminal");
    await user.keyboard("{Control>}{Alt>}t{/Alt}{/Control}{Escape}");
    await waitFor(() => expect(screen.queryByRole("form")).toBeNull());
    expect(within(list()).queryByRole("img", { name: "Ctrl Alt T" })).toBeNull();
  });
});

describe("opening the bar", () => {
  it("opens on one command with its arguments focused when its hotkey needs input", async () => {
    const backend = createMockBackend();
    setup(backend);
    await waitFor(() => expect(lines()).toContain("Terminal"));
    await act(() => backend.presentSearch("", { id: "web:search", focus: 0 }));
    await waitFor(() => expect(lines()).toEqual(["[Commands]", "Search the Web"]));
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole("textbox", { name: "Query" })),
    );
  });

  it("starts over at root search when the main process says so", async () => {
    const backend = createMockBackend();
    const { user, input } = setup(backend);
    await user.type(input, "notes");
    await waitFor(() => expect(selectedTitle()).toBe("Notes"));
    await act(() => backend.show());
    expect(input).toHaveProperty("value", "notes");
    await act(() => backend.show({ reset: true }));
    await waitFor(() => expect(input).toHaveProperty("value", ""));
  });
});
