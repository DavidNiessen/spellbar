import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockBackend } from "../ipc/mock";
import { BarApp } from "./BarApp";

afterEach(cleanup);

function setup() {
  const backend = createMockBackend();
  const user = userEvent.setup();
  render(<BarApp backend={backend} platform="linux" vibrancy={false} startShown />);
  return { user, backend };
}

function field(): HTMLInputElement {
  const main = screen.getByRole("main", { name: "Spellbar" });
  return within(main).getAllByRole("combobox")[0] as HTMLInputElement;
}

describe("Quick AI", () => {
  it("asks the on-device model with Tab and shows the answer as a view", async () => {
    const { user, backend } = setup();
    const runAction = vi.spyOn(backend, "runAction");
    await user.type(field(), "why is the sky blue");
    await user.keyboard("{Tab}");
    await waitFor(() =>
      expect(runAction).toHaveBeenCalledWith(
        expect.objectContaining({
          itemId: "ai:ask",
          actionId: "open",
          arguments: ["why is the sky blue"],
        }),
      ),
    );
    expect(await screen.findByText("why is the sky blue", { selector: "strong" })).toBeTruthy();
    expect(screen.getByText("Qwen3.5 2B (Q4_K_M)")).toBeTruthy();
  });

  it("enters a scope instead when the text names one", async () => {
    const { user, backend } = setup();
    const runAction = vi.spyOn(backend, "runAction");
    await user.type(field(), "appl");
    await user.keyboard("{Tab}");
    await waitFor(() => expect(document.querySelector("[data-scope]")).toBeTruthy());
    expect(runAction).not.toHaveBeenCalled();
  });

  it("leaves Shift+Tab to the scopes", async () => {
    const { user, backend } = setup();
    const runAction = vi.spyOn(backend, "runAction");
    await user.type(field(), "why is the sky blue");
    await user.keyboard("{Shift>}{Tab}{/Shift}");
    expect(runAction).not.toHaveBeenCalled();
  });
});
