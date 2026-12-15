import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createMockSettingsBackend } from "../ipc/mockSettings";
import { searchSettings } from "./catalog";
import { filterCommands } from "./pages/CommandsPage";
import { move } from "./pages/FallbacksPage";
import { SettingsApp } from "./SettingsApp";

afterEach(cleanup);
beforeEach(() => localStorage.clear());

// The few DOM assertions these tests need.
interface DomMatchers<R = unknown> {
  toBeInTheDocument(): R;
  toHaveFocus(): R;
  toHaveAttribute(name: string, value: string): R;
  toHaveTextContent(text: string): R;
  toHaveValue(value: string): R;
  toHaveAccessibleDescription(pattern: RegExp): R;
}
declare module "vitest" {
  interface Matchers<R extends void | Promise<void> = void | Promise<void>, T = unknown>
    extends DomMatchers<R> {
    // Unused here; the declaration must take the same parameters as vitest's.
    readonly __received?: T;
  }
}

const description = (element: Element) =>
  (element.getAttribute("aria-describedby") ?? "")
    .split(/\s+/)
    .map((id) => document.getElementById(id)?.textContent ?? "")
    .join(" ");

expect.extend({
  toBeInTheDocument: (element: Element | null) => ({
    pass: element !== null && document.body.contains(element),
    message: () => "expected the element to be in the document",
  }),
  toHaveFocus: (element: Element) => ({
    pass: document.activeElement === element,
    message: () => `expected focus on the element, not on ${document.activeElement?.outerHTML}`,
  }),
  toHaveAttribute: (element: Element, name: string, value: string) => ({
    pass: element.getAttribute(name) === value,
    message: () => `expected ${name}="${value}", got "${element.getAttribute(name)}"`,
  }),
  toHaveTextContent: (element: Element, text: string) => ({
    pass: (element.textContent ?? "").includes(text),
    message: () => `expected text "${text}" in "${element.textContent}"`,
  }),
  toHaveValue: (element: HTMLInputElement, value: string) => ({
    pass: element.value === value,
    message: () => `expected value "${value}", got "${element.value}"`,
  }),
  toHaveAccessibleDescription: (element: Element, pattern: RegExp) => ({
    pass: pattern.test(description(element)),
    message: () => `expected a description matching ${pattern}, got "${description(element)}"`,
  }),
});

function setup(page: string | null = "general", backend = createMockSettingsBackend()) {
  const user = userEvent.setup();
  render(<SettingsApp backend={backend} platform="linux" initialPage={page} />);
  return { user, backend };
}

describe("settings search", () => {
  it("finds settings by label, keyword and page, best label matches first", () => {
    expect(searchSettings("").map((entry) => entry.id)).toEqual([]);
    expect(searchSettings("launch").map((entry) => entry.id)).toEqual(["launch-at-login"]);
    // Keywords: "autostart" is not in the label.
    expect(searchSettings("autostart").map((entry) => entry.id)).toEqual(["launch-at-login"]);
    // Every word must match the start of a word.
    expect(searchSettings("clip keep").map((entry) => entry.id)).toEqual(["keep-days"]);
    expect(searchSettings("xyzzy")).toEqual([]);
    // A label that starts with the query beats one that only mentions it.
    const hotkey = searchSettings("hotkey").map((entry) => entry.id);
    expect(hotkey[0]).toBe("hotkey");
    expect(hotkey).toContain("commands");
  });

  it("finds the pages themselves first", () => {
    const privacy = searchSettings("privacy");
    expect(privacy[0]).toMatchObject({ page: "privacy", id: "", label: "Privacy" });
    // The settings that mention privacy follow.
    expect(privacy.length).toBeGreaterThan(1);
    expect(searchSettings("appear")[0]).toMatchObject({ page: "appearance", id: "" });
  });

  it("opens a page found by its title at its top", async () => {
    const { user } = setup("about");
    await screen.findByText(/Version/);
    await user.type(screen.getByRole("searchbox", { name: "Search settings" }), "privacy");
    await user.click(screen.getByRole("button", { name: /^Privacy\s*Page$/ }));
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Privacy");
  });

  it("shows results in place of the page and jumps to the setting", async () => {
    const { user } = setup("about");
    await screen.findByText(/Version/);
    await user.type(screen.getByRole("searchbox", { name: "Search settings" }), "password");
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Search Results");
    expect(screen.getByRole("status", { name: "" })).toHaveTextContent("1 setting found");
    await user.click(screen.getByRole("button", { name: /Ignore Passwords/ }));
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Clipboard");
    await waitFor(() =>
      expect(screen.getByRole("switch", { name: "Ignore Passwords" })).toHaveFocus(),
    );
  });

  it("waits for a row that its page loads later", async () => {
    const { user } = setup("about");
    await screen.findByText(/Version/);
    await user.type(screen.getByRole("searchbox", { name: "Search settings" }), "mcp servers");
    await user.click(screen.getByRole("button", { name: /MCP Servers/ }));
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("AI");
    await waitFor(() =>
      expect(document.getElementById("setting-mcp-servers")?.hasAttribute("data-highlight")).toBe(
        true,
      ),
    );
  });

  it("finds loaded plugins and opens them in Extensions", async () => {
    const { user } = setup("about");
    await screen.findByText(/Version/);
    await user.type(screen.getByRole("searchbox", { name: "Search settings" }), "issues");
    await user.click(await screen.findByRole("button", { name: /^Issues\s*Extensions$/ }));
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Extensions");
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Issues" })).toHaveAttribute(
        "aria-current",
        "true",
      ),
    );
    // Its commands find it too.
    await user.type(screen.getByRole("searchbox", { name: "Search settings" }), "search issues");
    expect(await screen.findByRole("button", { name: /^Issues\s*Extensions$/ })).toBeTruthy();
  });

  it("opens a plugin's settings when a link asks", async () => {
    const { backend } = setup("about");
    await screen.findByText(/Version/);
    act(() => backend.showPage("extensions", "plugin-spellbar.issues"));
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Extensions");
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Issues" })).toHaveAttribute(
        "aria-current",
        "true",
      ),
    );
  });

  it("opens at a plugin when the window starts with one", async () => {
    render(
      <SettingsApp
        backend={createMockSettingsBackend()}
        platform="linux"
        initialPage="extensions"
        initialRow="plugin-spellbar.issues"
      />,
    );
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Issues" })).toHaveAttribute(
        "aria-current",
        "true",
      ),
    );
  });

  it("opens the first result with Enter and clears with Escape", async () => {
    const { user } = setup();
    const search = await screen.findByRole("searchbox", { name: "Search settings" });
    await user.type(search, "gap{Escape}");
    expect(search).toHaveValue("");
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("General");
    await user.type(search, "gap{Enter}");
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Window Management");
    await waitFor(() =>
      expect(screen.getByRole("textbox", { name: "Gap Between Windows" })).toHaveFocus(),
    );
  });
});

describe("sidebar", () => {
  it("moves between pages with the arrow keys and remembers the last one", async () => {
    const { user } = setup();
    const general = await screen.findByRole("button", { name: "General" });
    expect(general).toHaveAttribute("aria-current", "page");
    general.focus();
    await user.keyboard("{ArrowDown}{ArrowDown}");
    expect(screen.getByRole("button", { name: "Commands" })).toHaveFocus();
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Commands");
    expect(localStorage.getItem("spellbar.settings.page")).toBe("commands");
  });

  it("shows the page the app asks for", async () => {
    const backend = createMockSettingsBackend();
    setup("general", backend);
    await screen.findByRole("switch", { name: "Launch at Login" });
    act(() => backend.showPage("clipboard"));
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Clipboard");
  });
});

describe("general page", () => {
  it("saves switches and choices to the settings file", async () => {
    const { user, backend } = setup();
    await user.click(await screen.findByRole("switch", { name: "Launch at Login" }));
    await waitFor(() => expect(backend.current().general.launchAtLogin).toBe(true));
    expect(screen.getByRole("switch", { name: "Launch at Login" })).toHaveAttribute(
      "aria-checked",
      "true",
    );
    await user.selectOptions(
      screen.getByRole("combobox", { name: "Return to Root Search" }),
      "After 10 seconds",
    );
    await waitFor(() => expect(backend.current().bar.popToRootAfter).toBe(10));
  });

  it("records the bar hotkey and explains a refused one", async () => {
    const { user, backend } = setup();
    const recorder = await screen.findByRole("textbox", { name: "Spellbar Hotkey" });
    recorder.focus();
    await user.keyboard("{Control>}{Alt>}k{/Alt}{/Control}");
    await waitFor(() => expect(backend.current().bar.hotkey).toBe("Ctrl+Alt+K"));
    // Ctrl+Alt+T already runs Terminal.
    await user.keyboard("{Control>}{Alt>}t{/Alt}{/Control}");
    expect(await screen.findByRole("alert")).toHaveTextContent("Ctrl+Alt+T already runs Terminal");
    expect(recorder).toHaveAttribute("aria-invalid", "true");
    expect(backend.current().bar.hotkey).toBe("Ctrl+Alt+K");
  });

  it("shows hand-edited problems inline and a broken file on top", async () => {
    const backend = createMockSettingsBackend();
    setup("general", backend);
    await screen.findByRole("switch", { name: "Launch at Login" });
    act(() =>
      backend.handEdit({
        problems: [
          { key: "bar.pop-to-root-after", message: 'must be a number of seconds, not "soon"' },
        ],
      }),
    );
    expect(screen.getByText("settings.toml has a problem", { exact: false })).toBeInTheDocument();
    const select = screen.getByRole("combobox", { name: "Return to Root Search" });
    expect(select).toHaveAttribute("aria-invalid", "true");
    expect(select).toHaveAccessibleDescription(/must be a number of seconds/);

    act(() => backend.handEdit({ error: "expected `=`, line 3", problems: [] }));
    expect(screen.getByText("settings.toml can't be read", { exact: false })).toBeInTheDocument();
    expect(screen.getByText("expected `=`, line 3")).toBeInTheDocument();
  });

  it("follows hand edits of values", async () => {
    const backend = createMockSettingsBackend();
    setup("appearance", backend);
    const motion = await screen.findByRole("switch", { name: "Reduce Motion" });
    expect(motion).toHaveAttribute("aria-checked", "false");
    const settings = structuredClone(backend.current());
    settings.appearance.reduceMotion = true;
    act(() => backend.handEdit({ settings }));
    expect(motion).toHaveAttribute("aria-checked", "true");
  });
});

describe("commands page", () => {
  it("filters rows by name, alias and group", async () => {
    const backend = createMockSettingsBackend();
    const groups = await backend.commandList();
    const titles = (query: string) =>
      filterCommands(groups, query).flatMap((group) => group.commands.map((row) => row.title));
    expect(titles("ff")).toEqual(["Firefox"]);
    expect(titles("window half")).toEqual(["Left Half", "Right Half"]);
    expect(titles("nothing like this")).toEqual([]);

    const { user } = setup("commands", backend);
    await screen.findByRole("textbox", { name: "Alias for Firefox" });
    await user.type(screen.getByRole("searchbox", { name: "Filter commands" }), "lock");
    const table = screen.getByRole("table");
    expect(
      within(table)
        .getAllByRole("row")
        .map((row) => row.textContent),
    ).toEqual([expect.stringContaining("Name"), "System", expect.stringContaining("Lock Screen")]);
  });

  it("edits an alias in place and shows why one is refused", async () => {
    const { user, backend } = setup("commands");
    const alias = await screen.findByRole("textbox", { name: "Alias for Calculator" });
    await user.type(alias, "calc{Enter}");
    await waitFor(async () => {
      const rows = (await backend.commandList()).flatMap((group) => group.commands);
      expect(rows.find((row) => row.title === "Calculator")?.alias).toBe("calc");
    });

    const terminal = screen.getByRole("textbox", { name: "Alias for Terminal" });
    await user.type(terminal, "ff{Enter}");
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "“ff” is already the alias of Firefox",
    );
    expect(terminal).toHaveAttribute("aria-invalid", "true");
    // Escape puts the saved alias back and clears the message.
    await user.keyboard("{Escape}");
    expect(terminal).toHaveValue("");
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("suggests quick keys, saves an edited one and forgets a dismissed one", async () => {
    const { user, backend } = setup("commands");
    const list = await screen.findByRole("list", { name: "Suggested quick keys" });
    expect(within(list).getByText(/You usually type “keepass”/)).toBeInTheDocument();
    const keepass = within(list).getByRole("textbox", { name: "Quick key for KeePassXC" });
    expect(keepass).toHaveValue("ke");
    // A key that is taken is refused with its owner, like the alias column does.
    await user.clear(keepass);
    await user.type(keepass, "ff{Enter}");
    expect(await within(list).findByRole("alert")).toHaveTextContent(
      "“ff” is already the alias of Firefox",
    );
    await user.clear(keepass);
    await user.type(keepass, "kp");
    await user.click(within(list).getAllByRole("button", { name: "Use" })[0] as HTMLElement);
    await waitFor(async () => {
      const rows = (await backend.commandList()).flatMap((group) => group.commands);
      expect(rows.find((row) => row.title === "KeePassXC")?.alias).toBe("kp");
    });
    expect(await screen.findByRole("textbox", { name: "Alias for KeePassXC" })).toHaveValue("kp");
    await waitFor(() =>
      expect(screen.queryByRole("textbox", { name: "Quick key for KeePassXC" })).toBeNull(),
    );

    await user.click(screen.getByRole("button", { name: "Dismiss" }));
    await waitFor(() =>
      expect(screen.queryByRole("list", { name: "Suggested quick keys" })).toBeNull(),
    );
    expect(await backend.quickKeySuggestions()).toEqual([]);
  });

  it("records hotkeys and hides commands from root search", async () => {
    const { user, backend } = setup("commands");
    const recorder = await screen.findByRole("textbox", { name: "Hotkey for Calculator" });
    recorder.focus();
    await user.keyboard("{Control>}{Alt>}c{/Alt}{/Control}");
    await user.click(screen.getByRole("switch", { name: "Show Lock Screen in root search" }));
    await waitFor(async () => {
      const rows = (await backend.commandList()).flatMap((group) => group.commands);
      expect(rows.find((row) => row.title === "Calculator")?.hotkey).toBe("Ctrl+Alt+C");
      expect(rows.find((row) => row.title === "Lock Screen")?.enabled).toBe(false);
    });
    expect(screen.getByRole("switch", { name: "Show Lock Screen in root search" })).toHaveAttribute(
      "aria-checked",
      "false",
    );
  });
});

describe("commands page: applications", () => {
  it("chooses whether an app's hotkey opens or toggles it", async () => {
    const { user, backend } = setup("commands");
    // Only applications with a hotkey get the choice.
    const mode = await screen.findByRole("combobox", {
      name: "What the hotkey of Firefox does when it is in front",
    });
    expect(
      screen.queryByRole("combobox", {
        name: "What the hotkey of Calculator does when it is in front",
      }),
    ).toBeNull();
    await user.selectOptions(mode, "toggle");
    await waitFor(async () => {
      const rows = (await backend.commandList()).flatMap((group) => group.commands);
      const firefox = rows.find((row) => row.title === "Firefox");
      expect(firefox?.hotkeyMode).toBe("toggle");
      expect(firefox?.hotkey).toBe("Ctrl+Alt+F");
    });
  });

  it("edits launch arguments, environment and presets", async () => {
    const { user, backend } = setup("commands");
    // Firefox has a custom launch and one preset, which the row says.
    expect(await screen.findByText("Custom launch · 1 preset")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Launch options for Calculator" }));
    const dialog = screen.getByRole("dialog", { name: "Launch Options for Calculator" });
    const fields = within(dialog);
    expect(fields.getAllByLabelText("Arguments")[0]).toHaveFocus();
    await user.type(fields.getAllByLabelText("Arguments")[0] as HTMLElement, "--mode=advanced");
    await user.click(fields.getByRole("button", { name: "Add Preset" }));
    // A preset needs a name.
    await user.click(fields.getByRole("button", { name: "Save" }));
    expect(await fields.findByRole("alert")).toHaveTextContent("Give the preset a name");
    await user.type(fields.getAllByLabelText("Name")[0] as HTMLElement, "Scientific");
    await user.type(fields.getAllByLabelText("Environment")[1] as HTMLElement, "GDK_SCALE");
    await user.click(fields.getByRole("button", { name: "Save" }));
    expect(await fields.findByRole("alert")).toHaveTextContent("NAME=value");
    await user.type(fields.getAllByLabelText("Environment")[1] as HTMLElement, "=2");
    await user.click(fields.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    const rows = (await backend.commandList()).flatMap((group) => group.commands);
    const launch = rows.find((row) => row.title === "Calculator")?.launch;
    expect(launch?.default.arguments).toBe("--mode=advanced");
    expect(launch?.presets).toEqual([
      {
        name: "Scientific",
        arguments: "",
        environment: "GDK_SCALE=2",
        workingDirectory: null,
        administrator: false,
      },
    ]);
    await waitFor(() => expect(screen.getAllByText("Custom launch · 1 preset")).toHaveLength(2));
  });
});

describe("hotkeys on Wayland", () => {
  it("says to bind the command line where the desktop has no shortcuts portal", async () => {
    setup("general", createMockSettingsBackend({ hotkeySupport: "unavailable" }));
    const note = await screen.findByRole("note");
    expect(note).toHaveTextContent("does not let apps register global hotkeys");
    expect(note).toHaveTextContent("spellbar toggle");
  });

  it("says the desktop binds the hotkeys where it has the portal", async () => {
    setup("general", createMockSettingsBackend({ hotkeySupport: "portal" }));
    expect(
      await screen.findByRole("button", { name: "Desktop Shortcut Settings…" }),
    ).toBeInTheDocument();
    expect(screen.queryByRole("note")).toBeNull();
  });

  it("says nothing where the system registers hotkeys", async () => {
    setup("general");
    await screen.findByRole("textbox", { name: "Spellbar Hotkey" });
    expect(screen.queryByRole("note")).toBeNull();
    expect(screen.queryByRole("button", { name: "Desktop Shortcut Settings…" })).toBeNull();
  });
});

describe("per-system and per-computer overrides", () => {
  it("marks a setting this system overrides and uses the shared value on request", async () => {
    const { user, backend } = setup();
    expect(screen.queryByText("Linux only")).toBeNull();
    act(() => backend.handEdit({ overrides: [{ key: "bar.hotkey", layer: "os" }] }));
    const tag = await screen.findByText("Linux only");
    expect(tag.getAttribute("title")).toContain("[os.linux.bar]");
    await user.click(screen.getByRole("button", { name: "Use Shared Value" }));
    await waitFor(() => expect(screen.queryByText("Linux only")).toBeNull());
    expect((await backend.state()).overrides).toEqual([]);
  });

  it("marks a setting kept for this computer", async () => {
    const { user, backend } = setup();
    act(() => backend.handEdit({ overrides: [{ key: "bar.hotkey", layer: "machine" }] }));
    const tag = await screen.findByText("This computer only");
    expect(tag.getAttribute("title")).toContain("[machine.ada-laptop.bar]");
    await user.click(screen.getByRole("button", { name: "Use Shared Value" }));
    await waitFor(() => expect(screen.queryByText("This computer only")).toBeNull());
  });
});

describe("fallback commands page", () => {
  it("moves list entries", () => {
    expect(move(["a", "b", "c"], 0, 2)).toEqual(["b", "c", "a"]);
    expect(move(["a", "b", "c"], 2, 0)).toEqual(["c", "a", "b"]);
    expect(move(["a", "b", "c"], 1, 1)).toEqual(["a", "b", "c"]);
  });

  it("reorders with Alt+arrows, keeps focus and saves the order", async () => {
    const { user, backend } = setup("fallbacks");
    const list = await screen.findByRole("list", { name: "Fallback commands, in order" });
    await waitFor(() => expect(within(list).getAllByRole("listitem")).toHaveLength(2));
    const first = within(list).getAllByRole("listitem")[0];
    first?.focus();
    await user.keyboard("{Alt>}{ArrowDown}{/Alt}");
    await waitFor(() =>
      expect(backend.current().fallbacks.order).toEqual(["search-files:search", "web:search"]),
    );
    const rows = within(list).getAllByRole("listitem");
    expect(rows.map((row) => row.getAttribute("aria-label"))).toEqual([
      "Search Files, position 1 of 2",
      "Search the Web, position 2 of 2",
    ]);
    expect(rows[1]).toHaveFocus();
    expect(screen.getByText("Search the Web moved to position 2 of 2")).toBeInTheDocument();
  });

  it("turns fallbacks off with Space and adds others", async () => {
    const { user, backend } = setup("fallbacks");
    const list = await screen.findByRole("list", { name: "Fallback commands, in order" });
    await waitFor(() => expect(within(list).getAllByRole("listitem")).toHaveLength(2));
    within(list).getAllByRole("listitem")[0]?.focus();
    await user.keyboard(" ");
    await waitFor(() => expect(backend.current().fallbacks.disabled).toEqual(["web:search"]));

    await user.selectOptions(
      screen.getByRole("combobox", { name: "Add a fallback command" }),
      "GitHub Search (Quicklink)",
    );
    await waitFor(() =>
      expect(backend.current().fallbacks.order).toEqual([
        "web:search",
        "search-files:search",
        "quicklinks:github-search",
      ]),
    );
    await waitFor(() => expect(within(list).getAllByRole("listitem")).toHaveLength(3));
  });
});

describe("clipboard page", () => {
  it("refuses numbers out of range before saving", async () => {
    const { user, backend } = setup("clipboard");
    const days = await screen.findByRole("textbox", { name: "Keep Clips For" });
    await user.clear(days);
    await user.type(days, "5000{Enter}");
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Enter a whole number from 0 to 3650",
    );
    expect(days).toHaveAccessibleDescription(/Enter a whole number from 0 to 3650/);
    await user.clear(days);
    await user.type(days, "7{Enter}");
    await waitFor(() => expect(backend.current().clipboard.keepDays).toBe(7));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("adds an ignored app from the installed apps and asks before clearing", async () => {
    const { user, backend } = setup("clipboard");
    await user.click(await screen.findByRole("button", { name: "Add Application…" }));
    const dialog = await screen.findByRole("dialog", { name: "Ignore an Application" });
    await user.type(within(dialog).getByRole("combobox"), "kee");
    await within(dialog).findByRole("option", { name: "KeePassXC" });
    await user.keyboard("{Enter}");
    await waitFor(() => expect(backend.current().clipboard.excludeApps).toEqual(["KeePassXC"]));
    expect(screen.getByRole("button", { name: "Stop ignoring KeePassXC" })).toBeInTheDocument();

    await user.click(await screen.findByRole("button", { name: "Clear History…" }));
    const confirm = screen.getByRole("alertdialog", { name: "Clear clipboard history?" });
    expect(within(confirm).getByRole("button", { name: "Cancel" })).toHaveFocus();
    await user.click(within(confirm).getByRole("button", { name: "Clear History" }));
    expect(await screen.findByText("Deleted 39 clips.")).toBeInTheDocument();
  });
});

describe("developer page", () => {
  it("shows the editor Spellbar picks and saves the one chosen", async () => {
    const { user, backend } = setup("developer");
    expect(await screen.findByText("Automatic (Visual Studio Code)")).toBeInTheDocument();
    expect(screen.getByText("/home/ada/code")).toBeInTheDocument();
    const editorRow = screen.getByText("Editor").closest("[id^=setting-]") as HTMLElement;
    await user.click(within(editorRow).getByRole("button", { name: "Choose…" }));
    const dialog = await screen.findByRole("dialog", { name: "Choose an Editor" });
    await user.type(within(dialog).getByRole("combobox"), "zed");
    await within(dialog).findByRole("option", { name: "Zed" });
    await user.keyboard("{Enter}");
    await waitFor(() => expect(backend.current().developer.editor).toBe("Zed"));
    await user.click(within(editorRow).getByRole("button", { name: "Automatic" }));
    await waitFor(() => expect(backend.current().developer.editor).toBe(""));
  });
});

describe("browsers page", () => {
  it("keeps history out of root search until it is turned on", async () => {
    const { user, backend } = setup("browsers");
    expect(await screen.findByText("Google Chrome · Work")).toBeInTheDocument();
    const history = screen.getByRole("switch", { name: "Browser History" });
    expect(backend.current().browsers.historyInRoot).toBe(false);
    await user.click(history);
    await waitFor(() => expect(backend.current().browsers.historyInRoot).toBe(true));
  });
});

describe("contacts and calendar page", () => {
  it("hides a calendar from the schedule and turns contacts off", async () => {
    const { user, backend } = setup("contacts-calendar");
    expect(await screen.findByText("Holidays")).toBeInTheDocument();
    expect(screen.getByText("/home/ada/.contacts")).toBeInTheDocument();
    expect(screen.getByText("248 contacts")).toBeInTheDocument();
    await user.click(screen.getByRole("switch", { name: "Show Family" }));
    await waitFor(() => expect(backend.current().calendar.hidden).toEqual(["family"]));
    await waitFor(() =>
      expect(screen.getByRole("switch", { name: "Show Family" })).toHaveAttribute(
        "aria-checked",
        "false",
      ),
    );
    await user.click(screen.getByRole("switch", { name: "Contacts" }));
    await waitFor(() => expect(backend.current().contacts.enabled).toBe(false));
  });
});
