import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { forwardRef, useEffect, useImperativeHandle, useRef } from "react";
import { extensions, selectedLines, toggleTasksAt } from "./editor";

export interface NoteEditorHandle {
  /** Shows another note: new text with its own undo history, the cursor at the end. */
  load(text: string): void;
  /** Replaces the text without reporting it as an edit, keeping the cursor where it can. */
  setText(text: string): void;
  focus(): void;
  /** Toggles the tasks on the selected lines (⌘↵). */
  toggleTask(): void;
}

export interface NoteEditorProps {
  /** The text the editor starts with. */
  initialText: string;
  onChange(text: string): void;
  onSave(): void;
  /** Shown while the note is empty. */
  hint: string;
  className?: string | undefined;
}

/** The CodeMirror editor of a note window (see `editor.ts`). */
export const NoteEditor = forwardRef<NoteEditorHandle, NoteEditorProps>(function NoteEditor(
  { initialText, onChange, onSave, hint, className },
  ref,
) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const external = useRef(false);
  const callbacks = useRef({ onChange, onSave });
  callbacks.current = { onChange, onSave };

  const stateFor = useRef((doc: string) =>
    EditorState.create({
      doc,
      selection: { anchor: doc.length },
      extensions: extensions(
        {
          onChange: (text) => {
            if (!external.current) callbacks.current.onChange(text);
          },
          onSave: () => callbacks.current.onSave(),
        },
        hint,
      ),
    }),
  );

  // The editor is made once; later text arrives through `load` and `setText`.
  // biome-ignore lint/correctness/useExhaustiveDependencies: made once per mount.
  useEffect(() => {
    if (!host.current) return;
    const editor = new EditorView({ parent: host.current, state: stateFor.current(initialText) });
    view.current = editor;
    return () => {
      editor.destroy();
      view.current = null;
    };
  }, []);

  useImperativeHandle(ref, () => ({
    load(text: string) {
      view.current?.setState(stateFor.current(text));
    },
    setText(text: string) {
      const editor = view.current;
      if (!editor || editor.state.doc.toString() === text) return;
      const head = Math.min(editor.state.selection.main.head, text.length);
      external.current = true;
      try {
        editor.dispatch({
          changes: { from: 0, to: editor.state.doc.length, insert: text },
          selection: { anchor: head },
        });
      } finally {
        external.current = false;
      }
    },
    focus() {
      view.current?.focus();
    },
    toggleTask() {
      const editor = view.current;
      if (!editor) return;
      toggleTasksAt(editor, selectedLines(editor.state));
      editor.focus();
    },
  }));

  return <div ref={host} className={className} />;
});
