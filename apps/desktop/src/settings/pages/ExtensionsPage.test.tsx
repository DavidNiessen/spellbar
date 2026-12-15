import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockSettingsBackend } from "../../ipc/mockSettings";
import { SettingsApp } from "../SettingsApp";
import { intervalText } from "./ExtensionsPage";

afterEach(cleanup);
beforeEach(() => localStorage.clear());

function setup() {
  const user = userEvent.setup();
  const backend = createMockSettingsBackend();
  render(<SettingsApp backend={backend} platform="linux" initialPage="extensions" />);
  return { user, backend };
}

describe("extensions page", () => {
  it("lists plugins with their commands and what they may do", async () => {
    const { user, backend } = setup();
    const tree = await screen.findByRole("navigation", { name: "Extensions" });
    const entries = within(tree)
      .getAllByRole("button")
      .map((button) => button.textContent);
    expect(entries).toEqual(["Issues", "Search Issues", "Count Open Issues", "Issues Menu"]);
    const network = screen.getByRole("radiogroup", {
      name: "Connect to jsonplaceholder.typicode.com",
    });
    expect(within(network).getByRole("radio", { name: "Ask" }).getAttribute("aria-checked")).toBe(
      "true",
    );
    await user.click(within(network).getByRole("radio", { name: "Allow" }));
    await waitFor(async () => {
      const [issues] = await backend.extensionList();
      expect(issues?.capabilities[0]?.state).toBe("allow");
    });
  });

  it("sets a command's alias and hotkey and hides it from root search", async () => {
    const { user, backend } = setup();
    const tree = await screen.findByRole("navigation", { name: "Extensions" });
    await user.click(within(tree).getByRole("button", { name: "Search Issues" }));
    const alias = await screen.findByRole("textbox", { name: "Alias for Search Issues" });
    expect(alias).toHaveProperty("value", "is");
    await user.clear(alias);
    await user.type(alias, "iss{Enter}");
    const recorder = screen.getByRole("textbox", { name: "Hotkey for Search Issues" });
    recorder.focus();
    await user.keyboard("{Control>}{Alt>}i{/Alt}{/Control}");
    await user.click(screen.getByRole("switch", { name: "Show Search Issues in root search" }));
    await waitFor(async () => {
      const rows = (await backend.commandList()).flatMap((group) => group.commands);
      const row = rows.find(
        (candidate) => candidate.id === "plugins:spellbar.issues/search-issues",
      );
      expect(row?.alias).toBe("iss");
      expect(row?.hotkey).toBe("Ctrl+Alt+I");
      expect(row?.enabled).toBe(false);
    });
    // Commands search does not list have no search settings.
    await user.click(within(tree).getByRole("button", { name: "Issues Menu" }));
    expect(screen.queryByRole("textbox", { name: /^Alias for/ })).toBeNull();
  });

  it("saves preferences and shows what was not accepted", async () => {
    const { user, backend } = setup();
    const author = (await screen.findByRole("textbox", { name: "Author" })) as HTMLInputElement;
    expect(author.value).toBe("Ada");
    // Laid out for a settings section, not as a pane of the bar.
    expect(screen.getByRole("form", { name: "Issues Preferences" }).dataset.layout).toBe(
      "embedded",
    );
    await user.clear(author);
    await user.type(author, "Grace");
    await user.click(screen.getByRole("button", { name: "Save" }));
    await screen.findByText("Saved");
    const [issues] = await backend.extensionList();
    const field = issues?.preferences.fields.find(
      (candidate) => "id" in candidate && candidate.id === "author",
    );
    expect(field && "defaultValue" in field ? field.defaultValue : null).toBe("Grace");
  });

  it("says when passwords are kept in an encrypted file because there is no keyring", async () => {
    const backend = createMockSettingsBackend();
    const list = backend.extensionList.bind(backend);
    vi.spyOn(backend, "extensionList").mockImplementation(async () =>
      (await list()).map((extension) => ({ ...extension, secretsInFile: true })),
    );
    render(<SettingsApp backend={backend} platform="linux" initialPage="extensions" />);
    expect(
      await screen.findByText(
        "Passwords are stored in an encrypted file because no keyring is available.",
      ),
    ).toBeTruthy();
  });

  it("shows a command's own preferences and how often it runs", async () => {
    const { user } = setup();
    await user.click(await screen.findByRole("button", { name: "Count Open Issues" }));
    expect(await screen.findByText("Runs in the background, every minute")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Search Issues" }));
    expect(await screen.findByRole("checkbox", { name: /Show closed issues/ })).toBeTruthy();
  });

  it("words intervals", () => {
    expect(intervalText(60)).toBe("every minute");
    expect(intervalText(900)).toBe("every 15 minutes");
    expect(intervalText(7200)).toBe("every 2 hours");
    expect(intervalText(86_400)).toBe("every day");
    expect(intervalText(90)).toBe("every 90 seconds");
  });
});
