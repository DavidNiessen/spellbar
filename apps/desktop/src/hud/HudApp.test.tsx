import { act, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockBackend } from "../ipc/mock";
import { HudApp } from "./HudApp";

afterEach(() => vi.useRealTimers());

describe("HudApp", () => {
  it("says confirmations politely and failures at once, through lasting live regions", () => {
    vi.useFakeTimers();
    const backend = createMockBackend();
    render(<HudApp backend={backend} />);

    act(() => backend.hud("Copied to Clipboard"));
    act(() => vi.advanceTimersByTime(60));
    expect(document.querySelector('[aria-live="polite"]')?.textContent).toBe("Copied to Clipboard");
    expect(screen.getByText("Copied to Clipboard", { selector: "span" })).toBeTruthy();

    act(() => backend.hud("remote not reachable", true));
    act(() => vi.advanceTimersByTime(60));
    expect(document.querySelector('[aria-live="assertive"]')?.textContent).toBe(
      "remote not reachable",
    );
    const pill = screen.getByText("remote not reachable", { selector: "span" }).parentElement;
    expect(pill?.hasAttribute("data-failed")).toBe(true);
    expect(pill?.getAttribute("aria-hidden")).toBe("true");
  });
});
