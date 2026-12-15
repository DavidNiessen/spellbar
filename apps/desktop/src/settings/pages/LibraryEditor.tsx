import { Glyph, Tag } from "@spellbar/ui";
import { ArrowLeft, Plus } from "lucide-react";
import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { errorMessage } from "../../ipc/backend";
import { useSettings } from "../context";
import {
  Banner,
  Button,
  ConfirmDialog,
  Path,
  rowAnchor,
  Section,
  Segmented,
  Select,
} from "../controls";
import type {
  LibrarySave,
  QuicklinkEntry,
  QuicklinksDocument,
  SnippetEntry,
  SnippetsDocument,
} from "../types";
import styles from "./LibraryEditor.module.css";
import listStyles from "./WorkflowsPage.module.css";

/** One field of the form. */
interface FieldSpec {
  key: string;
  label: string;
  placeholder?: string;
  /** Shown under the field; `"help"` shows the file's placeholder help. */
  hint?: string;
  multiline?: boolean;
  mono?: boolean;
  /** Choices instead of free text. */
  options?: readonly { value: string; label: string }[];
}

/** A row of the list. */
interface Row {
  id: string;
  name: string;
  /** What the row says under the name. */
  detail: string;
  /** A short label at the end of the row, such as the keyword. */
  tag: string;
  /** An emoji to show instead of the default icon. */
  icon: string;
  /** What went wrong reading it. */
  problem: string | null;
  /** Everything search looks at. */
  search: string;
  values: Record<string, string>;
}

/** The file, as the editor needs it. */
interface Library {
  path: string;
  source: string;
  problems: string[];
  help: string;
  rows: Row[];
}

interface Kind {
  /** "Snippet" */
  noun: string;
  /** "Snippets" */
  plural: string;
  /** "snippets.toml" */
  file: string;
  glyph: string;
  intro: string;
  /** Anchor of the list for the search catalog. */
  anchor: string;
  empty: Record<string, string>;
  fields: readonly FieldSpec[];
  load(): Promise<Library>;
  save(id: string | null, values: Record<string, string>): Promise<LibrarySave>;
  remove(id: string): Promise<void>;
  saveSource(source: string): Promise<LibrarySave>;
}

/** The first line of `text`, shortened. */
function firstLine(text: string): string {
  const line = text.split("\n").find((part) => part.trim()) ?? "";
  return line.length > 80 ? `${line.slice(0, 79)}…` : line;
}

/** Settings › Snippets (SNIP-1): the snippets of snippets.toml, with a form and the file. */
export function SnippetsPage() {
  const { backend } = useSettings();
  const kind = useMemo<Kind>(
    () => ({
      noun: "Snippet",
      plural: "Snippets",
      file: "snippets.toml",
      glyph: "text",
      anchor: "snippets-list",
      intro:
        "A snippet is text you insert from the bar or by typing its keyword in any app. Placeholders fill in the date, the clipboard or values you are asked for. Your snippets are kept in snippets.toml; this editor, the bar's Create Snippet and your text editor change the same file.",
      empty: { name: "", keyword: "", text: "" },
      fields: [
        { key: "name", label: "Name", placeholder: "Signature" },
        {
          key: "keyword",
          label: "Keyword",
          placeholder: ";sig",
          hint: "Type it in any app to insert the snippet. Leave empty for none.",
          mono: true,
        },
        {
          key: "text",
          label: "Snippet",
          placeholder: 'Best regards,\n{argument name="Name"}',
          hint: "help",
          multiline: true,
          mono: true,
        },
      ],
      load: () =>
        backend.snippetsDocument().then((document: SnippetsDocument) => ({
          path: document.path,
          source: document.source,
          problems: document.problems,
          help: document.help,
          rows: document.snippets.map((snippet: SnippetEntry) => ({
            id: snippet.id,
            name: snippet.name,
            detail: firstLine(snippet.text),
            tag: snippet.keyword,
            icon: "",
            problem: snippet.problem,
            search: `${snippet.name}\n${snippet.keyword}\n${snippet.text}`.toLowerCase(),
            values: { name: snippet.name, keyword: snippet.keyword, text: snippet.text },
          })),
        })),
      save: (id, values) =>
        backend.saveSnippet(id, {
          name: values.name ?? "",
          keyword: values.keyword ?? "",
          text: values.text ?? "",
        }),
      remove: (id) => backend.deleteSnippet(id),
      saveSource: (source) => backend.saveSnippetsSource(source),
    }),
    [backend],
  );
  return <LibraryEditor kind={kind} />;
}

/** Settings › Quicklinks (LINK-1): the quicklinks of quicklinks.toml, with a form and the file. */
export function QuicklinksPage() {
  const { backend } = useSettings();
  const [apps, setApps] = useState<readonly { value: string; label: string }[]>([]);
  const kind = useMemo<Kind>(
    () => ({
      noun: "Quicklink",
      plural: "Quicklinks",
      file: "quicklinks.toml",
      glyph: "globe",
      anchor: "quicklinks-list",
      intro:
        "A quicklink opens a website, a file or an app link from the bar, with the values you type filled in. Your quicklinks are kept in quicklinks.toml; this editor, the bar's Create Quicklink and Browse Quicklink Presets, and your text editor change the same file.",
      empty: { name: "", link: "", openWith: "", icon: "" },
      fields: [
        { key: "name", label: "Name", placeholder: "Search Crates" },
        {
          key: "link",
          label: "Link",
          placeholder: 'https://crates.io/search?q={argument name="Crate"}',
          hint: "help",
          mono: true,
        },
        {
          key: "openWith",
          label: "Open With",
          options: [{ value: "", label: "Default application" }, ...apps],
        },
        {
          key: "icon",
          label: "Icon",
          placeholder: "📦",
          hint: "An emoji. Leave empty to use the app's or the link's icon.",
        },
      ],
      load: () =>
        backend.quicklinksDocument().then((document: QuicklinksDocument) => {
          setApps((current) =>
            current.length === document.apps.length
              ? current
              : document.apps.map((app) => ({ value: app.value, label: app.name })),
          );
          const appName = (value: string) =>
            document.apps.find((app) => app.value === value)?.name ?? value;
          return {
            path: document.path,
            source: document.source,
            problems: document.problems,
            help: document.help,
            rows: document.quicklinks.map((quicklink: QuicklinkEntry) => ({
              id: quicklink.id,
              name: quicklink.name,
              detail: quicklink.link,
              tag: quicklink.openWith ? appName(quicklink.openWith) : "",
              icon: quicklink.icon,
              problem: null,
              search: `${quicklink.name}\n${quicklink.link}`.toLowerCase(),
              values: {
                name: quicklink.name,
                link: quicklink.link,
                openWith: quicklink.openWith,
                icon: quicklink.icon,
              },
            })),
          };
        }),
      save: (id, values) =>
        backend.saveQuicklink(id, {
          name: values.name ?? "",
          link: values.link ?? "",
          openWith: values.openWith ?? "",
          icon: values.icon ?? "",
        }),
      remove: (id) => backend.deleteQuicklink(id),
      saveSource: (source) => backend.saveQuicklinksSource(source),
    }),
    [backend, apps],
  );
  return <LibraryEditor kind={kind} />;
}

type Editing = { id: string | null; values: Record<string, string> } | null;
type Mode = "list" | "file";

function LibraryEditor({ kind }: { kind: Kind }) {
  const { backend } = useSettings();
  const [library, setLibrary] = useState<Library | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [editing, setEditing] = useState<Editing>(null);
  const [mode, setMode] = useState<Mode>("list");
  const [query, setQuery] = useState("");
  const [notice, setNotice] = useState<string | null>(null);
  const { load: loadKind } = kind;

  const load = useCallback(() => {
    loadKind()
      .then((next) => {
        setLibrary(next);
        setFailure(null);
      })
      .catch((error: unknown) => setFailure(errorMessage(error)));
  }, [loadKind]);

  useEffect(() => {
    load();
    return backend.onCommandsChanged(load);
  }, [backend, load]);

  if (editing) {
    return (
      <EntryForm
        kind={kind}
        help={library?.help ?? ""}
        editing={editing}
        onClose={(message) => {
          setEditing(null);
          setNotice(message);
          load();
        }}
      />
    );
  }

  const needle = query.trim().toLowerCase();
  const rows = library?.rows.filter((row) => !needle || row.search.includes(needle)) ?? [];

  return (
    <>
      <p className={listStyles.intro}>{kind.intro}</p>
      <div className={styles.toolbar}>
        <Segmented
          label="Show"
          value={mode}
          options={[
            { value: "list", label: kind.plural },
            { value: "file", label: "File" },
          ]}
          onChange={(next) => {
            setNotice(null);
            setMode(next);
          }}
        />
        {mode === "list" && (
          <input
            type="search"
            className={styles.search}
            aria-label={`Search ${kind.plural.toLowerCase()}`}
            placeholder={`Search ${kind.plural.toLowerCase()}`}
            value={query}
            onChange={(event) => setQuery(event.target.value)}
          />
        )}
        {mode === "list" && (
          <Button variant="primary" onClick={() => setEditing({ id: null, values: kind.empty })}>
            <Plus size={14} aria-hidden="true" /> New {kind.noun}
          </Button>
        )}
      </div>
      {failure && <Banner tone="danger">{failure}</Banner>}
      {notice && <Banner tone="info">{notice}</Banner>}
      {library && library.problems.length > 0 && (
        <Banner tone="warning">
          {library.problems.map((problem) => (
            <p key={problem} className={styles.problem}>
              {problem}
            </p>
          ))}
        </Banner>
      )}
      {mode === "file" && library ? (
        <SourceView
          key={library.source}
          kind={kind}
          library={library}
          onSaved={() => {
            setNotice(`Saved ${kind.file}`);
            load();
          }}
        />
      ) : (
        <div id={rowAnchor(kind.anchor)}>
          <Section title={kind.plural}>
            {library === null ? (
              <p className={listStyles.empty}>Loading…</p>
            ) : library.rows.length === 0 ? (
              <p className={listStyles.empty}>No {kind.plural.toLowerCase()} yet.</p>
            ) : rows.length === 0 ? (
              <p className={listStyles.empty}>
                No {kind.plural.toLowerCase()} match “{query.trim()}”.
              </p>
            ) : (
              <ul className={listStyles.list} aria-label={kind.plural}>
                {rows.map((row) => (
                  <li key={row.id} className={listStyles.listRow}>
                    <button
                      type="button"
                      className={listStyles.listOpen}
                      aria-label={`Edit ${row.name}`}
                      onClick={() => setEditing({ id: row.id, values: row.values })}
                    >
                      <span className={listStyles.listIcon}>
                        {row.icon ? (
                          <span className={listStyles.emoji} aria-hidden="true">
                            {row.icon}
                          </span>
                        ) : (
                          <Glyph name={kind.glyph} size={18} />
                        )}
                      </span>
                      <span className={listStyles.listText}>
                        <span className={listStyles.listName}>{row.name}</span>
                        <span className={listStyles.listDetail}>{row.detail}</span>
                      </span>
                      <span className={listStyles.listTags}>
                        {row.problem && <Tag color="yellow">Problem</Tag>}
                        {row.tag && <code className={styles.tag}>{row.tag}</code>}
                      </span>
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </Section>
        </div>
      )}
      <div className={listStyles.buttonRow}>
        <Button
          variant="quiet"
          onClick={() =>
            void backend
              .openConfigFile(kind.noun === "Snippet" ? "snippets" : "quicklinks", "reveal")
              .catch((error: unknown) => setFailure(errorMessage(error)))
          }
        >
          Reveal File
        </Button>
        {library && <Path path={library.path} />}
      </div>
    </>
  );
}

function SourceView({ kind, library, onSaved }: { kind: Kind; library: Library; onSaved(): void }) {
  const [source, setSource] = useState(library.source);
  const [problem, setProblem] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const problemId = useId();
  const dirty = source !== library.source;

  const save = async () => {
    setSaving(true);
    try {
      const outcome = await kind.saveSource(source);
      if (outcome.kind === "invalid") setProblem(outcome.message);
      else {
        setProblem(null);
        onSaved();
      }
    } catch (error) {
      setProblem(errorMessage(error));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Section
      title="File"
      description={
        <>{kind.file} as it is saved, comments and all. It is saved only when it can be read.</>
      }
    >
      <div className={listStyles.sourceBox}>
        <textarea
          className={listStyles.source}
          aria-label={`${kind.file} file`}
          aria-invalid={problem ? true : undefined}
          aria-describedby={problem ? problemId : undefined}
          value={source}
          spellCheck={false}
          onChange={(event) => setSource(event.target.value)}
        />
        {problem && (
          <p id={problemId} className={styles.fieldProblem} role="alert">
            {problem}
          </p>
        )}
        <div className={styles.formButtons}>
          <Button
            variant="quiet"
            disabled={!dirty || saving}
            onClick={() => {
              setSource(library.source);
              setProblem(null);
            }}
          >
            Undo Changes
          </Button>
          <Button variant="primary" disabled={!dirty || saving} onClick={() => void save()}>
            {saving ? "Saving…" : "Save"}
          </Button>
        </div>
      </div>
    </Section>
  );
}

function EntryForm({
  kind,
  help,
  editing,
  onClose,
}: {
  kind: Kind;
  help: string;
  editing: { id: string | null; values: Record<string, string> };
  onClose(notice: string | null): void;
}) {
  const [values, setValues] = useState(editing.values);
  const [problems, setProblems] = useState<Record<string, string>>({});
  const [general, setGeneral] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const baseId = useId();
  const firstField = useRef<HTMLInputElement | null>(null);
  const creating = editing.id === null;
  const name = values.name?.trim() || editing.values.name || kind.noun;

  useEffect(() => {
    firstField.current?.focus();
  }, []);

  const save = async () => {
    setSaving(true);
    try {
      const outcome = await kind.save(editing.id, values);
      if (outcome.kind === "saved") {
        onClose(creating ? `Created “${values.name?.trim()}”` : null);
        return;
      }
      if (outcome.field && kind.fields.some((field) => field.key === outcome.field)) {
        setProblems({ [outcome.field]: outcome.message });
        setGeneral(null);
        document.getElementById(`${baseId}-${outcome.field}`)?.focus();
      } else {
        setProblems({});
        setGeneral(outcome.message);
      }
    } catch (error) {
      setGeneral(errorMessage(error));
    } finally {
      setSaving(false);
    }
  };

  const missing = !values.name?.trim();

  return (
    <div className={listStyles.editor}>
      <div className={listStyles.header}>
        <Button variant="quiet" onClick={() => onClose(null)} aria-label={`All ${kind.plural}`}>
          <ArrowLeft size={14} aria-hidden="true" /> {kind.plural}
        </Button>
        <h2 className={listStyles.title}>
          <Glyph name={kind.glyph} size={20} />
          <span>{creating ? `New ${kind.noun}` : name}</span>
        </h2>
      </div>
      {general && <Banner tone="danger">{general}</Banner>}
      <form
        onSubmit={(event) => {
          event.preventDefault();
          void save();
        }}
      >
        <Section title={creating ? `New ${kind.noun}` : `Edit ${kind.noun}`}>
          <div className={listStyles.grid}>
            {kind.fields.map((field, index) => {
              const id = `${baseId}-${field.key}`;
              const hint = field.hint === "help" ? help : field.hint;
              const hintId = hint ? `${id}-hint` : null;
              const problem = problems[field.key];
              const problemId = problem ? `${id}-problem` : null;
              const describedBy = [problemId, hintId].filter(Boolean).join(" ") || undefined;
              const change = (value: string) => {
                setValues((current) => ({ ...current, [field.key]: value }));
                if (problem)
                  setProblems((current) => {
                    const { [field.key]: _gone, ...rest } = current;
                    return rest;
                  });
              };
              return (
                <div
                  key={field.key}
                  className={listStyles.field}
                  data-wide={field.multiline || field.key === "link" || undefined}
                >
                  <label htmlFor={id} className={listStyles.fieldLabel}>
                    {field.label}
                  </label>
                  {field.options ? (
                    <Select
                      id={id}
                      value={values[field.key] ?? ""}
                      options={field.options}
                      describedBy={describedBy}
                      onChange={change}
                    />
                  ) : field.multiline ? (
                    <textarea
                      id={id}
                      className={listStyles.input}
                      data-mono={field.mono || undefined}
                      rows={8}
                      value={values[field.key] ?? ""}
                      placeholder={field.placeholder}
                      spellCheck={false}
                      aria-invalid={problem ? true : undefined}
                      aria-describedby={describedBy}
                      onChange={(event) => change(event.target.value)}
                      onKeyDown={(event) => {
                        // Enter makes a new line here; ⌘↵ or Ctrl+↵ saves, as in the bar.
                        if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
                          event.preventDefault();
                          void save();
                        }
                      }}
                    />
                  ) : (
                    <input
                      id={id}
                      ref={index === 0 ? firstField : undefined}
                      className={listStyles.input}
                      data-mono={field.mono || undefined}
                      value={values[field.key] ?? ""}
                      placeholder={field.placeholder}
                      spellCheck={false}
                      autoComplete="off"
                      aria-invalid={problem ? true : undefined}
                      aria-describedby={describedBy}
                      onChange={(event) => change(event.target.value)}
                    />
                  )}
                  {problem && (
                    <span id={problemId ?? undefined} className={styles.fieldProblem}>
                      {problem}
                    </span>
                  )}
                  {hint && (
                    <span id={hintId ?? undefined} className={listStyles.fieldHint}>
                      {hint}
                    </span>
                  )}
                </div>
              );
            })}
          </div>
        </Section>
        <div className={styles.formButtons}>
          {!creating && (
            <Button variant="danger" onClick={() => setConfirmDelete(true)}>
              Delete {kind.noun}…
            </Button>
          )}
          <span className={styles.spacer} />
          <Button variant="quiet" onClick={() => onClose(null)}>
            Cancel
          </Button>
          <Button variant="primary" type="submit" disabled={saving || missing}>
            {saving ? "Saving…" : creating ? `Create ${kind.noun}` : "Save"}
          </Button>
        </div>
      </form>
      {confirmDelete && editing.id !== null && (
        <ConfirmDialog
          title={`Delete “${editing.values.name}”?`}
          message={`It is removed from ${kind.file}.`}
          confirmLabel="Delete"
          destructive
          onCancel={() => setConfirmDelete(false)}
          onConfirm={() => {
            setConfirmDelete(false);
            const id = editing.id;
            if (id === null) return;
            kind
              .remove(id)
              .then(() => onClose(`Deleted “${editing.values.name}”`))
              .catch((error: unknown) => setGeneral(errorMessage(error)));
          }}
        />
      )}
    </div>
  );
}
