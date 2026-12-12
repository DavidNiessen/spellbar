import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { createMockBackend } from "../ipc/mock";
import { AlertApp } from "./AlertApp";

afterEach(cleanup);

describe("AlertApp", () => {
  it("shows alerts sent before it loaded, newest first", async () => {
    const backend = createMockBackend();
    backend.alert("Tea", "5 min is up.", "Restart");
    backend.alert("Eggs", "7 min is up.");
    render(<AlertApp backend={backend} />);

    const cards = await screen.findAllByRole("alert");
    expect(cards.map((card) => card.getAttribute("aria-labelledby"))).toHaveLength(2);
    expect(cards[0]?.textContent).toContain("Eggs");
    expect(cards[0]?.textContent).toContain("7 min is up.");
    expect(cards[1]?.textContent).toContain("Tea");
  });

  it("keeps an alert until it is dismissed or its action runs", async () => {
    const backend = createMockBackend();
    render(<AlertApp backend={backend} />);
    let tea = 0;
    let eggs = 0;
    act(() => {
      tea = backend.alert("Tea", "5 min is up.", "Restart");
      eggs = backend.alert("Eggs", "7 min is up.");
    });
    expect(await screen.findAllByRole("alert")).toHaveLength(2);
    // Only an alert with an action offers it.
    expect(screen.getAllByRole("button", { name: "Restart" })).toHaveLength(1);

    fireEvent.click(screen.getByRole("button", { name: "Restart" }));
    await waitFor(() => expect(screen.getAllByRole("alert")).toHaveLength(1));
    fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());

    expect(backend.alertAnswers()).toEqual([
      { id: tea, performed: true },
      { id: eggs, performed: false },
    ]);
  });

  it("dismisses the newest alert with Escape", async () => {
    const backend = createMockBackend();
    const tea = backend.alert("Tea", "5 min is up.");
    const eggs = backend.alert("Eggs", "7 min is up.");
    render(<AlertApp backend={backend} />);
    expect(await screen.findAllByRole("alert")).toHaveLength(2);

    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(screen.getAllByRole("alert")).toHaveLength(1));
    expect(screen.getByRole("alert").textContent).toContain("Tea");
    expect(backend.alertAnswers()).toEqual([{ id: eggs, performed: false }]);
    expect(tea).toBeLessThan(eggs);
  });
});
