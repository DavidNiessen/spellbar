import { act, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { createMockBackend } from "../ipc/mock";
import { HudApp } from "./HudApp";

describe("HudApp", () => {
  it("shows confirmations as status and failures as alerts", () => {
    const backend = createMockBackend();
    render(<HudApp backend={backend} />);

    act(() => backend.hud("Copied to Clipboard"));
    expect(screen.getByRole("status").textContent).toBe("Copied to Clipboard");

    act(() => backend.hud("remote not reachable", true));
    const alert = screen.getByRole("alert");
    expect(alert.textContent).toBe("remote not reachable");
    expect(alert.hasAttribute("data-failed")).toBe(true);
    expect(screen.queryByRole("status")).toBeNull();
  });
});
