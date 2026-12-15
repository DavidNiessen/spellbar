import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockSettingsBackend } from "../../ipc/mockSettings";
import { SettingsApp } from "../SettingsApp";
import { conflictText, packName, removalMessage, sentence } from "./PacksPanel";
import { outcomeText } from "./SyncPage";

afterEach(cleanup);
beforeEach(() => localStorage.clear());

function setup(page: string) {
  const backend = createMockSettingsBackend();
  const user = userEvent.setup();
  render(<SettingsApp backend={backend} platform="linux" initialPage={page} />);
  return { user, backend };
}

describe("sync and backup settings", () => {
  it("describes what a sync did", () => {
    expect(outcomeText({ kind: "upToDate" })).toBe("Everything is up to date.");
    expect(outcomeText({ kind: "synced", pulled: ["a", "b"], pushed: true })).toBe(
      "Brought 2 changed files from the other computer and sent this computer's changes.",
    );
    expect(outcomeText({ kind: "synced", pulled: [], pushed: false })).toBe(
      "Nothing new from the other computer.",
    );
  });

  it("lists which files sync and which never leave the computer", async () => {
    setup("sync");
    const table = await screen.findByRole("table");
    const token = within(table).getByText("mcp-token").closest("tr");
    expect(token).not.toBeNull();
    expect(within(token as HTMLElement).getByText("Never copied")).toBeTruthy();
    const lock = within(table).getByText("plugins.lock").closest("tr");
    expect(within(lock as HTMLElement).getByText("This computer only")).toBeTruthy();
  });

  it("connects git and finishes a sync with conflicts once every file is decided", async () => {
    const { user, backend } = setup("sync");
    const syncNow = vi.spyOn(backend, "syncNow");
    await user.type(await screen.findByLabelText("Repository"), "https://example.com/me/s.git");
    await user.click(screen.getByRole("button", { name: "Connect and Sync" }));
    await screen.findByText("Everything is up to date.");

    backend.conflictNext();
    await user.click(screen.getByRole("button", { name: "Sync Now" }));
    await screen.findByText(/changed on both computers/);
    const finish = screen.getByRole("button", { name: "Finish Sync" });
    expect(finish).toHaveProperty("disabled", true);
    expect(screen.getByText("Both computers changed the same lines.")).toBeTruthy();

    // Editing keeps the markers at first, so the sync cannot finish yet.
    await user.click(screen.getByRole("radio", { name: "Edit" }));
    const editor = screen.getByRole("textbox", { name: "Merged quicklinks.toml" });
    expect((editor as HTMLTextAreaElement).value).toContain("<<<<<<< this computer");
    expect(finish).toHaveProperty("disabled", true);
    await user.clear(editor);
    await user.type(editor, "merged by hand");
    expect(finish).toHaveProperty("disabled", false);
    await user.click(finish);

    await waitFor(() =>
      expect(syncNow).toHaveBeenLastCalledWith([
        { path: "quicklinks.toml", resolution: { kind: "edited", text: "merged by hand" } },
      ]),
    );
    await waitFor(() => expect(screen.queryByRole("button", { name: "Finish Sync" })).toBeNull());
  });

  it("imports only the files left checked in the preview", async () => {
    const { user, backend } = setup("sync");
    const importSettings = vi.spyOn(backend, "importSettings");
    await user.click(await screen.findByRole("button", { name: "Import…" }));
    const dialog = await screen.findByRole("alertdialog", { name: "Import settings?" });
    await user.click(within(dialog).getByRole("checkbox", { name: "Include snippets.toml" }));
    await user.click(within(dialog).getByRole("button", { name: "Import" }));
    await waitFor(() =>
      expect(importSettings).toHaveBeenCalledWith("/home/ada/Downloads/work.spellbar-settings", [
        "settings.toml",
      ]),
    );
    await screen.findByText("Imported 1 file");
  });

  it("restores a backup after showing what changes", async () => {
    const { user, backend } = setup("sync");
    const restore = vi.spyOn(backend, "restoreBackup");
    const list = await screen.findByRole("list", { name: "Backups" });
    expect(within(list).getByText("Before a sync")).toBeTruthy();
    await user.click(within(list).getAllByRole("button", { name: "Restore…" })[0] as HTMLElement);
    const dialog = await screen.findByRole("alertdialog", { name: "Restore this backup?" });
    expect(within(dialog).getByText("settings.toml")).toBeTruthy();
    await user.click(within(dialog).getByRole("button", { name: "Restore" }));
    await waitFor(() =>
      expect(restore).toHaveBeenCalledWith("2026-12-12_09-00-00-scheduled", ["settings.toml"]),
    );
  });

  it("keeps a group of settings for this computer", async () => {
    const { user } = setup("sync");
    const appearance = await screen.findByRole("checkbox", { name: "Appearance" });
    expect(appearance).toHaveProperty("checked", false);
    await user.click(appearance);
    await waitFor(() =>
      expect(screen.getByRole("checkbox", { name: "Appearance" })).toHaveProperty("checked", true),
    );
  });
});

describe("packs", () => {
  it("derives a pack's name from its title", () => {
    expect(packName("Acme Team Tools")).toBe("acme-team-tools");
    expect(packName("  Café & Co. 2 ")).toBe("cafe-co-2");
    expect(packName("!!")).toBe("");
  });

  it("ends a pack's description as a sentence", () => {
    expect(sentence("Links for the team")).toBe("Links for the team.");
    expect(sentence("Links for the team!")).toBe("Links for the team!");
  });

  it("explains each kind of conflict", () => {
    expect(conflictText({ kind: "ownedBy", pack: "Design" })).toContain('"Design"');
    expect(conflictText({ kind: "changedLocally" })).toContain("You changed this item");
    expect(conflictText({ kind: "exists" })).toContain("puts yours back");
  });

  it("says which items go back to the user's earlier version on removal", () => {
    const quicklink = { kind: "quicklink", id: "issues" } as const;
    const workflow = { kind: "workflow", id: "standup" } as const;
    expect(
      removalMessage({ removed: [quicklink, workflow], changed: [], restored: [workflow] }),
    ).toBe(
      "1 item it installed is removed. 1 item it had replaced goes back to the version you had before: Workflow standup. A backup is made first.",
    );
    expect(removalMessage({ removed: [], changed: [], restored: [] })).toContain(
      "None of its items",
    );
  });

  it("installs a pack, replacing only the items checked", async () => {
    const { user, backend } = setup("store");
    const install = vi.spyOn(backend, "installPack");
    await user.click(await screen.findByRole("tab", { name: "Packs" }));
    await user.type(await screen.findByLabelText("Pack source"), "acme/spellbar-team");
    await user.click(screen.getByRole("button", { name: "Preview…" }));
    const dialog = await screen.findByRole("alertdialog", { name: "Install Team Tools?" });
    expect(within(dialog).getByText("Stand-up Notes")).toBeTruthy();
    expect(within(dialog).getByText(/You have an item with this ID/)).toBeTruthy();
    await user.click(within(dialog).getByRole("checkbox", { name: "Replace Signature" }));
    await user.click(within(dialog).getByRole("button", { name: "Install" }));
    await waitFor(() =>
      expect(install).toHaveBeenCalledWith(
        expect.any(Number),
        [{ kind: "snippet", id: "sig" }],
        false,
      ),
    );
  });

  it("removes a pack and keeps items the user changed unless asked", async () => {
    const { user, backend } = setup("store");
    const remove = vi.spyOn(backend, "removePack");
    await user.click(await screen.findByRole("tab", { name: "Packs" }));
    await user.click(await screen.findByRole("button", { name: "Remove…" }));
    const dialog = await screen.findByRole("alertdialog", { name: "Remove Team Tools?" });
    expect(within(dialog).getByText(/You changed 1 of its items/)).toBeTruthy();
    expect(
      within(dialog).getByText(/back to the version you had before: Workflow standup/),
    ).toBeTruthy();
    await user.click(within(dialog).getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(remove).toHaveBeenCalledWith("team-tools", false));
  });
});
