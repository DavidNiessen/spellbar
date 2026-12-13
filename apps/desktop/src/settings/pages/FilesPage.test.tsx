import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createMockSettingsBackend } from "../../ipc/mockSettings";
import { SettingsApp } from "../SettingsApp";

afterEach(cleanup);
beforeEach(() => localStorage.clear());

function setup(page: "files" | "clipboard" = "files") {
  const backend = createMockSettingsBackend();
  const user = userEvent.setup();
  render(<SettingsApp backend={backend} platform="linux" initialPage={page} />);
  return { user, backend };
}

describe("content index settings", () => {
  it("shows the content index's state and saves which files it reads", async () => {
    const { user, backend } = setup();
    expect(await screen.findByText(/12,874 files read, 23 without readable text/)).toBeTruthy();
    expect(screen.getByRole("button", { name: /Rebuild Content Index/ })).toBeTruthy();

    await user.click(screen.getByRole("checkbox", { name: "PDF" }));
    await waitFor(() =>
      expect(backend.current().files.contentKinds).toEqual(["text", "code", "office", "images"]),
    );
    await user.click(screen.getByRole("checkbox", { name: "PDF" }));
    await waitFor(() =>
      expect(backend.current().files.contentKinds).toEqual([
        "text",
        "code",
        "pdf",
        "office",
        "images",
      ]),
    );
  });

  it("turns the content index and the system's index off separately", async () => {
    const { user, backend } = setup();
    await user.click(await screen.findByRole("switch", { name: "Spellbar's Content Index" }));
    await waitFor(() => expect(backend.current().files.contentIndex).toBe(false));
    expect(backend.current().files.systemContentSearch).toBe(true);
    await waitFor(() =>
      expect(screen.queryByRole("button", { name: /Rebuild Content Index/ })).toBeNull(),
    );
    expect(screen.getByRole("group", { name: "Files the content index reads" })).toHaveProperty(
      "disabled",
      true,
    );

    await user.click(screen.getByRole("switch", { name: "System Content Index" }));
    await waitFor(() => expect(backend.current().files.systemContentSearch).toBe(false));
  });

  it("turns reading copied images on and off", async () => {
    const { user, backend } = setup("clipboard");
    const toggle = await screen.findByRole("switch", { name: "Text in Images" });
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    await user.click(toggle);
    await waitFor(() => expect(backend.current().clipboard.recognizeText).toBe(false));
  });
});
