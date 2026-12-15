import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockBackend } from "../ipc/mock";
import type { MockView } from "../ipc/mockCommands";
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

  it("keep the keyboard while the view behind them opens", async () => {
    const { user, backend } = setup();
    const perform = vi.fn(() => ({ type: "keepOpen" as const }));
    // A plugin view whose ↵ action would otherwise take the Enter meant for the question.
    const view: MockView = {
      title: "Answer",
      render: () => ({
        type: "list",
        search: { placeholder: "Filter…", filtering: false, dropdown: null },
        sections: [
          {
            title: null,
            items: [
              {
                id: "answer",
                title: "…",
                subtitle: null,
                icon: { type: "none" },
                keywords: [],
                accessories: [],
                actions: [
                  { id: "copy", title: "Copy Answer", shortcut: "Enter", style: "regular" },
                ],
                detail: null,
                matchRanges: [],
              },
            ],
          },
        ],
        empty: null,
        showDetail: false,
        loading: true,
        selected: null,
        pagination: null,
      }),
      perform,
    };
    let answer: Promise<string | null> = Promise.resolve(null);
    act(() => {
      answer = backend.ask(permission);
    });
    await waitFor(() => expect(document.activeElement?.textContent).toBe("Allow Once↵"));
    await act(() => backend.present(view, { type: "glyph", name: "blocks" }));
    await screen.findByText("…");
    expect(document.activeElement?.textContent).toBe("Allow Once↵");
    await user.keyboard("{Enter}");
    await expect(answer).resolves.toBe("once");
    expect(perform).not.toHaveBeenCalled();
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
