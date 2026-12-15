/**
 * The note editor: CodeMirror 6 with Markdown that formats as you type. Headings grow,
 * emphasis and code look the part, the marks stay visible but quiet, and task boxes are real
 * checkboxes in place of the bullet (click, or ⌘↵ on the line) with done tasks struck
 * through. Lists continue on
 * ↵. Everything uses the theme's custom properties, so the editor follows light, dark and
 * custom themes.
 */

import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { markdown, markdownKeymap, markdownLanguage } from "@codemirror/lang-markdown";
import { HighlightStyle, syntaxHighlighting, syntaxTree } from "@codemirror/language";
import { highlightSelectionMatches, search, searchKeymap } from "@codemirror/search";
import { EditorSelection, EditorState, type Extension, RangeSetBuilder } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  drawSelection,
  EditorView,
  keymap,
  placeholder,
  ViewPlugin,
  type ViewUpdate,
  WidgetType,
} from "@codemirror/view";
import { tags } from "@lezer/highlight";
import { toggleTask, toggleTaskList } from "./markdown";

/** What the editor tells its window. */
export interface EditorCallbacks {
  /** The text changed by the user. */
  onChange(text: string): void;
  /** ⌘S: save now. */
  onSave(): void;
}

const highlight = HighlightStyle.define([
  { tag: tags.heading1, fontWeight: "650" },
  { tag: tags.heading2, fontWeight: "650" },
  { tag: [tags.heading3, tags.heading4, tags.heading5, tags.heading6], fontWeight: "600" },
  { tag: tags.strong, fontWeight: "650" },
  { tag: tags.emphasis, fontStyle: "italic" },
  { tag: tags.strikethrough, textDecoration: "line-through" },
  { tag: tags.link, color: "var(--g-accent-strong)" },
  { tag: tags.url, color: "var(--g-text-tertiary)" },
  { tag: tags.monospace, fontFamily: "var(--g-font-mono)", fontSize: "0.92em" },
  { tag: tags.quote, color: "var(--g-text-secondary)", fontStyle: "italic" },
  { tag: tags.processingInstruction, color: "var(--g-text-tertiary)" },
  { tag: [tags.meta, tags.contentSeparator], color: "var(--g-text-tertiary)" },
]);

const theme = EditorView.theme({
  "&": {
    height: "100%",
    color: "var(--g-text-primary)",
    backgroundColor: "transparent",
    fontSize: "var(--g-text-md)",
  },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": {
    fontFamily: "var(--g-font-sans)",
    lineHeight: "1.6",
    padding: "var(--g-space-3) 0 var(--g-space-8)",
  },
  ".cm-content": { padding: "0 var(--g-space-5)", caretColor: "var(--g-accent-strong)" },
  ".cm-line": { padding: "0" },
  ".cm-cursor": { borderLeftColor: "var(--g-accent-strong)", borderLeftWidth: "2px" },
  "&.cm-focused .cm-selectionBackground, .cm-selectionBackground, ::selection": {
    backgroundColor: "var(--g-accent-soft) !important",
  },
  ".cm-placeholder": { color: "var(--g-text-placeholder)" },
  ".cm-h1": { fontSize: "1.6em", lineHeight: "1.35", paddingTop: "0.2em" },
  ".cm-h2": { fontSize: "1.35em", lineHeight: "1.4", paddingTop: "0.15em" },
  ".cm-h3": { fontSize: "1.15em" },
  ".cm-taskDone": { color: "var(--g-text-tertiary)", textDecoration: "line-through" },
  ".cm-taskBox": {
    width: "15px",
    height: "15px",
    margin: "0 6px 0 0",
    verticalAlign: "-2px",
    accentColor: "var(--g-accent)",
    cursor: "pointer",
  },
  ".cm-codeLine": {
    padding: "0 var(--g-space-2) !important",
    fontFamily: "var(--g-font-mono)",
    fontSize: "0.9em",
    backgroundColor: "var(--g-surface)",
  },
  ".cm-searchMatch": { backgroundColor: "var(--g-tag-yellow, rgb(250 204 21 / 0.25))" },
  ".cm-panels": {
    backgroundColor: "var(--g-surface-raised)",
    color: "var(--g-text-primary)",
    borderColor: "var(--g-separator) !important",
  },
  ".cm-panel input, .cm-panel button": { font: "inherit", fontSize: "var(--g-text-sm)" },
});

/** A task's box: a checkbox that ticks the task when clicked. */
class TaskBox extends WidgetType {
  constructor(
    readonly done: boolean,
    readonly at: number,
  ) {
    super();
  }

  override eq(other: TaskBox): boolean {
    return other.done === this.done && other.at === this.at;
  }

  toDOM(view: EditorView): HTMLElement {
    const box = document.createElement("input");
    box.type = "checkbox";
    box.className = "cm-taskBox";
    box.checked = this.done;
    box.setAttribute("aria-label", this.done ? "Done task" : "Open task");
    box.addEventListener("mousedown", (event) => event.preventDefault());
    box.addEventListener("click", (event) => {
      event.preventDefault();
      toggleTasksAt(view, [view.state.doc.lineAt(this.at).number]);
    });
    return box;
  }

  override ignoreEvent(): boolean {
    return false;
  }
}

/** Headings, code blocks and task lines, decorated from the syntax tree. */
function decorate(view: EditorView): DecorationSet {
  const builder = new RangeSetBuilder<Decoration>();
  const doc = view.state.doc;
  const marks: { from: number; to: number; deco: Decoration }[] = [];
  for (const { from, to } of view.visibleRanges) {
    syntaxTree(view.state).iterate({
      from,
      to,
      enter(node) {
        const heading = /^ATXHeading([1-6])$/.exec(node.name);
        if (heading) {
          const line = doc.lineAt(node.from);
          marks.push({
            from: line.from,
            to: line.from,
            deco: Decoration.line({ class: `cm-h${heading[1]}` }),
          });
        } else if (node.name === "FencedCode" || node.name === "CodeBlock") {
          for (let at = node.from; at <= node.to; ) {
            const line = doc.lineAt(at);
            marks.push({
              from: line.from,
              to: line.from,
              deco: Decoration.line({ class: "cm-codeLine" }),
            });
            at = line.to + 1;
          }
          return false;
        } else if (node.name === "TaskMarker") {
          const done = /x/i.test(doc.sliceString(node.from, node.to));
          const line = doc.lineAt(node.from);
          // The box takes the place of a bullet (`- [ ]`); a number stays (`1. [ ]`).
          const listMark = node.node.parent?.parent?.firstChild;
          const bullet =
            listMark?.name === "ListMark" &&
            /^[-*+]$/.test(doc.sliceString(listMark.from, listMark.to));
          marks.push({
            from: bullet && listMark ? listMark.from : node.from,
            to: node.to,
            deco: Decoration.replace({ widget: new TaskBox(done, node.from) }),
          });
          // A done task's text is struck through; its box is not.
          if (done && line.to > node.to + 1) {
            marks.push({
              from: node.to + 1,
              to: line.to,
              deco: Decoration.mark({ class: "cm-taskDone" }),
            });
          }
        }
        return undefined;
      },
    });
  }
  marks.sort((a, b) => a.from - b.from || a.to - b.to);
  let last = -1;
  let lastLine = -1;
  for (const mark of marks) {
    // Line decorations once per line; ranges in order.
    if (mark.from === mark.to) {
      if (mark.from === lastLine) continue;
      lastLine = mark.from;
    } else if (mark.from < last) {
      continue;
    }
    builder.add(mark.from, mark.to, mark.deco);
    if (mark.to > mark.from) last = mark.to;
  }
  return builder.finish();
}

const livePreview = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;
    constructor(view: EditorView) {
      this.decorations = decorate(view);
    }
    update(update: ViewUpdate) {
      if (
        update.docChanged ||
        update.viewportChanged ||
        syntaxTree(update.startState) !== syntaxTree(update.state)
      ) {
        this.decorations = decorate(update.view);
      }
    }
  },
  { decorations: (plugin) => plugin.decorations },
);

/** The numbers of the lines the selection touches. */
export function selectedLines(state: EditorState): number[] {
  const lines = new Set<number>();
  for (const range of state.selection.ranges) {
    const first = state.doc.lineAt(range.from).number;
    const last = state.doc.lineAt(range.to).number;
    for (let line = first; line <= last; line++) lines.add(line);
  }
  return [...lines];
}

/** Ticks or unticks the tasks on `lines`; lines without a task become tasks. */
export function toggleTasksAt(view: EditorView, lines: number[]): boolean {
  const changes = lines.map((number) => {
    const line = view.state.doc.line(number);
    const next = toggleTask(line.text) ?? toggleTaskList(line.text);
    return { from: line.from, to: line.to, insert: next };
  });
  view.dispatch({ changes, userEvent: "input.task" });
  return true;
}

/** Wraps each selection in `mark` (`**`), or unwraps it when it is wrapped already. */
function wrap(mark: string) {
  return (view: EditorView): boolean => {
    const { state } = view;
    view.dispatch(
      state.changeByRange((range) => {
        const before = state.sliceDoc(range.from - mark.length, range.from);
        const after = state.sliceDoc(range.to, range.to + mark.length);
        if (before === mark && after === mark) {
          return {
            changes: [
              { from: range.from - mark.length, to: range.from },
              { from: range.to, to: range.to + mark.length },
            ],
            range: EditorSelection.range(range.from - mark.length, range.to - mark.length),
          };
        }
        return {
          changes: [
            { from: range.from, insert: mark },
            { from: range.to, insert: mark },
          ],
          range: EditorSelection.range(range.from + mark.length, range.to + mark.length),
        };
      }),
      { userEvent: "input.format" },
    );
    return true;
  };
}

/** Turns the selection into a link and selects where the address goes. */
function link(view: EditorView): boolean {
  const { state } = view;
  view.dispatch(
    state.changeByRange((range) => {
      const text = state.sliceDoc(range.from, range.to);
      const insert = `[${text}](url)`;
      const urlAt = range.from + text.length + 3;
      return {
        changes: { from: range.from, to: range.to, insert },
        range: text
          ? EditorSelection.range(urlAt, urlAt + 3)
          : EditorSelection.cursor(range.from + 1),
      };
    }),
    { userEvent: "input.format" },
  );
  return true;
}

/** A list item (task or not) with nothing after its marker. */
const EMPTY_ITEM = /^([-*+]|\d+[.)])\s+(\[[ xX]\]\s*)?$/;
/** Any list item, for the lines around one. */
const LIST_ITEM = /^\s*([-*+]|\d+[.)])\s/;

/**
 * Enter in an empty item at the end of a top-level list ends the list: the item goes and a
 * blank line is left, so what is typed next is a paragraph of its own and not a lazy
 * continuation of the item above (which Markdown would show inside the list).
 */
export function endListOnEmptyItem(view: EditorView): boolean {
  const { state } = view;
  const { main } = state.selection;
  if (!main.empty || state.selection.ranges.length > 1) return false;
  const line = state.doc.lineAt(main.head);
  if (main.head !== line.to || !EMPTY_ITEM.test(line.text)) return false;
  const before = line.number > 1 ? state.doc.line(line.number - 1).text : "";
  const after = line.number < state.doc.lines ? state.doc.line(line.number + 1).text : "";
  if (!LIST_ITEM.test(before) || LIST_ITEM.test(after)) return false;
  view.dispatch({
    changes: { from: line.from, to: line.to, insert: "\n" },
    selection: { anchor: line.from + 1 },
    scrollIntoView: true,
    userEvent: "input",
  });
  return true;
}

/** The editor's extensions. */
export function extensions(callbacks: EditorCallbacks, hint: string): Extension[] {
  return [
    history(),
    drawSelection(),
    EditorView.lineWrapping,
    EditorState.allowMultipleSelections.of(true),
    markdown({ base: markdownLanguage, addKeymap: false }),
    syntaxHighlighting(highlight),
    livePreview,
    search({ top: true }),
    highlightSelectionMatches(),
    placeholder(hint),
    EditorView.contentAttributes.of({ "aria-label": "Note", spellcheck: "true" }),
    keymap.of([
      { key: "Mod-Enter", run: (view) => toggleTasksAt(view, selectedLines(view.state)) },
      { key: "Mod-b", run: wrap("**") },
      { key: "Mod-i", run: wrap("*") },
      { key: "Mod-Shift-x", run: wrap("~~") },
      { key: "Mod-Shift-c", run: wrap("`") },
      { key: "Mod-k", run: link },
      { key: "Enter", run: endListOnEmptyItem },
      {
        key: "Mod-s",
        run: () => {
          callbacks.onSave();
          return true;
        },
      },
      ...markdownKeymap,
      ...searchKeymap,
      ...historyKeymap,
      indentWithTab,
      ...defaultKeymap,
    ]),
    EditorView.updateListener.of((update) => {
      if (update.docChanged) callbacks.onChange(update.state.doc.toString());
    }),
    theme,
  ];
}
