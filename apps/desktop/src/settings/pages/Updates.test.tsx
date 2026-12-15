import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import { createMockSettingsBackend } from "../../ipc/mockSettings";
import { MOCK_UPDATE, type MockUpdatesOptions } from "../../ipc/mockUpdates";
import { SettingsApp } from "../SettingsApp";
import { RELEASES_URL, updateText } from "./Updates";

afterEach(cleanup);

function setup(updates: MockUpdatesOptions = {}) {
  const user = userEvent.setup();
  const backend = createMockSettingsBackend({ updates });
  render(<SettingsApp backend={backend} platform="linux" initialPage="about" />);
  return { user, backend };
}

describe("software update", () => {
  it("checks, downloads and installs a new version, then restarts into it", async () => {
    const { user, backend } = setup();
    await user.click(await screen.findByRole("button", { name: "Check for Updates" }));

    expect(await screen.findByText(/Spellbar 0\.2\.0 is available, released/)).toBeTruthy();
    // The release notes, rendered from Markdown.
    expect(screen.getByRole("heading", { name: "What's New in 0.2.0" })).toBeTruthy();
    expect(screen.getByText(/check, download and install new versions/)).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Download and Install" }));
    expect(
      await screen.findByText("Spellbar 0.2.0 is installed. Restart Spellbar to start using it."),
    ).toBeTruthy();
    expect(screen.queryByRole("heading", { name: /What's New/ })).toBeNull();

    await user.click(screen.getByRole("button", { name: "Restart Spellbar" }));
    await waitFor(() => expect(backend.updateRestarts()).toBe(1));
  });

  it("says when Spellbar is up to date and when a check fails", async () => {
    const { user } = setup({ finds: "nothing" });
    await user.click(await screen.findByRole("button", { name: "Check for Updates" }));
    expect(await screen.findByText(/is the newest version\. Checked at/)).toBeTruthy();
    cleanup();

    const failing = setup({ finds: "error" });
    await failing.user.click(await screen.findByRole("button", { name: "Check for Updates" }));
    expect((await screen.findByRole("alert")).textContent).toContain(
      "Couldn't check for updates: the release server didn't answer",
    );
    expect(screen.getByRole("button", { name: "Try Again" })).toBeTruthy();
  });

  it("explains why a copy cannot update itself and links to the releases", async () => {
    const reason = "Spellbar was installed with Scoop, which keeps it up to date.";
    const { user, backend } = setup({ initial: { state: "unavailable", reason } });
    expect(await screen.findByText(reason)).toBeTruthy();
    expect(screen.queryByRole("switch", { name: "Check Automatically" })).toBeNull();
    let opened: string | null = null;
    backend.openUrl = async (url) => {
      opened = url;
    };
    await user.click(screen.getByRole("button", { name: "Open Releases" }));
    expect(opened).toBe(RELEASES_URL);
  });

  it("turns the daily check off in the settings file", async () => {
    const { user, backend } = setup();
    const automatic = await screen.findByRole("switch", { name: "Check Automatically" });
    expect(automatic.getAttribute("aria-checked")).toBe("true");
    await user.click(automatic);
    await waitFor(() => expect(backend.current().general.checkForUpdates).toBe(false));
  });
});

describe("updateText", () => {
  it("describes the download with its progress", () => {
    expect(
      updateText(
        { state: "downloading", version: "0.2.0", downloaded: 9_437_184, total: MOCK_UPDATE.size },
        "0.1.0",
      ),
    ).toMatch(/^Downloading Spellbar 0\.2\.0… 51% of 18 MB$/);
    expect(
      updateText({ state: "downloading", version: "0.2.0", downloaded: 2048, total: null }, null),
    ).toBe("Downloading Spellbar 0.2.0… 2 KB");
    expect(updateText({ state: "idle" }, "0.1.0")).toContain("Spellbar 0.1.0.");
  });

  it("says how much there is to download when the release says", () => {
    const available = {
      state: "available",
      version: "0.2.0",
      notes: null,
      releasedAt: null,
      size: MOCK_UPDATE.size,
    } as const;
    expect(updateText(available, "0.1.0")).toBe("Spellbar 0.2.0 is available, 18 MB to download.");
    expect(updateText({ ...available, size: null }, "0.1.0")).toBe("Spellbar 0.2.0 is available.");
    expect(updateText({ ...available, releasedAt: MOCK_UPDATE.releasedAt }, "0.1.0")).toMatch(
      /^Spellbar 0\.2\.0 is available, released .+, 18 MB to download\.$/,
    );
  });
});
