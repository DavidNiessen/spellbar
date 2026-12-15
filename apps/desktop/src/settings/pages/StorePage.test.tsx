import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createMockSettingsBackend } from "../../ipc/mockSettings";
import { SettingsApp } from "../SettingsApp";
import type { StoreListing } from "../types";
import { categoryTitle, fetchedText, listedText, matches } from "./StorePage";

afterEach(cleanup);
beforeEach(() => localStorage.clear());

function setup() {
  const user = userEvent.setup();
  const backend = createMockSettingsBackend();
  render(<SettingsApp backend={backend} platform="linux" initialPage="store" />);
  return { user, backend };
}

const names = async () => {
  const list = await screen.findByRole("list", { name: "Plugins" });
  return within(list)
    .getAllByRole("button", { name: / by / })
    .map((button) => button.getAttribute("aria-label"));
};

describe("store page", () => {
  it("lists the plugins of every marketplace, featured first, and filters them", async () => {
    const { user } = setup();
    expect(await names()).toEqual([
      "GitHub by Spellbar",
      "Weather by Acme",
      "Color Tools by Acme",
      "Deploy by Platform Team",
    ]);
    await user.type(screen.getByRole("searchbox", { name: "Search plugins" }), "color");
    expect(await names()).toEqual(["Color Tools by Acme"]);
    await user.clear(screen.getByRole("searchbox", { name: "Search plugins" }));
    await user.selectOptions(screen.getByRole("combobox", { name: "Category" }), "developer-tools");
    expect(await names()).toEqual(["GitHub by Spellbar", "Deploy by Platform Team"]);
    await user.click(screen.getByRole("tab", { name: "Team Tools" }));
    expect(await names()).toEqual(["Deploy by Platform Team"]);
  });

  it("shows what a plugin may do before it installs", async () => {
    const { user, backend } = setup();
    await user.click(await screen.findByRole("button", { name: "Install GitHub" }));
    const dialog = await screen.findByRole("alertdialog", { name: "Install GitHub 2.0.0?" });
    expect(within(dialog).getByText("Connect to api.github.com")).toBeTruthy();
    expect(
      within(dialog).getByText(/Reviewed and built by Spellbar, signature checked/),
    ).toBeTruthy();
    await user.click(within(dialog).getByRole("button", { name: "Install" }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    const installed = await backend.installedPlugins();
    expect(installed.map((plugin) => plugin.id)).toContain("spellbar.github");
  });

  it("asks again for what an update adds", async () => {
    const { user, backend } = setup();
    await user.click(await screen.findByRole("button", { name: "Update Weather" }));
    const dialog = await screen.findByRole("alertdialog", { name: "Update Weather to 1.1.0?" });
    expect(within(dialog).getByText("1.0.0 → 1.1.0 asks for more:")).toBeTruthy();
    expect(within(dialog).getByText("Connect to api.open-meteo.com")).toBeTruthy();
    expect(within(dialog).queryByText("Write to the clipboard")).toBeNull();
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect((await backend.installedPlugins())[0]?.version).toBe("1.0.0");
    await user.click(screen.getByRole("button", { name: "Update Weather" }));
    await user.click(await screen.findByRole("button", { name: "Allow and Update" }));
    await waitFor(async () => expect((await backend.installedPlugins())[0]?.version).toBe("1.1.0"));
  });

  it("opens a plugin's page with its README and uninstalls it", async () => {
    const { user, backend } = setup();
    await user.click(await screen.findByRole("button", { name: "Weather by Acme" }));
    const page = await screen.findByRole("article", { name: "Weather" });
    expect(within(page).getByRole("heading", { name: "Privacy" })).toBeTruthy();
    expect(within(page).getByText(/Reviewed by Spellbar/)).toBeTruthy();
    await user.click(within(page).getByRole("button", { name: "Uninstall" }));
    // (The page shows the installed version until it is gone.)
    const dialog = await screen.findByRole("alertdialog", { name: "Uninstall Weather?" });
    expect(
      (
        within(dialog).getByRole("checkbox", {
          name: "Also delete what it stored",
        }) as HTMLInputElement
      ).checked,
    ).toBe(true);
    await user.click(within(dialog).getByRole("button", { name: "Uninstall" }));
    await waitFor(async () => expect(await backend.installedPlugins()).toEqual([]));
    expect(await within(page).findByRole("button", { name: "Install" })).toBeTruthy();
  });

  it("follows store links to a plugin", async () => {
    const { backend } = setup();
    await names();
    act(() => backend.openStoreTarget({ marketplace: "team", plugin: "team.deploy" }));
    const page = await screen.findByRole("article", { name: "Deploy" });
    expect(within(page).getByText(/From Team Tools, not reviewed by Spellbar/)).toBeTruthy();
    expect(within(page).getByText("Run kubectl")).toBeTruthy();
  });

  it("adds and removes marketplaces and installs from a source", async () => {
    const { user } = setup();
    await user.click(await screen.findByRole("tab", { name: "Manage" }));
    await user.type(
      screen.getByRole("textbox", { name: "Marketplace source" }),
      "https://github.com/acme/more.git",
    );
    await user.click(screen.getByRole("button", { name: "Add" }));
    expect(await screen.findByRole("tab", { name: "more" })).toBeTruthy();
    // Team Tools comes before the one just added.
    const [remove] = screen.getAllByRole("button", { name: "Remove" });
    await user.click(remove as HTMLElement);
    expect(await screen.findByRole("alertdialog", { name: "Remove Team Tools?" })).toBeTruthy();
    await user.click(
      within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Remove" }),
    );
    await waitFor(() => expect(screen.queryByRole("tab", { name: "Team Tools" })).toBeNull());
    await user.type(screen.getByRole("textbox", { name: "Plugin source" }), "~/code/notes");
    await user.click(screen.getByRole("button", { name: "Install…" }));
    const dialog = await screen.findByRole("alertdialog", { name: "Install Notes 0.1.0?" });
    expect(within(dialog).getByText(/Nobody reviewed it/)).toBeTruthy();
    expect(within(dialog).getByText("Read files in ~/Notes")).toBeTruthy();
  });

  it("names the auto-update switch on screen", async () => {
    const { user } = setup();
    await user.click(await screen.findByRole("tab", { name: "Manage" }));
    const toggle = await screen.findByRole("switch", { name: /Update Team Tools plugins/ });
    const before = toggle.getAttribute("aria-checked");
    // The visible name toggles it too.
    await user.click(screen.getByText("Auto-Update"));
    await waitFor(() => expect(toggle.getAttribute("aria-checked")).not.toBe(before));
  });

  it("words categories, searches and fetch times", () => {
    expect(categoryTitle("developer-tools")).toBe("Developer Tools");
    const listing = { name: "Weather", id: "acme.weather", author: "Acme", description: "x" };
    expect(matches(listing as StoreListing, "acme wea")).toBe(true);
    expect(matches(listing as StoreListing, "github")).toBe(false);
    expect(listedText(1, 0)).toBe("1 plugin");
    expect(listedText(0, 2)).toBe("0 plugins, 2 themes");
    expect(fetchedText(null)).toBe("Never fetched");
    expect(fetchedText(0, 3 * 3_600_000)).toBe("Fetched 3 h ago");
  });

  it("previews a theme in the appearance windows show", async () => {
    const { user, backend } = setup();
    await backend.update({ setting: "theme", value: "dark" });
    await user.click(await screen.findByRole("radio", { name: /^Themes/ }));
    await user.click(await screen.findByRole("button", { name: "Lagoon by Acme" }));
    const page = await screen.findByRole("article", { name: "Lagoon" });
    const shown = within(page).getByRole("radiogroup", { name: "Preview appearance" });
    expect(within(shown).getByRole("radio", { name: "Dark" }).getAttribute("aria-checked")).toBe(
      "true",
    );
  });

  it("installs, uses, updates and uninstalls themes", async () => {
    const { user, backend } = setup();
    await user.click(await screen.findByRole("radio", { name: /^Themes/ }));
    const list = await screen.findByRole("list", { name: "Themes" });
    const themeNames = within(list)
      .getAllByRole("button", { name: / by / })
      .map((button) => button.getAttribute("aria-label"));
    expect(themeNames).toEqual([
      "Ember by Spellbar",
      "Grove by Spellbar",
      "Lagoon by Acme",
      "Midnight by Spellbar",
      "Paper by Spellbar",
      "Rosewood by Acme",
      "Signal by Platform Team",
    ]);
    await user.type(screen.getByRole("searchbox", { name: "Search themes" }), "contrast");
    expect(
      within(screen.getByRole("list", { name: "Themes" }))
        .getAllByRole("button", { name: / by / })
        .map((button) => button.getAttribute("aria-label")),
    ).toEqual(["Signal by Platform Team"]);
    await user.clear(screen.getByRole("searchbox", { name: "Search themes" }));
    // A marketplace's tab counts its own themes.
    expect(screen.getByRole("radio", { name: "Themes (7)" })).toBeTruthy();
    await user.click(screen.getByRole("tab", { name: "Team Tools" }));
    expect(await screen.findByRole("radio", { name: "Themes (1)" })).toBeTruthy();
    await user.click(screen.getByRole("tab", { name: "All" }));

    // A theme the store lists: a live preview from its file, then install and use it.
    await user.click(screen.getByRole("button", { name: "Rosewood by Acme" }));
    const page = await screen.findByRole("article", { name: "Rosewood" });
    expect(within(page).getByRole("figure", { name: "Preview of Rosewood" })).toBeTruthy();
    await user.click(within(page).getByRole("button", { name: "Install" }));
    await user.click(await within(page).findByRole("button", { name: "Use Theme" }));
    await waitFor(() => expect(backend.current().appearance.themeId).toBe("acme.rosewood"));
    expect(await backend.themeSource("acme.rosewood")).toContain("Rosewood");

    // Uninstalling the theme in use goes back to the default theme.
    await user.click(within(page).getByRole("button", { name: "Uninstall" }));
    await waitFor(() => expect(backend.current().appearance.themeId).toBe("spellbar.default"));
    expect((await backend.installedThemes()).map((theme) => theme.id)).toEqual(["acme.lagoon"]);

    // An installed theme with a newer version listed offers the update.
    await user.click(screen.getByRole("button", { name: "All Themes" }));
    await user.click(await screen.findByRole("button", { name: "Lagoon by Acme" }));
    const lagoon = await screen.findByRole("article", { name: "Lagoon" });
    await user.click(await within(lagoon).findByRole("button", { name: "Update" }));
    await waitFor(async () => expect((await backend.installedThemes())[0]?.version).toBe("1.1.0"));

    // Themes that ship with Spellbar need no install.
    await user.click(screen.getByRole("button", { name: "All Themes" }));
    await user.click(await screen.findByRole("button", { name: "Ember by Spellbar" }));
    const ember = await screen.findByRole("article", { name: "Ember" });
    expect(within(ember).queryByRole("button", { name: "Install" })).toBeNull();
    await user.click(within(ember).getByRole("button", { name: "Use Theme" }));
    await waitFor(() => expect(backend.current().appearance.themeId).toBe("spellbar.ember"));
  });
});
