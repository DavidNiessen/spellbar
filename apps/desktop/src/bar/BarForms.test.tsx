import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockBackend } from "../ipc/mock";
import { snippetFormView } from "../ipc/mockCommands";
import type { FormView, View } from "../ipc/types";
import { BarApp } from "./BarApp";

afterEach(cleanup);

type User = ReturnType<typeof userEvent.setup>;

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

async function openForm(user: User) {
  await user.type(field(), "create snippet");
  await waitFor(() =>
    expect(
      within(screen.getByRole("listbox", { name: "Results" }))
        .getAllByRole("option")
        .find((option) => option.getAttribute("aria-selected") === "true")?.textContent,
    ).toMatch(/^Create Snippet/),
  );
  await user.keyboard("{Enter}");
  return screen.findByRole("form", { name: "Create Snippet" });
}

const name = () => screen.getByRole("textbox", { name: "Name" }) as HTMLInputElement;
const text = () => screen.getByRole("textbox", { name: "Snippet" }) as HTMLTextAreaElement;
const keyword = () => screen.getByRole("textbox", { name: "Keyword" }) as HTMLInputElement;
const collection = () => screen.getByRole("combobox", { name: "Collection" }) as HTMLSelectElement;
const expand = () =>
  screen.getByRole("checkbox", { name: "Expand the keyword while typing" }) as HTMLInputElement;

/** The message an element points at with `aria-describedby`. */
function description(element: HTMLElement): string {
  return (element.getAttribute("aria-describedby") ?? "")
    .split(" ")
    .filter(Boolean)
    .map((id) => document.getElementById(id)?.textContent ?? "")
    .join(" | ");
}

describe("forms", () => {
  it("renders every kind of field and focuses the first", async () => {
    const { user } = setup();
    const form = await openForm(user);

    expect(within(form).getByText(/^Save text you type often/)).toBeTruthy();
    expect(document.activeElement).toBe(name());
    expect(name().getAttribute("aria-required")).toBe("true");
    expect(text().dataset.monospace).toBeDefined();
    expect(description(text())).toMatch(/^Use \{clipboard\}/);
    expect(keyword().getAttribute("aria-required")).toBeNull();
    expect(collection().value).toBe("general");
    expect(within(collection()).getByRole("group", { name: "Work" })).toBeTruthy();
    expect(expand().checked).toBe(true);
    expect(within(form).getByRole("separator")).toBeTruthy();
    expect(within(form).getByText("Snippets are stored on this device only.")).toBeTruthy();

    // The search field shows the title and takes no text; the footer offers ⌘↵ and ⌘K.
    expect(field().readOnly).toBe(true);
    expect(field().placeholder).toBe("Create Snippet");
    const footer = screen.getByRole("contentinfo");
    expect(within(footer).getByRole("button", { name: /^Create Snippet/ }).textContent).toMatch(
      /Ctrl/,
    );
    expect(within(footer).getByRole("button", { name: /^Actions/ })).toBeTruthy();
  });

  it("moves between fields with Tab and Shift+Tab, wrapping around", async () => {
    const { user } = setup();
    await openForm(user);
    const order = [name(), text(), keyword(), collection(), expand()];
    for (const next of [...order.slice(1), order[0]]) {
      await user.keyboard("{Tab}");
      expect(document.activeElement).toBe(next);
    }
    await user.keyboard("{Shift>}{Tab}{/Shift}");
    expect(document.activeElement).toBe(expand());
  });

  it("checks required fields before submitting and clears an error on input", async () => {
    const { user, backend } = setup();
    const viewAction = vi.spyOn(backend, "viewAction");
    await openForm(user);
    await user.click(keyword());

    await user.keyboard("{Control>}{Enter}{/Control}");
    expect(viewAction).not.toHaveBeenCalled();
    await waitFor(() => expect(document.activeElement).toBe(name()));
    expect(name().getAttribute("aria-invalid")).toBe("true");
    expect(description(name())).toBe("Name is required");
    expect(text().getAttribute("aria-invalid")).toBe("true");
    expect(description(text())).toMatch(/^Snippet is required \| Use/);
    expect(keyword().getAttribute("aria-invalid")).toBeNull();

    await user.keyboard("Standup");
    expect(name().getAttribute("aria-invalid")).toBeNull();
    expect(description(name())).toBe("");
    expect(text().getAttribute("aria-invalid")).toBe("true");
  });

  it("submits every value with Enter in a single-line field or mod+Enter anywhere", async () => {
    const { user, backend } = setup();
    const viewAction = vi.spyOn(backend, "viewAction");
    await openForm(user);

    await user.keyboard("Standup{Tab}Daily at 9:30{Enter}Room 4{Tab};std{Tab}");
    expect(text().value).toBe("Daily at 9:30\nRoom 4");
    await user.selectOptions(collection(), "reviews");
    await user.click(expand());
    expect(viewAction).not.toHaveBeenCalled();

    // Enter in a text area adds a line; mod+Enter there submits.
    await user.click(text());
    await user.keyboard("{Control>}{Enter}{/Control}");
    expect(viewAction).toHaveBeenCalledWith(
      expect.objectContaining({
        itemId: "",
        actionId: "create",
        form: {
          name: "Standup",
          text: "Daily at 9:30\nRoom 4",
          keyword: ";std",
          collection: "reviews",
          expand: false,
        },
      }),
    );
    // The mock confirms in the HUD, which closes the bar.
    await waitFor(() => expect(screen.getByRole("main").dataset.phase).toBe("hidden"));
  });

  it("submits with Enter in a single-line field", async () => {
    const { user, backend } = setup();
    const viewAction = vi.spyOn(backend, "viewAction");
    await openForm(user);
    await user.keyboard("Standup{Tab}Hello{Tab}{Enter}");
    expect(viewAction).toHaveBeenCalledOnce();
    expect(viewAction.mock.calls[0]?.[0].form).toMatchObject({ keyword: "", expand: true });
  });

  it("shows the command's field errors in place and keeps the values", async () => {
    const { user, backend } = setup();
    const viewAction = vi.spyOn(backend, "viewAction");
    await openForm(user);
    await user.keyboard("Signature{Tab}Best regards{Tab}my sig{Enter}");

    expect(viewAction).toHaveBeenCalledOnce();
    await waitFor(() =>
      expect(description(keyword())).toMatch(/^Keywords can't contain spaces \| Typing/),
    );
    expect(description(name())).toBe("Choose another name");
    expect(screen.getByText("A snippet named “Signature” already exists")).toBeTruthy();
    // Focus moves to the first field with an error; the form stays open with its values.
    expect(document.activeElement).toBe(name());
    expect(screen.getByRole("form", { name: "Create Snippet" })).toBeTruthy();
    expect(keyword().value).toBe("my sig");
    expect(backend.openViews()).toBe(1);

    await user.clear(name());
    await user.type(name(), "Regards");
    await user.clear(keyword());
    await user.type(keyword(), "rg{Enter}");
    expect(viewAction).toHaveBeenCalledTimes(2);
    await waitFor(() => expect(screen.getByRole("main").dataset.phase).toBe("hidden"));
  });

  it("keeps what the user entered when the command renders the form again", async () => {
    const { user, backend } = setup();
    await openForm(user);
    await user.keyboard("Standup");

    const base = snippetFormView().render("") as FormView & { type: "form" };
    const rerendered: View = {
      ...base,
      fields: base.fields.map((entry) =>
        entry.type === "textField" ? { ...entry, defaultValue: `${entry.id} from command` } : entry,
      ),
    };
    vi.spyOn(backend, "viewAction").mockResolvedValueOnce({ type: "update", view: rerendered });
    // Run the second action from the action panel; it gets the values without a required check.
    await user.keyboard("{Control>}k{/Control}");
    const panel = await screen.findByRole("dialog", { name: "Actions for Create Snippet" });
    await user.click(within(panel).getByText("Copy Snippet Text"));

    await waitFor(() => expect(keyword().value).toBe("keyword from command"));
    expect(name().value).toBe("Standup");
    // Focus returns to the field it was in before the panel opened.
    expect(document.activeElement).toBe(name());
  });

  it("runs other actions without the required check", async () => {
    const { user, backend } = setup();
    const viewAction = vi.spyOn(backend, "viewAction");
    await openForm(user);
    await user.keyboard("{Tab}Some text{Control>}{Shift>}c{/Shift}{/Control}");
    expect(viewAction).toHaveBeenCalledWith(
      expect.objectContaining({ actionId: "copy", form: expect.objectContaining({ name: "" }) }),
    );
    await waitFor(() => expect(screen.getByRole("main").dataset.phase).toBe("hidden"));
  });

  it("goes back with Escape and keeps unsent values while a view is pushed on top", async () => {
    const { user, backend } = setup();
    await openForm(user);
    await user.keyboard("Standup{Tab}");
    expect(document.activeElement).toBe(text());

    // A view pushed from the form and popped again returns to the same field and values.
    vi.spyOn(backend, "viewAction").mockResolvedValueOnce({
      type: "push",
      view: {
        id: 99,
        title: "Preview",
        query: "",
        view: { type: "detail", markdown: "Preview", metadata: [], actions: [], loading: false },
      },
    });
    await user.keyboard("{Control>}{Shift>}c{/Shift}{/Control}");
    await waitFor(() => expect(field().placeholder).toBe("Preview"));
    await user.keyboard("{Escape}");
    await screen.findByRole("form", { name: "Create Snippet" });
    expect(name().value).toBe("Standup");
    expect(document.activeElement).toBe(text());

    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("form")).toBeNull());
    expect(field()).toHaveProperty("value", "create snippet");
    expect(backend.openViews()).toBe(0);
  });

  it("shows a rejection outside a form as a toast", async () => {
    const { user, backend } = setup();
    vi.spyOn(backend, "runAction").mockResolvedValueOnce({
      type: "invalid",
      errors: { message: null, fields: [{ field: "query", message: "Too short" }] },
    });
    await user.type(field(), "lock screen");
    await waitFor(() => expect(screen.getAllByRole("option")[0]?.textContent).toMatch(/^Lock/));
    await user.keyboard("{Enter}");
    expect(await screen.findByText("Too short")).toBeTruthy();
    expect(screen.getByRole("main").dataset.phase).toBe("shown");
  });
});

describe("views the main process presents", () => {
  const icon = { type: "glyph", name: "text" } as const;

  it("opens the presented view in place of root search", async () => {
    const { backend, user } = setup();
    await user.type(field(), "cal");
    await act(() => backend.present(snippetFormView(), icon));

    expect(await screen.findByRole("form", { name: "Create Snippet" })).toBeTruthy();
    expect(backend.openViews()).toBe(1);

    // Leaving it goes back to an empty root search.
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("form")).toBeNull());
    expect(field().value).toBe("");
    expect(backend.openViews()).toBe(0);
  });

  it("replaces the views that were open", async () => {
    const { backend, user } = setup();
    await openForm(user);
    expect(backend.openViews()).toBe(1);
    await act(() => backend.present(snippetFormView(), icon));
    await waitFor(() => expect(backend.openViews()).toBe(1));
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("form")).toBeNull());
  });
});
