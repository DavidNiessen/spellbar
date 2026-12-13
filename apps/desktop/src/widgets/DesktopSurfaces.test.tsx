import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockBackend } from "../ipc/mock";
import { DesktopWidgetApp, nearestSize, sizeWidth } from "./DesktopWidgetApp";
import { DockApp, HIDE_AFTER_MS } from "./DockApp";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

function desktop() {
  const backend = createMockBackend({
    widgetLayout: {
      desktop: [
        {
          placement: { instance: "w4", widget: "builtin:calendar", size: "medium" },
          level: "desktop",
          locked: false,
        },
      ],
    },
  });
  render(<DesktopWidgetApp backend={backend} instance="w4" />);
  return { backend, user: userEvent.setup() };
}

describe("desktop widgets", () => {
  it("show their widget and move with the pointer", async () => {
    const { backend } = desktop();
    await waitFor(() => expect(screen.getByText("Design review")).toBeTruthy());
    fireEvent.pointerDown(screen.getByText("Up Next"), { button: 0 });
    expect(backend.drags()).toEqual(["w4"]);
  });

  it("go among the windows, lock, and leave the desktop", async () => {
    const { backend, user } = desktop();
    await waitFor(() => expect(screen.getByText("Design review")).toBeTruthy());
    await user.click(screen.getByRole("button", { name: "Desktop" }));
    await waitFor(() => expect(backend.savedLayout().desktop[0]?.level).toBe("normal"));
    await user.click(await screen.findByRole("button", { name: "Lock" }));
    await waitFor(() => expect(backend.savedLayout().desktop[0]?.locked).toBe(true));
    // Locked: no toolbar, and the pointer does not move it.
    await waitFor(() => expect(screen.queryByRole("button", { name: "Lock" })).toBeNull());
    fireEvent.pointerDown(screen.getByText("Up Next"), { button: 0 });
    expect(backend.drags()).toEqual([]);
  });

  it("are removed from their window", async () => {
    const { backend, user } = desktop();
    await user.click(
      await screen.findByRole("button", { name: "Remove Up Next from the desktop" }),
    );
    await waitFor(() => expect(backend.savedLayout().desktop).toEqual([]));
    await waitFor(() =>
      expect(screen.getByText("This widget is no longer on the desktop")).toBeTruthy(),
    );
  });

  it("resize from the keyboard through the widget's sizes", async () => {
    const { backend, user } = desktop();
    const handle = await screen.findByRole("slider", { name: "Size of Up Next" });
    expect(handle.getAttribute("aria-valuetext")).toBe("medium");
    handle.focus();
    await user.keyboard("{ArrowRight}");
    await waitFor(() => expect(backend.savedLayout().desktop[0]?.placement.size).toBe("large"));
    await user.keyboard("{Home}");
    await waitFor(() => expect(backend.savedLayout().desktop[0]?.placement.size).toBe("small"));
    expect(screen.getByRole("main", { name: "Up Next widget" })).toBeTruthy();
  });

  it("resize to the nearest size the widget has", () => {
    expect(sizeWidth("small")).toBe(172);
    expect(sizeWidth("medium")).toBe(352);
    expect(nearestSize(["small", "medium", "large"], 300)).toBe("medium");
    expect(nearestSize(["small", "large"], 400)).toBe("small");
    expect(nearestSize(["small", "large"], 600)).toBe("large");
  });
});

function dock(autoHide = false) {
  const backend = createMockBackend({
    widgetLayout: {
      dock: {
        items: [
          { instance: "w5", widget: "builtin:timers", size: "small" },
          { instance: "w6", widget: "builtin:system", size: "small" },
        ],
        autoHide,
      },
    },
  });
  const view = render(<DockApp backend={backend} />);
  return { backend, view, user: userEvent.setup() };
}

describe("the dock", () => {
  it("shows its widgets and moves between edges", async () => {
    const { backend, user } = dock();
    await waitFor(() => expect(screen.getByText("Tea")).toBeTruthy());
    expect(screen.getByRole("img", { name: /CPU/ })).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Move to the next edge" }));
    await waitFor(() => expect(backend.savedLayout().dock.edge).toBe("left"));
    await waitFor(() =>
      expect(screen.getByRole("main", { name: "Widget dock" }).dataset.vertical).toBe("true"),
    );
  });

  it("hides to a sliver and comes out when the pointer reaches it", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { view } = dock(true);
    await waitFor(() => expect(view.container.querySelector("[data-edge]")).not.toBeNull());
    expect(screen.queryByRole("main")).toBeNull();
    const sliver = view.container.querySelector("[data-edge]") as HTMLElement;
    fireEvent.pointerEnter(sliver);
    const strip = await screen.findByRole("main", { name: "Widget dock" });
    fireEvent.pointerLeave(strip);
    act(() => vi.advanceTimersByTime(HIDE_AFTER_MS + 10));
    await waitFor(() => expect(screen.queryByRole("main")).toBeNull());
  });

  it("removes widgets and closes", async () => {
    const { backend, user } = dock();
    await user.click(await screen.findByRole("button", { name: "Remove Timers from the dock" }));
    await waitFor(() =>
      expect(backend.savedLayout().dock.items.map((item) => item.instance)).toEqual(["w6"]),
    );
    await user.click(screen.getByRole("button", { name: "Close the dock" }));
    await waitFor(() => expect(backend.savedLayout().dock.enabled).toBe(false));
  });
});
