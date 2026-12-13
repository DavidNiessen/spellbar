import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import { createMockBackend, type MockOptions } from "../ipc/mock";
import { BarApp } from "./BarApp";

afterEach(cleanup);

function setup(options: MockOptions = {}) {
  const user = userEvent.setup();
  const backend = createMockBackend({ history: ["term", "calc", "mail"], ...options });
  render(<BarApp backend={backend} platform="linux" vibrancy={false} startShown />);
  const input = screen.getByRole<HTMLInputElement>("combobox", {
    name: "Search for apps and commands",
  });
  return { user, backend, input };
}

function results() {
  return within(screen.getByRole("listbox", { name: "Results" })).queryAllByRole("option");
}

function selectedTitle() {
  return results()
    .find((option) => option.getAttribute("aria-selected") === "true")
    ?.textContent?.trim();
}

describe("search history (BAR-12)", () => {
  it("goes back through earlier searches with ↑ and forward with ↓", async () => {
    const { user, input } = setup();
    await waitFor(() => expect(results().length).toBeGreaterThan(0));

    await user.keyboard("{ArrowUp}");
    expect(input.value).toBe("term");
    await waitFor(() => expect(selectedTitle()).toMatch(/^Terminal/));
    expect(screen.getByText("Search History · 1 of 3")).toBeTruthy();
    await user.keyboard("{ArrowUp}{ArrowUp}");
    expect(input.value).toBe("mail");
    // The oldest search stays.
    await user.keyboard("{ArrowUp}");
    expect(input.value).toBe("mail");

    await user.keyboard("{ArrowDown}");
    expect(input.value).toBe("calc");
    await user.keyboard("{ArrowDown}{ArrowDown}");
    // Later than the newest is the empty search again.
    expect(input.value).toBe("");
    expect(screen.queryByText(/Search History/)).toBeNull();
    await waitFor(() => expect(selectedTitle()).toMatch(/^Terminal/));
  });

  it("ends when the search is edited, and ↓ moves through results again", async () => {
    const { user, input } = setup();
    await waitFor(() => expect(results().length).toBeGreaterThan(0));
    await user.keyboard("{ArrowUp}");
    await user.type(input, "{Backspace}");
    expect(input.value).toBe("ter");
    await waitFor(() => expect(selectedTitle()).toMatch(/^Terminal/));
    await user.keyboard("{ArrowDown}");
    expect(input.value).toBe("ter");
    expect(selectedTitle()).not.toMatch(/^Terminal/);
  });

  it("only starts from an empty search, at the first result", async () => {
    const { user, input } = setup();
    await waitFor(() => expect(results().length).toBeGreaterThan(1));
    await user.keyboard("{ArrowDown}{ArrowUp}");
    expect(input.value).toBe("");
    await user.type(input, "te");
    await user.keyboard("{ArrowUp}");
    expect(input.value).toBe("te");
  });

  it("remembers what was run, and wraps around as before without history", async () => {
    const { user, backend, input } = setup({ history: [] });
    await waitFor(() => expect(results().length).toBeGreaterThan(1));
    await user.keyboard("{ArrowUp}");
    expect(input.value).toBe("");
    expect(selectedTitle()).not.toMatch(/^Terminal/);
    await user.type(input, "notes");
    await waitFor(() => expect(selectedTitle()).toMatch(/^Notes/));
    await user.keyboard("{Enter}");
    expect(await backend.searchHistory()).toEqual(["notes"]);
  });
});
