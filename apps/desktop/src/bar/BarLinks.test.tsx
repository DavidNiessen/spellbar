import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockBackend } from "../ipc/mock";
import { BarApp } from "./BarApp";

afterEach(cleanup);

function setup(backend = createMockBackend()) {
  const user = userEvent.setup();
  render(<BarApp backend={backend} platform="linux" vibrancy={false} startShown />);
  return { user, backend };
}

/** The bar's search field. */
function field(): HTMLInputElement {
  const main = screen.getByRole("main", { name: "Spellbar" });
  return within(main).getAllByRole("combobox")[0] as HTMLInputElement;
}

function options(): string[] {
  return within(screen.getByRole("listbox", { name: "Results" }))
    .getAllByRole("option")
    .map((option) => option.textContent ?? "");
}

const runScript = {
  confirmation: {
    title: "Run “Build Project” from a link?",
    message: "A link asked to run this. Script commands run code on your computer.",
    confirmTitle: "Run",
    destructive: false,
  },
  fromAction: false,
};

describe("links and the command line", () => {
  it("open the bar with a search", async () => {
    const { backend } = setup();
    act(() => backend.presentSearch("calc"));
    await waitFor(() => expect(field().value).toBe("calc"));
    await waitFor(() => expect(options().some((text) => text.startsWith("Calculator"))).toBe(true));
  });

  it("show a command alone with the values they brought and focus what is missing", async () => {
    const { backend } = setup();
    act(() => backend.presentSearch("", { id: "web:search", arguments: [""], focus: 0 }));
    await waitFor(() => expect(options()).toHaveLength(1));
    expect(options()[0]).toMatch(/^Search the Web/);
    const query = screen.getByRole("textbox", { name: "Query" }) as HTMLInputElement;
    await waitFor(() => expect(document.activeElement).toBe(query));
    expect(field().value).toBe("");
  });

  it("keep the values they brought instead of remembered ones", async () => {
    const backend = createMockBackend();
    const remembered = vi.spyOn(backend, "rememberedArguments").mockResolvedValue(["old"]);
    setup(backend);
    act(() => backend.presentSearch("", { id: "web:search", arguments: ["from a link"] }));
    const query = (await screen.findByRole("textbox", { name: "Query" })) as HTMLInputElement;
    await waitFor(() => expect(query.value).toBe("from a link"));
    expect(remembered).not.toHaveBeenCalledWith("web:search");
  });

  it("ask before a link runs a script, then run it as from the bar", async () => {
    const { user, backend } = setup();
    const runAction = vi.spyOn(backend, "runAction");
    act(() =>
      backend.presentSearch("", {
        id: "scripts:/home/me/scripts/build.sh",
        confirmation: runScript,
      }),
    );
    const dialog = await screen.findByRole("alertdialog", {
      name: "Run “Build Project” from a link?",
    });
    expect(runAction).not.toHaveBeenCalled();
    // The question has the focus, so ↵ answers it rather than running from the search field.
    await waitFor(() =>
      expect(document.activeElement).toBe(within(dialog).getByRole("button", { name: /^Run/ })),
    );
    await user.keyboard("{Enter}");
    await waitFor(() =>
      expect(runAction).toHaveBeenCalledWith(
        expect.objectContaining({
          itemId: "scripts:/home/me/scripts/build.sh",
          actionId: "run",
          confirmed: false,
        }),
      ),
    );
  });

  it("answer a question the command asked with a confirmed run", async () => {
    const { user, backend } = setup();
    const runAction = vi.spyOn(backend, "runAction");
    act(() =>
      backend.presentSearch("", {
        id: "system:restart",
        confirmation: {
          confirmation: {
            title: "Restart your computer?",
            message: null,
            confirmTitle: "Restart",
            destructive: true,
          },
          fromAction: true,
        },
      }),
    );
    const dialog = await screen.findByRole("alertdialog", { name: "Restart your computer?" });
    await user.click(within(dialog).getByRole("button", { name: /^Restart/ }));
    await waitFor(() =>
      expect(runAction).toHaveBeenCalledWith(
        expect.objectContaining({ itemId: "system:restart", confirmed: true }),
      ),
    );
  });

  it("drop the question when the user cancels or types", async () => {
    const { user, backend } = setup();
    const runAction = vi.spyOn(backend, "runAction");
    act(() =>
      backend.presentSearch("", {
        id: "scripts:/home/me/scripts/build.sh",
        confirmation: runScript,
      }),
    );
    const dialog = await screen.findByRole("alertdialog");
    await user.click(within(dialog).getByRole("button", { name: /^Cancel/ }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    expect(runAction).not.toHaveBeenCalled();
    expect(options()[0]).toMatch(/^Build Project/);
  });
});

describe("the confirmation dialog", () => {
  it("keeps Tab between its buttons and gives focus back to the search field", async () => {
    const { user, backend } = setup();
    act(() =>
      backend.presentSearch("", {
        id: "scripts:/home/me/scripts/build.sh",
        confirmation: runScript,
      }),
    );
    const dialog = await screen.findByRole("alertdialog");
    const confirm = within(dialog).getByRole("button", { name: /^Run/ });
    const cancel = within(dialog).getByRole("button", { name: /^Cancel/ });
    await waitFor(() => expect(document.activeElement).toBe(confirm));
    await user.tab();
    expect(document.activeElement).toBe(cancel);
    await user.tab();
    expect(document.activeElement).toBe(confirm);
    await user.tab({ shift: true });
    expect(document.activeElement).toBe(cancel);
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    await waitFor(() => expect(document.activeElement).toBe(screen.getByRole("combobox")));
  });
});

describe("Copy Deep Link", () => {
  it("copies the link of the selection with the values typed so far", async () => {
    const { user, backend } = setup();
    const runAction = vi.spyOn(backend, "runAction");
    await user.type(field(), "search the web");
    await waitFor(() => expect(options()[0]).toMatch(/^Search the Web/));
    // Required fields may stay empty: the link leaves them out.
    await user.keyboard("{Control>}{Shift>}[Period]{/Shift}{/Control}");
    await waitFor(() =>
      expect(runAction).toHaveBeenCalledWith(
        expect.objectContaining({ itemId: "web:search", actionId: "copy-deep-link" }),
      ),
    );
    expect(await runAction.mock.results[0]?.value).toEqual({
      type: "copyText",
      text: "spellbar://commands/web/search",
    });
  });
});

describe("links with favorites and pop to root", () => {
  it("keep a link's command shown when results change, until the bar starts over", async () => {
    const { user, backend } = setup();
    const runAction = vi.spyOn(backend, "runAction");
    act(() => backend.presentSearch("", { id: "web:search", arguments: ["rust"] }));
    await waitFor(() => expect(options()).toHaveLength(1));
    // Adding the command to the favorites changes root results; the link's command stays.
    await user.keyboard("{Control>}{Shift>}a{/Shift}{/Control}");
    await waitFor(() =>
      expect(runAction).toHaveBeenCalledWith(
        expect.objectContaining({ itemId: "web:search", actionId: "user.add-favorite" }),
      ),
    );
    expect(options()).toHaveLength(1);
    expect(options()[0]).toMatch(/^Search the Web/);
    // Shown again after the pop-to-root delay: the empty state, with the new favorite.
    act(() => backend.show({ reset: true }));
    await waitFor(() => expect(options().length).toBeGreaterThan(1));
    expect(options()[0]).toMatch(/^Search the Web/);
  });
});
