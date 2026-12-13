import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createMockSettingsBackend } from "../../ipc/mockSettings";
import { SettingsApp } from "../SettingsApp";

afterEach(cleanup);
beforeEach(() => localStorage.clear());

function setup() {
  const backend = createMockSettingsBackend();
  const user = userEvent.setup();
  render(<SettingsApp backend={backend} platform="linux" initialPage="window-management" />);
  return { user, backend };
}

describe("window management settings", () => {
  it("lists the custom commands and layouts", async () => {
    setup();
    expect(await screen.findByText("Left 60%")).toBeTruthy();
    expect(screen.getByText("60% × 100% · Current Display")).toBeTruthy();
    expect(screen.getByText("Right Half · Display 2 · 12px gap")).toBeTruthy();
    expect(screen.getByText("Coding")).toBeTruthy();
  });

  it("adds a custom command with a region", async () => {
    const { user, backend } = setup();
    await user.click(await screen.findByRole("button", { name: "Add Command" }));
    await user.type(screen.getByRole("textbox", { name: "Name" }), "Top 40%");
    expect(screen.getByRole("img", { name: "Where “Top 40%” puts the window" })).toBeTruthy();
    const height = screen.getByRole("textbox", { name: "Height" });
    await user.clear(height);
    await user.type(height, "40%");
    const width = screen.getByRole("textbox", { name: "Width" });
    await user.clear(width);
    await user.type(width, "100%");
    await user.click(screen.getAllByRole("button", { name: "Add Command" }).at(-1) as HTMLElement);
    expect(await screen.findByText("100% × 40% · Current Display")).toBeTruthy();
    const saved = (await backend.windowLayouts()).commands.find((c) => c.name === "Top 40%");
    expect(saved?.region).toEqual({ x: "0%", y: "0%", width: "100%", height: "40%" });
    expect(saved?.position).toBe("");
  });

  it("uses a built-in position on another display", async () => {
    const { user, backend } = setup();
    await user.click(await screen.findByRole("button", { name: "Edit Left 60%" }));
    await user.selectOptions(screen.getByRole("combobox", { name: "Display" }), "2");
    await user.selectOptions(screen.getByRole("combobox", { name: "Position" }), "right-half");
    expect(screen.queryByRole("textbox", { name: "Width" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(async () => {
      const saved = (await backend.windowLayouts()).commands.find((c) => c.id === "left-60");
      expect(saved?.display).toBe("2");
      expect(saved?.position).toBe("right-half");
    });
  });

  it("edits a layout's windows", async () => {
    const { user, backend } = setup();
    await user.click(await screen.findByRole("button", { name: "Edit Coding" }));
    const windows = screen.getByRole("list", { name: "Windows" });
    expect(within(windows).getAllByRole("listitem")).toHaveLength(3);

    await user.click(screen.getByRole("button", { name: "Move window 3 up" }));
    await user.click(screen.getByRole("button", { name: "Add Window" }));
    expect(screen.getByRole("group", { name: "Window 4" })).toBeTruthy();
    await user.click(screen.getByRole("radio", { name: "URL" }));
    await user.type(screen.getByRole("textbox", { name: "URL" }), "https://example.com");
    await user.click(screen.getByRole("button", { name: "Remove window 1" }));
    await user.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(async () => {
      const layout = (await backend.windowLayouts()).layouts.find((l) => l.name === "Coding");
      expect(layout?.slots.map((slot) => slot.target)).toEqual([
        "https://docs.rs",
        "org.gnome.Terminal.desktop",
        "https://example.com",
      ]);
    });
  });

  it("fills a new layout from the open windows", async () => {
    const { user } = setup();
    await user.click(await screen.findByRole("button", { name: "Add Layout" }));
    await user.type(screen.getByRole("textbox", { name: "Name" }), "Writing");
    await user.click(screen.getByRole("button", { name: "Use Current Windows" }));
    await waitFor(() =>
      expect(
        within(screen.getByRole("list", { name: "Windows" })).getAllByRole("listitem").length,
      ).toBeGreaterThan(0),
    );
    expect(screen.getByRole("textbox", { name: "Name" })).toHaveProperty("value", "Writing");
  });

  it("removes a command after asking", async () => {
    const { user } = setup();
    await user.click(await screen.findByRole("button", { name: "Remove Left 60%" }));
    const dialog = await screen.findByRole("alertdialog", { name: "Remove “Left 60%”?" });
    await user.click(within(dialog).getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(screen.queryByText("Left 60%")).toBeNull());
  });

  it("turns menu items in root search on", async () => {
    const { user, backend } = setup();
    await user.click(await screen.findByRole("switch", { name: "Menu Items in Root Search" }));
    await waitFor(() => expect(backend.current().windowManagement.menuItemsInRoot).toBe(true));
    expect(screen.getByText(/export a global menu/)).toBeTruthy();
  });
});
