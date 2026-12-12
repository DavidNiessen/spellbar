import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import { createMockBackend } from "../ipc/mock";
import { BarApp } from "./BarApp";

afterEach(cleanup);

const permission = {
  title: "Allow “Issues” to connect to api.example.com?",
  message: "The plugin declares the network capability and uses it for the first time.",
  choices: [
    { id: "deny", title: "Don't Allow", destructive: true },
    { id: "always", title: "Always Allow", destructive: false },
    { id: "once", title: "Allow Once", destructive: false },
  ],
};

function setup() {
  const user = userEvent.setup();
  const backend = createMockBackend();
  render(<BarApp backend={backend} platform="linux" vibrancy={false} startShown />);
  return { user, backend };
}

describe("plugin questions", () => {
  it("offer every choice and pick the last with Enter", async () => {
    const { user, backend } = setup();
    let answer: Promise<string | null> = Promise.resolve(null);
    act(() => {
      answer = backend.ask(permission);
    });
    const dialog = await screen.findByRole("alertdialog", { name: permission.title });
    expect(dialog.textContent).toContain("first time");
    const buttons = screen.getAllByRole("button").map((button) => button.textContent);
    expect(buttons).toEqual(["Don't Allow", "Always Allow", "Allow Once↵"]);
    await waitFor(() => expect(document.activeElement?.textContent).toBe("Allow Once↵"));
    await user.keyboard("{Enter}");
    await expect(answer).resolves.toBe("once");
    expect(screen.queryByRole("alertdialog")).toBeNull();
  });

  it("answer with the button clicked, or nothing when dismissed", async () => {
    const { user, backend } = setup();
    let answer: Promise<string | null> = Promise.resolve(null);
    act(() => {
      answer = backend.ask(permission);
    });
    await user.click(await screen.findByRole("button", { name: "Don't Allow" }));
    await expect(answer).resolves.toBe("deny");

    act(() => {
      answer = backend.ask(permission);
    });
    await screen.findByRole("alertdialog");
    await user.keyboard("{Escape}");
    await expect(answer).resolves.toBeNull();
  });
});
