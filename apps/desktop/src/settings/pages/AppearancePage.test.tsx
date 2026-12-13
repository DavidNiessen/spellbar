import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockSettingsBackend } from "../../ipc/mockSettings";
import { SettingsApp } from "../SettingsApp";

vi.mock("../themes/screenshot", () => ({
  themeScreenshots: () => [
    "data:image/png;base64,iVBORw0KGgo=",
    "data:image/png;base64,iVBORw0KGgp=",
  ],
}));

afterEach(cleanup);
beforeEach(() => localStorage.clear());

function setup(backend = createMockSettingsBackend()) {
  const user = userEvent.setup();
  render(<SettingsApp backend={backend} platform="linux" initialPage="appearance" />);
  return { user, backend };
}

const cards = async () => {
  const list = await screen.findByRole("list", { name: "Themes" });
  return within(list)
    .getAllByRole("button", { name: /^Use / })
    .map((button) => ({
      name: button.getAttribute("aria-label"),
      current: button.getAttribute("aria-pressed") === "true",
    }));
};

describe("appearance page", () => {
  it("lists the built-in, the user's and installed themes, and uses the one picked", async () => {
    const { user, backend } = setup();
    await waitFor(async () => expect(await cards()).toHaveLength(8));
    expect(await cards()).toEqual([
      { name: "Use Spellbar", current: true },
      { name: "Use High Contrast", current: false },
      { name: "Use Paper", current: false },
      { name: "Use Grove", current: false },
      { name: "Use Ember", current: false },
      { name: "Use Midnight", current: false },
      { name: "Use Dusk", current: false },
      { name: "Use Lagoon", current: false },
    ]);
    await user.click(screen.getByRole("button", { name: "Use Ember" }));
    await waitFor(() => expect(backend.current().appearance.themeId).toBe("spellbar.ember"));
    expect((await cards()).find((card) => card.current)?.name).toBe("Use Ember");
  });

  it("makes a theme from the one in use, checks its contrast and saves it", async () => {
    const { user, backend } = setup();
    await user.click(await screen.findByRole("button", { name: "New Theme" }));
    expect(await screen.findByRole("heading", { name: "Spellbar Copy" })).toBeTruthy();
    // The live preview draws the bar's own components with the theme.
    const preview = screen.getByRole("figure", { name: "Preview of Spellbar Copy" });
    expect(within(preview).getByText("Copied to clipboard")).toBeTruthy();
    expect(within(preview).getByText("Location is required")).toBeTruthy();

    const name = screen.getByRole("textbox", { name: "Name" });
    await user.clear(name);
    await user.type(name, "Ocean");
    const id = screen.getByRole("textbox", { name: "ID" });
    await user.clear(id);
    await user.type(id, "me.ocean");

    // A weak secondary text color is a warning; unreadable text is an error that stops saving.
    const secondary = screen.getByRole("textbox", { name: "Secondary Text" });
    await user.clear(secondary);
    await user.type(secondary, "#7f7f7f{Enter}");
    await waitFor(() =>
      expect(screen.getByRole("list", { name: "Problems" }).textContent).toMatch(
        /Secondary Text on the panel is 3\.84:1; WCAG AA asks for 4\.5:1/,
      ),
    );
    const text = screen.getByRole("textbox", { name: "Text" });
    await user.clear(text);
    await user.type(text, "#eeeeee{Enter}");
    expect(await screen.findByText(/^Text on the panel is/)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Save and Use" })).toHaveProperty("disabled", true);

    await user.clear(text);
    await user.type(text, "#111111{Enter}");
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Save and Use" })).toHaveProperty(
        "disabled",
        false,
      ),
    );
    await user.click(screen.getByRole("button", { name: "Save and Use" }));
    await waitFor(() => expect(backend.current().appearance.themeId).toBe("me.ocean"));
    const saved = await backend.themeSource("me.ocean");
    expect(saved && JSON.parse(saved)).toMatchObject({
      id: "me.ocean",
      name: "Ocean",
      colors: { light: { text: "#111111", textSecondary: "#7f7f7f" } },
    });
  });

  it("picks a color from the screen and works a color out again", async () => {
    const { user } = setup();
    await user.click(await screen.findByRole("button", { name: "New Theme" }));
    await user.click(await screen.findByRole("button", { name: "Accent: pick from the screen" }));
    await waitFor(() =>
      expect(screen.getByRole("textbox", { name: "Accent" })).toHaveProperty("value", "#d9480f"),
    );
    const hover = screen.getByRole("textbox", { name: "Hover" });
    fireEvent.change(hover, { target: { value: "#ff000033" } });
    fireEvent.blur(hover);
    await user.click(
      screen.getByRole("button", { name: "Hover: work it out from the other colors" }),
    );
    expect(screen.getByRole("textbox", { name: "Hover" })).toHaveProperty("value", "");
  });

  it("edits, exports and deletes the user's themes", async () => {
    const { user, backend } = setup();
    await user.click(await screen.findByRole("button", { name: "Use Dusk" }));
    await waitFor(() => expect(backend.current().appearance.themeId).toBe("ada.dusk"));
    const dusk = screen.getByRole("button", { name: "Use Dusk" }).closest("div") as HTMLElement;
    await user.click(within(dusk).getByRole("button", { name: "Export" }));
    expect(await screen.findByText("Exported to /home/ada/Downloads/ada.dusk.json")).toBeTruthy();
    await user.click(within(dusk).getByRole("button", { name: "Delete" }));
    const dialog = await screen.findByRole("alertdialog", { name: "Delete Dusk?" });
    await user.click(within(dialog).getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(backend.current().appearance.themeId).toBe("spellbar.default"));
    await waitFor(async () =>
      expect((await cards()).map((card) => card.name)).not.toContain("Use Dusk"),
    );
  });

  it("imports a theme into the editor and prepares a submission", async () => {
    const { user } = setup();
    await user.click(await screen.findByRole("button", { name: "Import…" }));
    expect(await screen.findByRole("heading", { name: "Imported" })).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Prepare for Submission…" }));
    const dialog = await screen.findByRole("alertdialog", { name: "Prepare for Submission" });
    expect(within(dialog).getByText("Screenshots (2)")).toBeTruthy();
    expect(
      (within(dialog).getByRole("textbox", { name: "README.md" }) as HTMLTextAreaElement).value,
    ).toContain("# Imported");
    await user.type(
      within(dialog).getByRole("textbox", { name: "Marketplace repository" }),
      "/home/ada/code/spellbar",
    );
    await user.click(within(dialog).getByRole("button", { name: "Write Folder" }));
    expect(
      await screen.findByText(/Wrote \/home\/ada\/code\/spellbar\/themes\/ada\.imported/),
    ).toBeTruthy();
  });
});
