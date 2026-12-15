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

function chip(): HTMLElement | null {
  return document.querySelector("[data-scope]");
}

function titles(): string[] {
  const list = screen.queryByRole("listbox", { name: "Results" });
  return list
    ? within(list)
        .queryAllByRole("option")
        .map((option) => option.textContent ?? "")
    : [];
}

describe("scoped search", () => {
  it("turns a keyword and a space into a chip and searches only that scope", async () => {
    const { user, backend } = setup();
    const search = vi.spyOn(backend, "search");
    await user.type(field(), "a ");
    await waitFor(() => expect(chip()?.dataset.scope).toBe("apps"));
    expect(field().value).toBe("");
    // The scope's own sentence-case placeholder, not one built from its title.
    expect(field().placeholder).toBe("Search applications…");
    // The empty scope lists its items.
    await waitFor(() => expect(titles().length).toBeGreaterThan(3));

    await user.type(field(), "term");
    await waitFor(() => expect(search).toHaveBeenLastCalledWith("term", "apps"));
    await waitFor(() => expect(titles()[0]).toMatch(/^Terminal/));
    expect(titles().some((title) => title.startsWith("Search the Web"))).toBe(false);
  });

  it("builds the placeholder from the title when the scope sets none", async () => {
    const { user } = setup();
    await user.type(field(), "cmd ");
    await waitFor(() => expect(chip()?.dataset.scope).toBe("commands"));
    expect(field().placeholder).toBe("Search Commands…");
  });

  it("says which scope found nothing", async () => {
    const { user } = setup();
    await user.type(field(), "a zzqx");
    await waitFor(() => expect(chip()?.dataset.scope).toBe("apps"));
    await waitFor(() =>
      expect(screen.getByText("No results for “zzqx” in Applications")).toBeTruthy(),
    );
  });

  it("removes the chip with Backspace, leaving the keyword", async () => {
    const { user } = setup();
    await user.type(field(), "cmd ");
    await waitFor(() => expect(chip()?.dataset.scope).toBe("commands"));
    await user.keyboard("{Backspace}");
    expect(chip()).toBeNull();
    expect(field().value).toBe("cmd");
  });

  it("goes through scopes with Tab and completes names", async () => {
    const { user } = setup();
    await user.click(field());
    await user.keyboard("{Tab}");
    await waitFor(() => expect(chip()?.dataset.scope).toBe("apps"));
    await user.keyboard("{Tab}");
    await waitFor(() => expect(chip()?.dataset.scope).toBe("commands"));
    await user.keyboard("{Escape}");
    expect(chip()).toBeNull();

    await user.type(field(), "appl");
    await user.keyboard("{Tab}");
    await waitFor(() => expect(chip()?.dataset.scope).toBe("apps"));
    expect(field().value).toBe("");
  });

  it("opens the view of a command scope with the rest as its search", async () => {
    const { user } = setup();
    await user.type(field(), "c ");
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Back to Search" })).toBeTruthy(),
    );
    expect(chip()).toBeNull();
    await user.type(field(), "x");
    expect(field().value).toBe("x");
    await user.keyboard("{Backspace}{Backspace}");
    await waitFor(() =>
      expect(screen.queryByRole("button", { name: "Back to Search" })).toBeNull(),
    );
  });
});

describe("completions", () => {
  it("replaces the view's search text when an action asks for it", async () => {
    const { user, backend } = setup();
    await user.type(field(), "c ");
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Back to Search" })).toBeTruthy(),
    );
    vi.spyOn(backend, "viewAction").mockResolvedValue({ type: "setQuery", query: "completed " });
    const viewSearch = vi.spyOn(backend, "viewSearch");
    await user.keyboard("{Enter}");
    await waitFor(() => expect(field().value).toBe("completed "));
    expect(viewSearch).toHaveBeenLastCalledWith(expect.any(Number), "completed ");
  });
});
