import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { afterEach, describe, expect, it } from "vitest";
import { endListOnEmptyItem, extensions } from "./editor";

let view: EditorView | null = null;

function show(doc: string): HTMLElement {
  const parent = document.createElement("div");
  document.body.append(parent);
  view = new EditorView({
    parent,
    state: EditorState.create({
      doc,
      extensions: extensions({ onChange: () => {}, onSave: () => {} }, ""),
    }),
  });
  return view.contentDOM;
}

afterEach(() => {
  view?.destroy();
  view = null;
  document.body.replaceChildren();
});

describe("note editor", () => {
  it("ends a list with a blank line on Enter in its empty last item", () => {
    show("- [ ] milk\n- [ ] ");
    const editor = view as EditorView;
    editor.dispatch({ selection: { anchor: editor.state.doc.length } });
    expect(endListOnEmptyItem(editor)).toBe(true);
    editor.dispatch(editor.state.replaceSelection("typing"));
    expect(editor.state.doc.toString()).toBe("- [ ] milk\n\ntyping");
  });

  it("leaves Enter to the list in other places", () => {
    show("- a\n- \n- c");
    const editor = view as EditorView;
    editor.dispatch({ selection: { anchor: editor.state.doc.line(2).to } });
    expect(endListOnEmptyItem(editor)).toBe(false);
    editor.destroy();
    show("- milk");
    const other = view as EditorView;
    other.dispatch({ selection: { anchor: other.state.doc.length } });
    expect(endListOnEmptyItem(other)).toBe(false);
  });

  it("shows a task's box in place of its bullet", () => {
    const content = show("- [ ] milk\n* [x] eggs");
    const lines = [...content.querySelectorAll(".cm-line")];
    expect(lines).toHaveLength(2);
    expect(lines.map((line) => line.querySelectorAll(".cm-taskBox").length)).toEqual([1, 1]);
    expect(lines.map((line) => line.textContent)).toEqual([" milk", " eggs"]);
  });

  it("keeps the number of a numbered task", () => {
    const content = show("1. [ ] first");
    const line = content.querySelector(".cm-line");
    expect(line?.querySelector(".cm-taskBox")).not.toBeNull();
    expect(line?.textContent).toBe("1.  first");
  });

  it("leaves plain list items alone", () => {
    const content = show("- milk");
    expect(content.querySelector(".cm-taskBox")).toBeNull();
    expect(content.querySelector(".cm-line")?.textContent).toBe("- milk");
  });
});
