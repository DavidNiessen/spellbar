import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import { createMockBackend } from "../ipc/mock";
import { BarApp } from "./BarApp";
import { COMPACT_ANIMATION_MS } from "./useCompact";

afterEach(() => {
  cleanup();
  delete document.documentElement.dataset.reduceMotion;
});

function setup({ compact = true, vibrancy = false } = {}) {
  const user = userEvent.setup();
  const backend = createMockBackend({ bar: { compact } });
  render(
    <BarApp
      backend={backend}
      platform="linux"
      vibrancy={vibrancy}
      startShown
      preferences={{ compact }}
    />,
  );
  const input = screen.getByRole("combobox", { name: "Search for apps and commands" });
  const panel = screen.getByRole("main", { name: "Spellbar" });
  return { user, backend, input, panel };
}

function listShown() {
  return screen.queryByRole("listbox", { name: "Results" }) !== null;
}

describe("compact mode (BAR-11)", () => {
  it("shows only the search field until something is typed, then opens", async () => {
    const { user, backend, input, panel } = setup();
    expect(panel.dataset.compact).toBe("collapsed");
    expect(listShown()).toBe(false);

    await user.type(input, "term");
    await waitFor(() => expect(panel.dataset.compact).toBe("expanded"));
    expect(listShown()).toBe(true);
    // The window grows at once; the page animates the clip.
    expect(backend.expansions()).toEqual([{ expanded: true, animate: false }]);

    await user.clear(input);
    expect(panel.dataset.compact).toBe("collapsing");
    // The window shrinks once the content has closed up.
    expect(backend.expansions()).toHaveLength(1);
    await waitFor(() => expect(panel.dataset.compact).toBe("collapsed"), {
      timeout: COMPACT_ANIMATION_MS * 4,
    });
    expect(backend.expansions().at(-1)).toEqual({ expanded: false, animate: false });
    expect(listShown()).toBe(false);
  });

  it("opens on ↓ to show the favorites and recent items", async () => {
    const { user, panel } = setup();
    await user.keyboard("{ArrowDown}");
    await waitFor(() => expect(panel.dataset.compact).toBe("expanded"));
    expect(listShown()).toBe(true);
  });

  it("lets the main process animate the window where it has a native material", async () => {
    const { user, backend, input, panel } = setup({ vibrancy: true });
    await user.type(input, "t");
    await waitFor(() => expect(panel.dataset.compact).toBe("expanded"));
    expect(backend.expansions()).toEqual([{ expanded: true, animate: true }]);
    await user.clear(input);
    expect(backend.expansions().at(-1)).toEqual({ expanded: false, animate: true });
  });

  it("changes at once with reduced motion", async () => {
    document.documentElement.dataset.reduceMotion = "";
    const { user, backend, input, panel } = setup({ vibrancy: true });
    await user.type(input, "t");
    expect(panel.dataset.compact).toBe("expanded");
    await user.clear(input);
    expect(panel.dataset.compact).toBe("collapsed");
    expect(backend.expansions()).toEqual([
      { expanded: true, animate: false },
      { expanded: false, animate: false },
    ]);
  });

  it("follows the setting while the bar is open", async () => {
    const { backend, panel } = setup({ compact: false });
    expect(panel.dataset.compact).toBeUndefined();
    expect(listShown()).toBe(true);
    act(() => backend.setBarPreferences({ compact: true }));
    await waitFor(() => expect(panel.dataset.compact).toBe("collapsed"));
    expect(listShown()).toBe(false);
    act(() => backend.setBarPreferences({ compact: false }));
    await waitFor(() => expect(panel.dataset.compact).toBeUndefined());
    expect(listShown()).toBe(true);
  });
});
