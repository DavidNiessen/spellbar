import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockBackend } from "../ipc/mock";
import type { MockView } from "../ipc/mockCommands";
import type { FormView, ListItem, View } from "../ipc/types";
import { BarApp } from "./BarApp";
import { SELECTION_REPORT_MS } from "./useBar";
import { baseName } from "./views/FormPane";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const icon = { type: "glyph", name: "blocks" } as const;

function setup(backend = createMockBackend()) {
  const user = userEvent.setup();
  render(<BarApp backend={backend} platform="linux" vibrancy={false} startShown />);
  return { user, backend };
}

function row(id: string): ListItem {
  return {
    id,
    title: `Row ${id}`,
    subtitle: null,
    icon: { type: "none" },
    keywords: [],
    accessories: [],
    actions: [{ id: "open", title: "Open", shortcut: "Enter", style: "regular" }],
    detail: null,
    matchRanges: [],
  };
}

/** A list of `pages` pages of `size` rows that loads the next page when asked, like a plugin. */
function pagedView(size: number, pages: number) {
  const state = { loaded: 1, selections: [] as (string | null)[] };
  const view: MockView = {
    title: "Paged",
    render(): View {
      const items = Array.from({ length: state.loaded * size }, (_, index) => row(String(index)));
      return {
        type: "list",
        search: { placeholder: "Filter…", filtering: false, dropdown: null },
        sections: [{ title: null, items }],
        empty: null,
        showDetail: false,
        loading: false,
        selected: null,
        pagination: { hasMore: state.loaded < pages },
      };
    },
    perform: () => ({ type: "keepOpen" }),
    select(itemId) {
      state.selections.push(itemId);
    },
    loadMore() {
      state.loaded += 1;
    },
  };
  return { view, state };
}

const options = () =>
  within(screen.getByRole("listbox", { name: "Results" })).getAllByRole("option");

describe("paginated lists", () => {
  it("load the next page near the end until there are no more", async () => {
    const { backend } = setup();
    const loadMore = vi.spyOn(backend, "viewLoadMore");
    const { view, state } = pagedView(20, 3);
    await act(() => backend.present(view, icon));
    // The test DOM has no layout, so the list is "short" and asks for more until it has all.
    await waitFor(() => expect(options()).toHaveLength(60));
    expect(state.loaded).toBe(3);
    expect(loadMore).toHaveBeenCalledTimes(2);
  });

  it("stop asking when a page adds nothing", async () => {
    const { backend } = setup();
    const loadMore = vi.spyOn(backend, "viewLoadMore");
    const { view } = pagedView(5, 3);
    // A plugin that says it has more but never adds any.
    view.loadMore = () => {};
    await act(() => backend.present(view, icon));
    await waitFor(() => expect(loadMore).toHaveBeenCalledTimes(1));
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(loadMore).toHaveBeenCalledTimes(1);
    expect(options()).toHaveLength(5);
  });
});

describe("selection reports", () => {
  it("tell the view the selected row, throttled and with the latest row last", async () => {
    const { backend, user } = setup();
    const { view, state } = pagedView(10, 1);
    await act(() => backend.present(view, icon));
    await waitFor(() => expect(state.selections).toEqual(["0"]));

    // Five quick moves arrive as at most a couple of reports, ending on the row reached.
    await user.keyboard("{ArrowDown}{ArrowDown}{ArrowDown}{ArrowDown}{ArrowDown}");
    await new Promise((resolve) => setTimeout(resolve, SELECTION_REPORT_MS * 2));
    expect(state.selections.at(-1)).toBe("5");
    expect(state.selections.length).toBeLessThanOrEqual(3);
    expect(backend.selections().every((report) => report.itemId !== null)).toBe(true);
  });
});

describe("toasts after an action returned", () => {
  it("show in the footer while the view is open, and go when it hides them", async () => {
    const { backend } = setup();
    const { view } = pagedView(3, 1);
    await act(() => backend.present(view, icon));
    await waitFor(() => expect(options()).toHaveLength(3));
    const id = 1;

    act(() => backend.toast(id, { style: "failure", message: "Could not sync" }));
    const status = screen.getByRole("status");
    expect(status.textContent).toContain("Could not sync");
    act(() => backend.toast(id, null));
    expect(status.textContent).not.toContain("Could not sync");

    // A view the bar no longer shows does not show its toasts.
    act(() => backend.toast(99, { style: "success", message: "Elsewhere" }));
    expect(status.textContent).not.toContain("Elsewhere");
  });
});

/** A form with the three pickers. */
function pickerForm(required = false): FormView {
  return {
    description: null,
    loading: false,
    actions: [{ id: "submit", title: "Save", shortcut: "Enter", style: "regular" }],
    fields: [
      {
        type: "datePicker",
        id: "due",
        title: "Due",
        info: null,
        kind: "date",
        defaultValue: "2026-12-24",
        required,
      },
      {
        type: "tagPicker",
        id: "labels",
        title: "Labels",
        placeholder: null,
        info: null,
        options: [
          { value: "bug", title: "Bug" },
          { value: "docs", title: "Docs" },
          { value: "ui", title: "UI" },
        ],
        defaultValue: ["bug", "gone"],
        required,
      },
      {
        type: "filePicker",
        id: "files",
        title: "Attachments",
        info: null,
        multiple: true,
        directories: false,
        defaultValue: [],
        required,
      },
    ],
  };
}

describe("pickers", () => {
  it("edit dates, tags and files and submit them as values", async () => {
    const { backend, user } = setup();
    const viewAction = vi.spyOn(backend, "viewAction");
    const pickFiles = vi.spyOn(backend, "pickFiles");
    const view: MockView = {
      title: "New Issue",
      render: () => ({ type: "form", ...pickerForm() }),
      perform: () => ({ type: "keepOpen" }),
    };
    await act(() => backend.present(view, icon));
    const form = await screen.findByRole("form", { name: "New Issue" });

    const due = within(form).getByLabelText("Due") as HTMLInputElement;
    expect(due.type).toBe("date");
    expect(due.value).toBe("2026-12-24");

    // Unknown default tags are left out; chosen tags are chips that can be removed.
    const chosen = within(form).getByRole("list", { name: "Labels: chosen" });
    expect(
      within(chosen)
        .getAllByRole("listitem")
        .map((item) => item.textContent),
    ).toEqual(["Bug"]);
    const labels = within(form).getByRole("combobox", { name: "Labels" }) as HTMLSelectElement;
    await user.selectOptions(labels, "ui");
    expect(within(chosen).getAllByRole("listitem")).toHaveLength(2);
    await user.click(within(form).getByRole("button", { name: "Remove Bug" }));
    expect(
      within(chosen)
        .getAllByRole("listitem")
        .map((item) => item.textContent),
    ).toEqual(["UI"]);

    // The file picker asks the system's dialog and lists the paths.
    const choose = within(form).getByRole("button", { name: "Attachments" });
    expect(choose.textContent).toBe("Choose Files…");
    await user.click(choose);
    expect(pickFiles).toHaveBeenCalledWith("Attachments", true, false);
    const files = await within(form).findByRole("list", { name: "Attachments: chosen" });
    expect(within(files).getAllByRole("listitem")).toHaveLength(2);

    await user.keyboard("{Control>}{Enter}{/Control}");
    await waitFor(() => expect(viewAction).toHaveBeenCalled());
    expect(viewAction.mock.calls[0]?.[0].form).toEqual({
      due: "2026-12-24",
      labels: ["ui"],
      files: ["/home/ada/notes.md", "/home/ada/todo.txt"],
    });
  });

  it("require a choice in required tag and file pickers", async () => {
    const { backend, user } = setup();
    const viewAction = vi.spyOn(backend, "viewAction");
    const fields = pickerForm(true);
    for (const field of fields.fields) if (field.type === "tagPicker") field.defaultValue = [];
    const view: MockView = {
      title: "New Issue",
      render: () => ({ type: "form", ...fields }),
      perform: () => ({ type: "keepOpen" }),
    };
    await act(() => backend.present(view, icon));
    await screen.findByRole("form", { name: "New Issue" });
    await user.keyboard("{Control>}{Enter}{/Control}");
    expect(viewAction).not.toHaveBeenCalled();
    expect(await screen.findByText("Labels is required")).toBeTruthy();
    expect(screen.getByText("Attachments is required")).toBeTruthy();
  });

  it("show a path's last part", () => {
    expect(baseName("/home/ada/notes.md")).toBe("notes.md");
    expect(baseName("C:\\Users\\ada\\Projects\\")).toBe("Projects");
  });
});

describe("views that open with search text", () => {
  it("show the text in the search field and search with it", async () => {
    const { backend } = setup();
    const search = vi.spyOn(backend, "viewSearch");
    const rows = ["invoice-2", "invoice-10", "notes"].map(row);
    const view: MockView = {
      title: "Search Files",
      // Search Files run as a fallback with the query "invoice".
      initialQuery: "invoice",
      render: (query) => ({
        type: "list",
        search: { placeholder: null, filtering: false, dropdown: null },
        sections: [
          {
            title: null,
            items: rows.filter((item) => item.id.includes(query)),
          },
        ],
        empty: null,
        showDetail: false,
        loading: false,
        selected: null,
        pagination: null,
      }),
      perform: () => ({ type: "keepOpen" }),
    };
    await act(() => backend.present(view, icon));
    const field = screen.getByRole("combobox") as HTMLInputElement;
    await waitFor(() => expect(field.value).toBe("invoice"));
    expect(options()).toHaveLength(2);
    // Rendered for the text already: no second search for it.
    expect(search).not.toHaveBeenCalledWith(expect.anything(), "invoice");
  });
});
