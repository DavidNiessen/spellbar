import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import { createMockBackend } from "../ipc/mock";
import type { WidgetPlacement } from "../ipc/types";
import { BarApp } from "./BarApp";

afterEach(cleanup);

const ROW: WidgetPlacement[] = [
  { instance: "w1", widget: "builtin:clock", size: "small" },
  { instance: "w2", widget: "builtin:calendar", size: "medium" },
];

function setup(widgets: WidgetPlacement[] = ROW) {
  const backend = createMockBackend({ widgets, favorites: ["apps:terminal"] });
  const user = userEvent.setup();
  render(<BarApp backend={backend} platform="linux" vibrancy={false} startShown />);
  return { user, backend };
}

function field(): HTMLInputElement {
  const main = screen.getByRole("main", { name: "Spellbar" });
  return within(main).getAllByRole("combobox")[0] as HTMLInputElement;
}

function row(): HTMLElement | null {
  return screen.queryByRole("listbox", { name: "Widgets" });
}

function selectedWidget(): string | null {
  const active = field().getAttribute("aria-activedescendant");
  const element = active ? document.getElementById(active) : null;
  return element?.closest("[role=listbox]")?.getAttribute("aria-label") === "Widgets"
    ? (element?.getAttribute("aria-label") ?? element?.textContent ?? null)
    : null;
}

describe("widget row", () => {
  it("shows above the results while nothing is typed", async () => {
    const { user } = setup();
    await waitFor(() => expect(row()).not.toBeNull());
    await waitFor(() => expect(screen.getByText("Design review")).toBeTruthy());
    await user.type(field(), "ter");
    await waitFor(() => expect(row()).toBeNull());
    await user.clear(field());
    await waitFor(() => expect(row()).not.toBeNull());
  });

  it("is entered with ↑ from the first result and walked with the arrows", async () => {
    const { user, backend } = setup();
    await waitFor(() => expect(screen.getByText("Up Next")).toBeTruthy());
    await user.keyboard("{ArrowUp}");
    expect(selectedWidget()).toBe("Clock");
    await user.keyboard("{ArrowRight}");
    expect(selectedWidget()).toBe("Up Next");
    // ↵ runs the widget's first action.
    await user.keyboard("{Enter}");
    await waitFor(() =>
      expect(backend.widgetActions()).toEqual([
        { instance: "w2", row: "", action: "open:calendar:schedule" },
      ]),
    );
    // → reaches the Edit tile and stops there; ↓ gives the keyboard back to the results.
    await user.keyboard("{ArrowRight}{ArrowRight}");
    expect(selectedWidget()).toBe("Edit");
    await user.keyboard("{ArrowDown}");
    expect(selectedWidget()).toBeNull();
  });

  it("lets Tab go through the widgets and out", async () => {
    const { user } = setup();
    await waitFor(() => expect(screen.getByText("Up Next")).toBeTruthy());
    await user.keyboard("{ArrowUp}");
    await user.keyboard("{Tab}");
    expect(selectedWidget()).toBe("Up Next");
    await user.keyboard("{Shift>}{Tab}{Tab}{/Shift}");
    expect(selectedWidget()).toBeNull();
  });

  it("stays away without widgets", async () => {
    setup([]);
    await waitFor(() => expect(screen.getByText(/Terminal/)).toBeTruthy());
    expect(row()).toBeNull();
  });
});

describe("customize mode", () => {
  function slots(): string[] {
    return screen
      .getAllByTestId("customize-slot")
      .map((slot) => slot.getAttribute("aria-label") ?? "");
  }

  it("opens from the Edit tile and saves a reordered, resized row", async () => {
    const { user, backend } = setup();
    await waitFor(() => expect(screen.getByText("Up Next")).toBeTruthy());
    await user.keyboard("{ArrowUp}{ArrowRight}{ArrowRight}{Enter}");
    await waitFor(() => expect(slots()).toEqual(["Clock, Small", "Up Next, Medium"]));

    // ⌥→ moves the clock after the calendar, S makes it medium.
    await user.keyboard("{Alt>}{ArrowRight}{/Alt}");
    expect(slots()).toEqual(["Up Next, Medium", "Clock, Small"]);
    await user.keyboard("s");
    expect(slots()).toEqual(["Up Next, Medium", "Clock, Medium"]);
    await user.keyboard("{Enter}");
    await waitFor(() =>
      expect(backend.savedRow()).toEqual([
        { instance: "w2", widget: "builtin:calendar", size: "medium" },
        { instance: "w1", widget: "builtin:clock", size: "medium" },
      ]),
    );
    await waitFor(() => expect(row()).not.toBeNull());
  });

  it("adds from the gallery and removes with ⌫", async () => {
    const { user, backend } = setup();
    await waitFor(() => expect(screen.getByText("Up Next")).toBeTruthy());
    act(() => backend.customizeWidgets());
    await waitFor(() => expect(slots()).toHaveLength(2));
    await user.keyboard("{Backspace}");
    expect(slots()).toEqual(["Up Next, Medium"]);
    // ↓ to the gallery, → to World Clock, ↵ adds it at its first size.
    await user.keyboard("{ArrowDown}{ArrowRight}{Enter}");
    expect(slots()).toEqual(["Up Next, Medium", "World Clock, Medium"]);
    // It cannot render before it is saved, and says so instead of loading forever.
    expect(screen.getAllByTestId("customize-slot")[1]?.textContent).toContain(
      "Shows once you press Done",
    );
    await user.click(screen.getByRole("button", { name: "Done" }));
    await waitFor(() =>
      expect(backend.savedRow().map((placement) => placement.widget)).toEqual([
        "builtin:calendar",
        "builtin:world-clock",
      ]),
    );
    expect(backend.savedRow()[1]?.instance).not.toBe("");
  });

  it("pins the chosen widget to the desktop or the dock", async () => {
    const { user, backend } = setup();
    await waitFor(() => expect(screen.getByText("Up Next")).toBeTruthy());
    act(() => backend.customizeWidgets());
    await waitFor(() => expect(slots()).toHaveLength(2));
    await user.keyboard("{ArrowRight}d");
    await waitFor(() =>
      expect(backend.savedLayout().desktop.map((widget) => widget.placement.widget)).toEqual([
        "builtin:calendar",
      ]),
    );
    expect(screen.getByText("Up Next is on the desktop")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Add to Dock" }));
    await waitFor(() => expect(backend.savedLayout().dock.items).toHaveLength(1));
    // The row itself stays as it was.
    expect(backend.savedRow()).toEqual(ROW);
  });

  it("starts from an empty search and keeps the gallery choice on ↓", async () => {
    const { user, backend } = setup();
    await waitFor(() => expect(screen.getByText("Up Next")).toBeTruthy());
    // Run from root search, as the Customize Widgets command is.
    await user.type(field(), "customize");
    act(() => backend.customizeWidgets());
    await waitFor(() => expect(slots()).toHaveLength(2));
    expect(field().value).toBe("");
    const chosen = () =>
      screen
        .getByRole("listbox", { name: "Customize widgets" })
        .getAttribute("aria-activedescendant");
    await user.keyboard("{ArrowDown}{ArrowRight}");
    const second = chosen();
    expect(second).toMatch(/gallery-1$/);
    await user.keyboard("{ArrowDown}");
    expect(chosen()).toBe(second);
    await user.keyboard("{Escape}");
    // Nothing typed: the row is back.
    await waitFor(() => expect(row()).not.toBeNull());
  });

  it("ends when a link opens a search", async () => {
    const { backend } = setup();
    await waitFor(() => expect(screen.getByText("Up Next")).toBeTruthy());
    act(() => backend.customizeWidgets());
    await waitFor(() => expect(slots()).toHaveLength(2));
    act(() => backend.presentSearch(""));
    await waitFor(() =>
      expect(screen.queryByRole("listbox", { name: "Customize widgets" })).toBeNull(),
    );
  });

  it("leaves everything as it was on Escape", async () => {
    const { user, backend } = setup();
    await waitFor(() => expect(screen.getByText("Up Next")).toBeTruthy());
    act(() => backend.customizeWidgets());
    await waitFor(() => expect(slots()).toHaveLength(2));
    await user.keyboard("{Backspace}{Escape}");
    await waitFor(() => expect(row()).not.toBeNull());
    expect(backend.savedRow()).toEqual(ROW);
  });
});
