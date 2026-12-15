import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { forwardRef, useImperativeHandle, useRef, useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockNotesBackend, SAMPLE_NOTES } from "../ipc/mockNotes";
import type { NoteEditorHandle, NoteEditorProps } from "./NoteEditor";
import { NotesApp, SAVE_DELAY_MS } from "./NotesApp";

// CodeMirror measures layout that jsdom does not have; a text area stands in for it.
vi.mock("./NoteEditor", () => ({
  NoteEditor: forwardRef<NoteEditorHandle, NoteEditorProps>(function FakeEditor(
    { initialText, onChange, onSave },
    ref,
  ) {
    const [value, setValue] = useState(initialText);
    const area = useRef<HTMLTextAreaElement>(null);
    useImperativeHandle(ref, () => ({
      load: setValue,
      setText: setValue,
      focus: () => area.current?.focus(),
      toggleTask: () => {},
    }));
    return (
      <textarea
        ref={area}
        aria-label="Note text"
        value={value}
        onChange={(event) => {
          setValue(event.target.value);
          onChange(event.target.value);
        }}
        onKeyDown={(event) => {
          if (event.key === "s" && event.ctrlKey) {
            event.preventDefault();
            onSave();
          }
        }}
      />
    );
  }),
}));

afterEach(cleanup);

function setup(options: Parameters<typeof createMockNotesBackend>[0] = {}) {
  const backend = createMockNotesBackend({ notes: SAMPLE_NOTES, ...options });
  const user = userEvent.setup();
  render(<NotesApp backend={backend} platform="linux" />);
  return { backend, user };
}

const heading = () => screen.getByRole("heading", { level: 1 });
const noteText = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Note text" });

describe("note window", () => {
  it("opens the pinned note first and lists the rest", async () => {
    const { backend } = setup();
    await waitFor(() => expect(heading().textContent).toContain("Launch checklist"));
    const list = screen.getByRole("listbox", { name: "Notes" });
    expect(
      within(list)
        .getAllByRole("option")
        .map((row) => row.textContent),
    ).toEqual([
      expect.stringContaining("Launch checklist"),
      expect.stringContaining("Sunday, December 13, 2026"),
      expect.stringContaining("Reading list"),
      expect.stringContaining("Ideas"),
    ]);
    expect(screen.getByRole("contentinfo").textContent).toContain("2/4");
    expect(backend.showing.last).toBe("Launch checklist.md");
  });

  it("opens the note the app asked for", async () => {
    setup({ target: "Ideas.md" });
    await waitFor(() => expect(heading().textContent).toContain("Ideas"));
  });

  it("saves typing after a pause and on Ctrl+S", async () => {
    const { backend, user } = setup({ target: "Ideas.md" });
    await waitFor(() => expect(heading().textContent).toContain("Ideas"));
    await user.type(noteText(), "\nMore.");
    expect(screen.getByRole("status").textContent).toBe("Edited");
    await user.keyboard("{Control>}s{/Control}");
    await waitFor(() => expect(backend.notes.get("Ideas.md")?.text).toMatch(/More\.$/));
    expect(screen.getByRole("status").textContent).toBe("Saved");
  });

  it("finds notes by their text and creates one from the search field", async () => {
    const { backend, user } = setup();
    await waitFor(() => expect(heading().textContent).toContain("Launch checklist"));
    const search = screen.getByRole("searchbox", { name: "Find or create a note" });
    await user.type(search, "pragmatic");
    const list = screen.getByRole("listbox", { name: "Notes" });
    await waitFor(() => expect(within(list).getAllByRole("option")).toHaveLength(1));
    expect(within(list).getByRole("option").textContent).toContain("Reading list");
    await user.keyboard("{Enter}");
    await waitFor(() => expect(heading().textContent).toContain("Reading list"));

    await user.type(search, "Groceries");
    await screen.findByText("↵ creates “Groceries”");
    await user.keyboard("{Enter}");
    await waitFor(() => expect(heading().textContent).toContain("Groceries"));
    expect([...backend.notes.keys()]).toContain("Groceries.md");
  });

  it("pins, copies and moves the note to the trash from the menu", async () => {
    const { backend, user } = setup({ target: "Ideas.md" });
    await waitFor(() => expect(heading().textContent).toContain("Ideas"));
    await user.click(screen.getByRole("button", { name: "Pin Note" }));
    await waitFor(() => expect(backend.notes.get("Ideas.md")?.pinned).toBe(true));
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Unpin Note" }).getAttribute("aria-pressed")).toBe(
        "true",
      ),
    );

    await user.click(screen.getByRole("button", { name: "More" }));
    await user.click(screen.getByRole("menuitem", { name: /Copy as HTML/ }));
    expect(backend.copied).toEqual([{ text: backend.notes.get("Ideas.md")?.text, format: "html" }]);

    await user.click(screen.getByRole("button", { name: "More" }));
    await user.click(screen.getByRole("menuitem", { name: /Move to Trash/ }));
    const confirm = screen.getByRole("alertdialog", { name: "Move to Trash" });
    await user.click(within(confirm).getByRole("button", { name: "Move to Trash" }));
    await waitFor(() => expect(backend.notes.has("Ideas.md")).toBe(false));
    await waitFor(() => expect(heading().textContent).not.toContain("Ideas"));
  });

  it("follows edits made on disk, and asks when there is unsaved typing", async () => {
    const { backend, user } = setup({ target: "Ideas.md" });
    await waitFor(() => expect(heading().textContent).toContain("Ideas"));
    act(() => backend.editOnDisk("Ideas.md", "# Ideas\n\nChanged elsewhere.\n"));
    await waitFor(() => expect(noteText().value).toContain("Changed elsewhere."));

    await user.type(noteText(), "Mine");
    act(() => backend.editOnDisk("Ideas.md", "# Ideas\n\nChanged again.\n"));
    const banner = await screen.findByRole("alert");
    expect(banner.textContent).toContain("changed on disk");
    await user.click(within(banner).getByRole("button", { name: "Use Disk Version" }));
    expect(noteText().value).toBe("# Ideas\n\nChanged again.\n");
  });

  it("writes nothing while it asks which version to keep", async () => {
    const { backend, user } = setup({ target: "Ideas.md" });
    await waitFor(() => expect(heading().textContent).toContain("Ideas"));
    await user.type(noteText(), "Mine");
    act(() => backend.editOnDisk("Ideas.md", "# Ideas\n\nTheirs.\n"));
    const banner = await screen.findByRole("alert");
    // More typing and the save shortcut leave the other program's version on disk.
    await user.type(noteText(), " and more");
    await user.keyboard("{Control>}s{/Control}");
    await new Promise((done) => setTimeout(done, SAVE_DELAY_MS + 100));
    expect(backend.notes.get("Ideas.md")?.text).toBe("# Ideas\n\nTheirs.\n");
    expect(screen.getByText("Not saved until you choose a version")).toBeTruthy();

    await user.click(within(banner).getByRole("button", { name: "Keep Mine" }));
    await waitFor(() => expect(backend.notes.get("Ideas.md")?.text).toContain("Mine and more"));
    await waitFor(() => expect(screen.getByText("Saved")).toBeTruthy());
  });

  it("names a new note after its title without calling it deleted", async () => {
    const { backend, user } = setup({ target: "Ideas.md" });
    await waitFor(() => expect(heading().textContent).toContain("Ideas"));
    await user.keyboard("{Control>}n{/Control}");
    await waitFor(() => expect(heading().textContent).toContain("Untitled"));
    await user.click(noteText());
    await user.type(noteText(), "Groceries");
    await user.keyboard("{Control>}s{/Control}");
    await waitFor(() => expect([...backend.notes.keys()]).toContain("Groceries.md"));
    expect(backend.notes.has("Untitled.md")).toBe(false);
    expect(screen.queryByRole("alert")).toBeNull();
    expect(heading().textContent).toContain("Groceries");
  });

  it("opens today's note with Ctrl+Shift+D", async () => {
    const { backend, user } = setup({ target: "Ideas.md" });
    await waitFor(() => expect(heading().textContent).toContain("Ideas"));
    await user.keyboard("{Control>}{Shift>}d{/Shift}{/Control}");
    await waitFor(() => expect(backend.showing.last).toMatch(/^Daily\/\d{4}-\d{2}-\d{2}\.md$/));
  });
});
