import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createMockSettingsBackend, FOCUS_CATEGORIES } from "../../ipc/mockSettings";
import { SettingsApp } from "../SettingsApp";
import { focusPresetSummary, siteDomain } from "./FocusPage";

afterEach(cleanup);
beforeEach(() => localStorage.clear());

function setup(page: string) {
  const backend = createMockSettingsBackend();
  const user = userEvent.setup();
  render(<SettingsApp backend={backend} platform="linux" initialPage={page} />);
  return { user, backend };
}

describe("focus settings", () => {
  it("keeps sites as bare domains", () => {
    expect(siteDomain(" https://www.YouTube.com/watch?v=1 ")).toBe("youtube.com");
    expect(siteDomain("news.ycombinator.com:443/item")).toBe("news.ycombinator.com");
    expect(siteDomain("")).toBe("");
  });

  it("sums up a preset", () => {
    const preset = {
      id: "p",
      name: "P",
      mode: "block" as const,
      categories: ["social", "chat"],
      apps: ["Steam"],
      sites: ["a.com", "b.com"],
    };
    expect(focusPresetSummary(preset, FOCUS_CATEGORIES)).toBe(
      "Blocks Social Media, Chat, 1 app, 2 sites",
    );
    expect(
      focusPresetSummary({ ...preset, mode: "allow", categories: [], apps: [], sites: [] }, []),
    ).toBe("Allows only the system's apps");
  });

  it("changes the session settings", async () => {
    const { user, backend } = setup("focus");
    const minutes = await screen.findByRole("textbox", { name: "Default Session Length" });
    await user.clear(minutes);
    await user.type(minutes, "50{Enter}");
    await waitFor(() => expect(backend.current().focus.defaultMinutes).toBe(50));

    await user.selectOptions(screen.getByRole("combobox", { name: "Default Preset" }), "none");
    await waitFor(() => expect(backend.current().focus.preset).toBe("none"));

    await user.click(screen.getByRole("radio", { name: "Only remind" }));
    await waitFor(() => expect(backend.current().focus.blockedApps).toBe("warn"));

    await user.click(screen.getByRole("switch", { name: "Focus Bar" }));
    await waitFor(() => expect(backend.current().focus.focusBar).toBe(false));
  });

  it("adds a preset with a category, an app and a site", async () => {
    const { user } = setup("focus");
    await screen.findByRole("button", { name: "Edit Deep Work" });
    await user.click(screen.getByRole("button", { name: "Add Preset" }));
    await user.type(screen.getByRole("textbox", { name: "Name" }), "Writing");
    await user.click(screen.getByRole("radio", { name: "Allow only what's listed" }));
    await user.click(screen.getByRole("checkbox", { name: "Chat" }));
    await user.type(
      screen.getByRole("textbox", { name: "Sites" }),
      "https://docs.example.com/x{Enter}",
    );
    expect(screen.getByText("docs.example.com")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Add App…" }));
    const picker = await screen.findByRole("dialog", { name: "Add an App" });
    const option = (await within(picker).findAllByRole("option"))[0];
    if (!option) throw new Error("no apps");
    await user.click(option);
    await user.click(within(picker).getByRole("button", { name: "Add" }));
    await user.click(screen.getByRole("button", { name: "Add Preset" }));
    const edit = await screen.findByRole("button", { name: "Edit Writing" });
    expect(edit.closest("div")?.parentElement?.textContent).toContain(
      "Allows only Chat, 1 app, 1 site",
    );
    await user.click(edit);
    expect(screen.getByText("1Password")).toBeTruthy();
  });

  it("removes a preset after asking", async () => {
    const { user } = setup("focus");
    await screen.findByRole("button", { name: "Remove Deep Work, No Chat" });
    await user.click(screen.getByRole("button", { name: "Remove Deep Work, No Chat" }));
    const dialog = screen.getByRole("alertdialog");
    await user.click(within(dialog).getByRole("button", { name: "Remove" }));
    await waitFor(() =>
      expect(screen.queryByRole("button", { name: "Edit Deep Work, No Chat" })).toBeNull(),
    );
  });
});

describe("notes settings", () => {
  it("shows the folder and changes it", async () => {
    const { user, backend } = setup("notes");
    await screen.findByText("/home/ada/.local/share/spellbar/notes");
    await user.click(screen.getByRole("button", { name: "Change Folder…" }));
    await waitFor(() => expect(backend.current().notes.folder).toBe("/home/ada/Projects"));
    await screen.findByText("/home/ada/Projects");
    await user.click(screen.getByRole("button", { name: "Use the Default Folder" }));
    await waitFor(() => expect(backend.current().notes.folder).toBe(""));

    await user.click(screen.getByRole("switch", { name: "Notes in Root Search" }));
    await waitFor(() => expect(backend.current().notes.inRoot).toBe(false));
  });
});
