import { Glyph, HotkeyRecorder, isGlyphName, Tag } from "@spellbar/ui";
import { ArrowDown, ArrowLeft, ArrowUp, Plus, X } from "lucide-react";
import { type ReactNode, useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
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
  SettingRow,
  Switch,
} from "../controls";
import { formatDuration, timeAgo, useNow } from "../privacy";
import type {
  CommandGroup,
  ConditionSpec,
  RunRecord,
  RunStatus,
  StepRecord,
  StepSpec,
  StepStatus,
  StepType,
  TestUpdate,
  TriggerSpec,
  TriggerType,
  WorkflowArgument,
  WorkflowDocument,
  WorkflowProblem,
  WorkflowSpec,
  WorkflowSummary,
  WorkflowsList,
  WorkflowsMeta,
} from "../types";
import styles from "./WorkflowsPage.module.css";

// Words of the editor ---------------------------------------------------------------------

export const TRIGGER_TYPES: readonly { value: TriggerType; label: string }[] = [
  { value: "keyword", label: "Keyword in the Bar" },
  { value: "hotkey", label: "Hotkey" },
  { value: "schedule", label: "Schedule" },
  { value: "file", label: "File Change in a Folder" },
  { value: "clipboard", label: "Clipboard Change" },
];

export const STEP_TYPES: readonly { value: StepType; label: string; hint: string }[] = [
  { value: "command", label: "Run Command", hint: "A built-in or extension command, by its ID" },
  { value: "script", label: "Run Script", hint: "A script file or a shell command line" },
  { value: "ai", label: "Ask AI", hint: "A prompt for the AI model" },
  { value: "template", label: "Template", hint: "Text with {{placeholders}}" },
  { value: "text", label: "Transform Text", hint: "Trim, change case, sort lines, encode…" },
  { value: "regex", label: "Regular Expression", hint: "Match, find all, replace, split or test" },
  { value: "json", label: "JSON Path", hint: "Pick values out of JSON" },
  { value: "filter", label: "Filter Lines", hint: "Keep or drop lines that match" },
  { value: "condition", label: "Condition", hint: "Go on only when something holds" },
  { value: "copy", label: "Copy", hint: "Put text on the clipboard" },
  { value: "paste", label: "Paste", hint: "Paste into the app in front" },
  { value: "notify", label: "Notification", hint: "Show a system notification" },
  { value: "hud", label: "HUD Message", hint: "Show a short message" },
  { value: "open", label: "Open", hint: "Open a link, file or folder" },
  { value: "write-file", label: "Write File", hint: "Write or append to a file" },
  { value: "show", label: "Show in the Bar", hint: "Text or a list in the bar" },
];

const COMPARE_OPS = [
  { value: "not-empty", label: "Is not empty" },
  { value: "empty", label: "Is empty" },
  { value: "equals", label: "Equals" },
  { value: "contains", label: "Contains" },
  { value: "starts-with", label: "Starts with" },
  { value: "ends-with", label: "Ends with" },
  { value: "matches", label: "Matches pattern" },
  { value: "greater", label: "Is greater than" },
  { value: "less", label: "Is less than" },
] as const;

const REGEX_MODES = [
  { value: "match", label: "First match" },
  { value: "all", label: "All matches" },
  { value: "replace", label: "Replace" },
  { value: "split", label: "Split" },
  { value: "test", label: "Test" },
] as const;

const DAYS = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"] as const;
const DAY_NAMES: Record<(typeof DAYS)[number], string> = {
  mon: "Mon",
  tue: "Tue",
  wed: "Wed",
  thu: "Thu",
  fri: "Fri",
  sat: "Sat",
  sun: "Sun",
};
const FILE_EVENTS = ["created", "changed", "removed"] as const;

const STATUS_WORDS: Record<RunStatus, string> = {
  succeeded: "Succeeded",
  stopped: "Stopped by a condition",
  failed: "Failed",
  cancelled: "Cancelled",
  timedOut: "Timed out",
};

const STATUS_COLORS: Record<RunStatus, "green" | "gray" | "red" | "orange"> = {
  succeeded: "green",
  stopped: "gray",
  failed: "red",
  cancelled: "orange",
  timedOut: "red",
};

export function stepTypeLabel(type: StepType | undefined): string {
  return STEP_TYPES.find((entry) => entry.value === (type ?? "template"))?.label ?? "Step";
}

export function triggerTypeLabel(type: TriggerType | undefined): string {
  return TRIGGER_TYPES.find((entry) => entry.value === (type ?? "keyword"))?.label ?? "Trigger";
}

/** What starts a workflow, in a few words: "Keyword “translate”, Hotkey Ctrl+Shift+T". */
export function triggerSummary(trigger: TriggerSpec): string {
  switch (trigger.type ?? "keyword") {
    case "keyword":
      return trigger.keyword ? `Keyword “${trigger.keyword}”` : "Keyword in the Bar";
    case "hotkey":
      return trigger.hotkey ? `Hotkey ${trigger.hotkey}` : "Hotkey";
    case "schedule":
      if (trigger.cron) return `Cron ${trigger.cron}`;
      if (trigger.at) {
        const days = trigger.days?.length ? ` on ${trigger.days.join(", ")}` : " every day";
        return `At ${trigger.at}${days}`;
      }
      return trigger.every ? `Every ${trigger.every}` : "Schedule";
    case "file":
      return `Files in ${trigger.folder || "a folder"}${trigger.pattern ? ` (${trigger.pattern})` : ""}`;
    case "clipboard":
      return trigger.pattern ? `Copied text matching ${trigger.pattern}` : "Copied text";
  }
}

/** The schedule's kind, from the fields it has. */
export function scheduleKind(trigger: TriggerSpec): "every" | "at" | "cron" {
  if (trigger.cron) return "cron";
  if (trigger.at || trigger.days?.length) return "at";
  return "every";
}

/** The spec with `enabled` spelled out: a file without it is on. */
function isEnabled(spec: WorkflowSpec | null | undefined): boolean {
  return spec?.enabled !== false;
}

/** Moves the item at `from` to `to`, in a copy. */
export function moved<T>(items: readonly T[], from: number, to: number): T[] {
  const copy = [...items];
  if (to < 0 || to >= copy.length) return copy;
  const [item] = copy.splice(from, 1);
  if (item !== undefined) copy.splice(to, 0, item);
  return copy;
}

/** Compares two specs as the file would read them: empty fields count as missing. */
function sameSpec(a: WorkflowSpec | null, b: WorkflowSpec | null): boolean {
  const clean = (value: unknown): unknown => {
    if (Array.isArray(value)) return value.map(clean);
    if (value && typeof value === "object") {
      const entries = Object.entries(value)
        .filter(([key, inner]) => {
          if (inner === undefined || inner === null || inner === "" || inner === false)
            return key === "enabled" && inner === false;
          return !(Array.isArray(inner) && inner.length === 0);
        })
        .map(([key, inner]) => [key, clean(inner)] as const)
        .sort(([x], [y]) => x.localeCompare(y));
      return Object.fromEntries(entries);
    }
    return value;
  };
  return JSON.stringify(clean(a)) === JSON.stringify(clean(b));
}

function WorkflowIcon({ icon, size = 18 }: { icon: string; size?: number }) {
  const text = icon.trim();
  const glyph = text.startsWith("glyph:") ? text.slice(6).trim() : text;
  if (isGlyphName(glyph)) return <Glyph name={glyph} size={size} />;
  if (text && !/^[\x20-\x7e]+$/.test(text))
    return (
      <span className={styles.emoji} style={{ fontSize: size - 2 }} aria-hidden="true">
        {text}
      </span>
    );
  return <Glyph name="workflow" size={size} />;
}

// The page --------------------------------------------------------------------------------

/** How a test run names what an action step does (or would do): "show in the HUD". */
function effectVerb(effect: string): string {
  switch (effect) {
    case "hud":
      return "show in the HUD";
    case "show":
      return "show in the bar";
    default:
      return effect;
  }
}

/** Settings › Workflows (FLOW-1): the workflows folder, and the editor of one workflow. */
export function WorkflowsPage() {
  const { backend } = useSettings();
  const [list, setList] = useState<WorkflowsList | null>(null);
  const [meta, setMeta] = useState<WorkflowsMeta | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  const load = useCallback(() => {
    backend
      .workflowsList()
      .then(setList)
      .catch((error: unknown) => setFailure(errorMessage(error)));
  }, [backend]);

  useEffect(() => {
    load();
    backend
      .workflowsMeta()
      .then(setMeta)
      .catch(() => setMeta({ textOps: [], modKey: "Ctrl" }));
    const take = () => {
      void backend.takeWorkflowTarget().then((target) => {
        if (!target) return;
        if (target.id) {
          setSelected(target.id);
          setCreating(false);
        } else {
          setSelected(null);
          setCreating(true);
        }
      });
    };
    take();
    const unlistenShow = backend.onShowWorkflow(take);
    const unlistenChanged = backend.onWorkflowsChanged(load);
    return () => {
      unlistenShow();
      unlistenChanged();
    };
  }, [backend, load]);

  if (selected && meta) {
    return (
      <WorkflowEditor
        key={selected}
        id={selected}
        meta={meta}
        onClose={() => {
          setSelected(null);
          load();
        }}
      />
    );
  }

  return (
    <WorkflowList
      list={list}
      failure={failure}
      creating={creating}
      setCreating={setCreating}
      onOpen={setSelected}
      onChanged={load}
      onFailure={setFailure}
    />
  );
}

function WorkflowList({
  list,
  failure,
  creating,
  setCreating,
  onOpen,
  onChanged,
  onFailure,
}: {
  list: WorkflowsList | null;
  failure: string | null;
  creating: boolean;
  setCreating(creating: boolean): void;
  onOpen(id: string): void;
  onChanged(): void;
  onFailure(message: string | null): void;
}) {
  const { backend } = useSettings();
  const [name, setName] = useState("");
  const nameId = useId();
  const now = useNow();

  const create = async () => {
    const trimmed = name.trim();
    if (!trimmed) return;
    try {
      const document = await backend.createWorkflow(trimmed);
      setName("");
      setCreating(false);
      onFailure(null);
      onOpen(document.id);
    } catch (error) {
      onFailure(errorMessage(error));
    }
  };
  const toggle = async (workflow: WorkflowSummary, enabled: boolean) => {
    try {
      await backend.setWorkflowEnabled(workflow.id, enabled);
      onFailure(null);
    } catch (error) {
      onFailure(errorMessage(error));
    }
    onChanged();
  };

  return (
    <>
      <p className={styles.intro}>
        A workflow chains a trigger to steps: run a command, a script or the AI model, transform
        text, then copy, paste, notify, open, write a file or show the result in the bar. Each
        workflow is a TOML file in your workflows folder; this editor and your text editor edit the
        same file.
      </p>
      {failure && <Banner tone="danger">{failure}</Banner>}
      <Section title="Workflows">
        {list === null ? (
          <p className={styles.empty}>Loading…</p>
        ) : list.workflows.length === 0 && !creating ? (
          <p className={styles.empty}>No workflows yet.</p>
        ) : (
          <ul className={styles.list} aria-label="Workflows" id={rowAnchor("workflows-list")}>
            {list.workflows.map((workflow) => (
              <li
                key={workflow.id}
                className={styles.listRow}
                data-off={!workflow.enabled || undefined}
              >
                <button
                  type="button"
                  className={styles.listOpen}
                  onClick={() => onOpen(workflow.id)}
                  aria-label={`Edit ${workflow.name}`}
                >
                  <span className={styles.listIcon}>
                    <WorkflowIcon icon={workflow.icon} />
                  </span>
                  <span className={styles.listText}>
                    <span className={styles.listName}>{workflow.name}</span>
                    <span className={styles.listDetail}>
                      {!workflow.readable
                        ? "The file has a mistake; open it to see where"
                        : workflow.description ||
                          (workflow.triggers.length
                            ? workflow.triggers.map((type) => triggerTypeLabel(type)).join(", ")
                            : "No trigger")}
                    </span>
                  </span>
                  <span className={styles.listTags}>
                    {workflow.running && <Tag color="blue">Running</Tag>}
                    {workflow.readable && workflow.errors > 0 && (
                      <Tag color="red">{`${workflow.errors} ${workflow.errors === 1 ? "Error" : "Errors"}`}</Tag>
                    )}
                    {workflow.errors === 0 && workflow.warnings > 0 && (
                      <Tag color="yellow">{`${workflow.warnings} ${workflow.warnings === 1 ? "Warning" : "Warnings"}`}</Tag>
                    )}
                    {!workflow.readable && <Tag color="red">Unreadable</Tag>}
                  </span>
                  <span className={styles.listRun}>
                    {workflow.lastRun
                      ? `${STATUS_WORDS[workflow.lastRun.status]} ${timeAgo(workflow.lastRun.started, now)}`
                      : "Never ran"}
                  </span>
                </button>
                <Switch
                  checked={workflow.enabled}
                  label={`${workflow.name} On`}
                  disabled={!workflow.readable}
                  onChange={(enabled) => void toggle(workflow, enabled)}
                />
              </li>
            ))}
          </ul>
        )}
        {creating && (
          <form
            className={styles.createRow}
            onSubmit={(event) => {
              event.preventDefault();
              void create();
            }}
          >
            <label htmlFor={nameId} className={styles.fieldLabel}>
              Name
            </label>
            <input
              id={nameId}
              className={styles.input}
              value={name}
              placeholder="Translate Selection"
              // biome-ignore lint/a11y/noAutofocus: the user asked for a new workflow.
              autoFocus
              onChange={(event) => setName(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Escape") {
                  event.stopPropagation();
                  setCreating(false);
                }
              }}
            />
            <Button variant="primary" type="submit" disabled={!name.trim()}>
              Create
            </Button>
            <Button variant="quiet" onClick={() => setCreating(false)}>
              Cancel
            </Button>
          </form>
        )}
      </Section>
      <div className={styles.buttonRow}>
        {!creating && (
          <Button variant="primary" onClick={() => setCreating(true)}>
            <Plus size={14} aria-hidden="true" /> New Workflow
          </Button>
        )}
        <Button variant="quiet" onClick={() => void backend.revealWorkflow(null)}>
          Reveal Workflows Folder
        </Button>
        {list && <Path path={list.folder} />}
      </div>
    </>
  );
}

// The editor ------------------------------------------------------------------------------

type EditorMode = "visual" | "file";

function WorkflowEditor({
  id,
  meta,
  onClose,
}: {
  id: string;
  meta: WorkflowsMeta;
  onClose(): void;
}) {
  const { backend } = useSettings();
  const [document, setDocument] = useState<WorkflowDocument | null>(null);
  const [draft, setDraft] = useState<WorkflowSpec | null>(null);
  const [source, setSource] = useState("");
  const [problems, setProblems] = useState<WorkflowProblem[]>([]);
  const [mode, setMode] = useState<EditorMode>("visual");
  const [failure, setFailure] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [commandIds, setCommandIds] = useState<CommandGroup[]>([]);
  const [historyVersion, setHistoryVersion] = useState(0);

  const saved = document?.spec ?? null;
  const dirty =
    mode === "visual"
      ? draft !== null && !sameSpec(draft, saved)
      : document !== null && source !== document.source;
  const dirtyRef = useRef(dirty);
  dirtyRef.current = dirty;

  const adopt = useCallback((next: WorkflowDocument) => {
    setDocument(next);
    setDraft(next.spec ? structuredClone(next.spec) : null);
    setSource(next.source);
    setProblems(next.problems);
    if (!next.spec) setMode("file");
  }, []);

  useEffect(() => {
    backend
      .workflow(id)
      .then(adopt)
      .catch((error: unknown) => setFailure(errorMessage(error)));
    backend
      .commandList()
      .then(setCommandIds)
      .catch(() => setCommandIds([]));
    // Hand edits and runs: read the file again unless the editor holds changes.
    return backend.onWorkflowsChanged(() => {
      setHistoryVersion((version) => version + 1);
      if (dirtyRef.current) return;
      backend
        .workflow(id)
        .then(adopt)
        .catch(() => {});
    });
  }, [backend, id, adopt]);

  // Check the draft as it changes.
  useEffect(() => {
    if (!draft || mode !== "visual") return;
    const timer = setTimeout(() => {
      backend
        .checkWorkflow(draft)
        .then(setProblems)
        .catch(() => {});
    }, 250);
    return () => clearTimeout(timer);
  }, [backend, draft, mode]);

  const save = async () => {
    setSaving(true);
    try {
      const next =
        mode === "visual" && draft
          ? await backend.saveWorkflow(id, draft)
          : await backend.saveWorkflowSource(id, source);
      adopt(next);
      setFailure(null);
    } catch (error) {
      setFailure(errorMessage(error));
    } finally {
      setSaving(false);
    }
  };

  const switchMode = (next: EditorMode) => {
    if (next === mode) return;
    if (dirty) {
      setFailure(
        `Save or undo your changes before switching to the ${next === "file" ? "file" : "visual editor"}`,
      );
      return;
    }
    if (next === "visual" && !document?.spec) {
      setFailure("The file cannot be read as a workflow; fix it first");
      return;
    }
    setFailure(null);
    setMode(next);
  };

  const update = (change: (spec: WorkflowSpec) => WorkflowSpec) =>
    setDraft((current) => (current ? change(current) : current));

  if (!document) {
    return (
      <>
        <EditorHeader title="Workflow" onClose={onClose} />
        {failure ? (
          <Banner tone="danger">{failure}</Banner>
        ) : (
          <p className={styles.empty}>Loading…</p>
        )}
      </>
    );
  }

  const errors = problems.filter((problem) => problem.severity === "error");
  const general = problems.filter((problem) => problem.trigger === null && problem.step === null);

  return (
    <div className={styles.editor}>
      <EditorHeader
        title={draft?.name || document.id}
        icon={draft?.icon ?? ""}
        onClose={onClose}
        actions={
          <>
            <Segmented
              label="Editor"
              value={mode}
              options={[
                { value: "visual", label: "Visual" },
                { value: "file", label: "File" },
              ]}
              onChange={switchMode}
            />
            <Button
              variant="quiet"
              disabled={!dirty || saving}
              onClick={() => {
                if (document) adopt(document);
                setFailure(null);
              }}
            >
              Undo Changes
            </Button>
            <Button variant="primary" disabled={!dirty || saving} onClick={() => void save()}>
              {saving ? "Saving…" : "Save"}
            </Button>
          </>
        }
      />
      {failure && <Banner tone="danger">{failure}</Banner>}
      {general.length > 0 && (
        <Banner
          tone={general.some((problem) => problem.severity === "error") ? "danger" : "warning"}
        >
          {general.map((problem) => (
            <p key={problem.message}>{problem.message}</p>
          ))}
        </Banner>
      )}

      {mode === "file" || !draft ? (
        <Section
          title="File"
          description={
            <>
              The workflow as it is saved in <Path path={document.path} />. The schema is documented
              in <code>schemas/workflow.v1.json</code>.
            </>
          }
        >
          <div className={styles.sourceBox}>
            <textarea
              className={styles.source}
              aria-label="Workflow file"
              value={source}
              spellCheck={false}
              onChange={(event) => setSource(event.target.value)}
            />
            {problems.length > 0 && (
              <ul className={styles.problemList}>
                {problems.map((problem) => (
                  <li
                    key={`${problem.trigger}-${problem.step}-${problem.message}`}
                    data-severity={problem.severity}
                  >
                    {problemText(problem)}
                  </li>
                ))}
              </ul>
            )}
          </div>
        </Section>
      ) : (
        <VisualEditor
          spec={draft}
          meta={meta}
          problems={problems}
          commands={commandIds}
          onChange={update}
        />
      )}

      {draft && (
        <TestPanel
          id={id}
          spec={draft}
          blocked={errors.length > 0}
          onRan={() => setHistoryVersion((version) => version + 1)}
        />
      )}
      <RecentRuns id={id} version={historyVersion} />

      <div className={styles.buttonRow}>
        <Button variant="quiet" onClick={() => void backend.revealWorkflow(id)}>
          Reveal File
        </Button>
        <Button variant="danger" onClick={() => setConfirmDelete(true)}>
          Delete Workflow…
        </Button>
      </div>
      {confirmDelete && (
        <ConfirmDialog
          title={`Delete “${draft?.name || id}”?`}
          message="Its file is deleted. Its run history stays until you clear it."
          confirmLabel="Delete"
          destructive
          onCancel={() => setConfirmDelete(false)}
          onConfirm={() => {
            setConfirmDelete(false);
            backend
              .deleteWorkflow(id)
              .then(onClose)
              .catch((error: unknown) => setFailure(errorMessage(error)));
          }}
        />
      )}
    </div>
  );
}

function problemText(problem: WorkflowProblem): string {
  if (problem.trigger !== null) return `Trigger ${problem.trigger + 1}: ${problem.message}`;
  if (problem.step !== null) return `Step ${problem.step + 1}: ${problem.message}`;
  return problem.message;
}

function EditorHeader({
  title,
  icon = "",
  onClose,
  actions,
}: {
  title: string;
  icon?: string;
  onClose(): void;
  actions?: ReactNode;
}) {
  return (
    <div className={styles.header}>
      <Button variant="quiet" onClick={onClose} aria-label="All Workflows">
        <ArrowLeft size={14} aria-hidden="true" /> Workflows
      </Button>
      <h2 className={styles.title}>
        <WorkflowIcon icon={icon} size={20} />
        <span>{title}</span>
      </h2>
      <div className={styles.headerActions}>{actions}</div>
    </div>
  );
}

// Fields ----------------------------------------------------------------------------------

function Field({
  label,
  value,
  onChange,
  placeholder,
  multiline = false,
  mono = false,
  hint,
  wide = false,
  list,
}: {
  label: string;
  value: string | undefined;
  onChange(value: string): void;
  placeholder?: string;
  multiline?: boolean;
  mono?: boolean;
  hint?: string;
  wide?: boolean;
  list?: string;
}) {
  const id = useId();
  return (
    <div className={styles.field} data-wide={wide || multiline || undefined}>
      <label htmlFor={id} className={styles.fieldLabel}>
        {label}
      </label>
      {multiline ? (
        <textarea
          id={id}
          className={styles.input}
          data-mono={mono || undefined}
          value={value ?? ""}
          placeholder={placeholder}
          rows={3}
          spellCheck={false}
          onChange={(event) => onChange(event.target.value)}
        />
      ) : (
        <input
          id={id}
          className={styles.input}
          data-mono={mono || undefined}
          value={value ?? ""}
          placeholder={placeholder}
          spellCheck={false}
          autoComplete="off"
          list={list}
          onChange={(event) => onChange(event.target.value)}
        />
      )}
      {hint && <span className={styles.fieldHint}>{hint}</span>}
    </div>
  );
}

function Check({
  label,
  checked,
  onChange,
}: {
  label: string;
  checked: boolean;
  onChange(checked: boolean): void;
}) {
  return (
    <label className={styles.check}>
      <input
        type="checkbox"
        checked={checked}
        onChange={(event) => onChange(event.target.checked)}
      />
      {label}
    </label>
  );
}

function SelectField<T extends string>({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: T;
  options: readonly { value: T; label: string }[];
  onChange(value: T): void;
}) {
  const id = useId();
  return (
    <div className={styles.field}>
      <label htmlFor={id} className={styles.fieldLabel}>
        {label}
      </label>
      <Select id={id} value={value} options={options} onChange={onChange} />
    </div>
  );
}

function CardProblems({ problems }: { problems: WorkflowProblem[] }) {
  if (!problems.length) return null;
  return (
    <ul className={styles.problemList}>
      {problems.map((problem) => (
        <li key={problem.message} data-severity={problem.severity}>
          {problem.message}
        </li>
      ))}
    </ul>
  );
}

// The visual editor -----------------------------------------------------------------------

function VisualEditor({
  spec,
  meta,
  problems,
  commands,
  onChange,
}: {
  spec: WorkflowSpec;
  meta: WorkflowsMeta;
  problems: WorkflowProblem[];
  commands: CommandGroup[];
  onChange(change: (spec: WorkflowSpec) => WorkflowSpec): void;
}) {
  const triggers = spec.triggers ?? [];
  const steps = spec.steps ?? [];
  const [newTrigger, setNewTrigger] = useState<TriggerType>("keyword");
  const [newStep, setNewStep] = useState<StepType>("template");
  const commandListId = useId();
  const set = (patch: Partial<WorkflowSpec>) => onChange((current) => ({ ...current, ...patch }));
  const setTrigger = (index: number, patch: Partial<TriggerSpec>) =>
    onChange((current) => ({
      ...current,
      triggers: (current.triggers ?? []).map((trigger, at) =>
        at === index ? { ...trigger, ...patch } : trigger,
      ),
    }));
  const setStep = (index: number, patch: Partial<StepSpec>) =>
    onChange((current) => ({
      ...current,
      steps: (current.steps ?? []).map((step, at) => (at === index ? { ...step, ...patch } : step)),
    }));
  const stepIds = steps.map((step, index) => step.id || `step${index + 1}`);

  return (
    <>
      <Section title="Workflow">
        <div className={styles.grid}>
          <Field
            label="Name"
            value={spec.name}
            onChange={(name) => set({ name })}
            placeholder="Translate Selection"
          />
          <Field
            label="Icon"
            value={spec.icon}
            onChange={(icon) => set({ icon })}
            placeholder="🌍 or glyph:sparkles"
          />
          <Field
            label="Description"
            value={spec.description}
            onChange={(description) => set({ description })}
            placeholder="What it does, shown under its name"
            wide
          />
          <Field
            label="Time Limit"
            value={spec.timeout}
            onChange={(timeout) => set({ timeout })}
            placeholder="5m"
            hint="The longest a run may take, such as 30s or 2m"
          />
          <div className={styles.field}>
            <span className={styles.fieldLabel}>On</span>
            <Switch
              checked={isEnabled(spec)}
              label="Workflow On"
              onChange={(enabled) => set({ enabled })}
            />
          </div>
        </div>
      </Section>

      <Section
        title="Triggers"
        description="What starts the workflow. A workflow without a keyword or hotkey still runs from here and on its schedule, files or the clipboard."
      >
        {triggers.length === 0 && <p className={styles.emptyCard}>No trigger.</p>}
        {triggers.map((trigger, index) => (
          <TriggerCard
            // biome-ignore lint/suspicious/noArrayIndexKey: triggers have no identity besides their place.
            key={index}
            index={index}
            trigger={trigger}
            modKey={meta.modKey}
            problems={problems.filter((problem) => problem.trigger === index)}
            onChange={(patch) => setTrigger(index, patch)}
            onRemove={() =>
              onChange((current) => ({
                ...current,
                triggers: (current.triggers ?? []).filter((_, at) => at !== index),
              }))
            }
          />
        ))}
        <div className={styles.addRow}>
          <Select<TriggerType>
            label="Trigger to add"
            value={newTrigger}
            options={TRIGGER_TYPES}
            onChange={setNewTrigger}
          />
          <Button
            onClick={() =>
              onChange((current) => ({
                ...current,
                triggers: [...(current.triggers ?? []), { type: newTrigger }],
              }))
            }
          >
            <Plus size={14} aria-hidden="true" /> Add Trigger
          </Button>
        </div>
      </Section>

      <Section
        title="Steps"
        description={
          <>
            Each step gets the previous step's output as its input. Text fields take placeholders:{" "}
            <code>{"{{input}}"}</code>, <code>{"{{steps.ID}}"}</code>,{" "}
            <code>{"{{arguments.NAME}}"}</code>, <code>{"{{clipboard}}"}</code>,{" "}
            <code>{"{{date}}"}</code>, with filters such as <code>{"{{input | upper}}"}</code>.
          </>
        }
      >
        <datalist id={commandListId}>
          {commands.flatMap((group) =>
            group.commands.map((command) => (
              <option key={command.id} value={command.id}>
                {command.title}
              </option>
            )),
          )}
        </datalist>
        {steps.length === 0 && <p className={styles.emptyCard}>No steps yet.</p>}
        <ol className={styles.steps} aria-label="Steps">
          {steps.map((step, index) => (
            <StepCard
              // biome-ignore lint/suspicious/noArrayIndexKey: steps are edited in place; their place is their identity.
              key={index}
              index={index}
              count={steps.length}
              step={step}
              meta={meta}
              earlier={stepIds.slice(0, index)}
              commandList={commandListId}
              problems={problems.filter((problem) => problem.step === index)}
              onChange={(patch) => setStep(index, patch)}
              onMove={(to) =>
                onChange((current) => ({
                  ...current,
                  steps: moved(current.steps ?? [], index, to),
                }))
              }
              onRemove={() =>
                onChange((current) => ({
                  ...current,
                  steps: (current.steps ?? []).filter((_, at) => at !== index),
                }))
              }
            />
          ))}
        </ol>
        <div className={styles.addRow}>
          <Select<StepType>
            label="Step to add"
            value={newStep}
            options={STEP_TYPES}
            onChange={setNewStep}
          />
          <Button
            onClick={() =>
              onChange((current) => ({
                ...current,
                steps: [...(current.steps ?? []), { type: newStep }],
              }))
            }
          >
            <Plus size={14} aria-hidden="true" /> Add Step
          </Button>
          <span className={styles.fieldHint}>
            {STEP_TYPES.find((entry) => entry.value === newStep)?.hint}
          </span>
        </div>
      </Section>
    </>
  );
}

function CardHeader({
  number,
  title,
  children,
}: {
  number: number;
  title: string;
  children?: ReactNode;
}) {
  return (
    <div className={styles.cardHeader}>
      <span className={styles.number}>{number}</span>
      <span className={styles.cardTitle}>{title}</span>
      <span className={styles.cardButtons}>{children}</span>
    </div>
  );
}

function TriggerCard({
  index,
  trigger,
  modKey,
  problems,
  onChange,
  onRemove,
}: {
  index: number;
  trigger: TriggerSpec;
  modKey: string;
  problems: WorkflowProblem[];
  onChange(patch: Partial<TriggerSpec>): void;
  onRemove(): void;
}) {
  const { backend, platform } = useSettings();
  const type = trigger.type ?? "keyword";
  const kind = scheduleKind(trigger);
  const args = trigger.arguments ?? [];
  const setArgument = (at: number, patch: Partial<WorkflowArgument>) =>
    onChange({
      arguments: args.map((argument, i) => (i === at ? { ...argument, ...patch } : argument)),
    });
  const toggle = (list: string[] | undefined, value: string, on: boolean) => {
    const current = list ?? [];
    return on
      ? [...current.filter((item) => item !== value), value]
      : current.filter((item) => item !== value);
  };

  return (
    <fieldset className={styles.card} aria-label={`Trigger ${index + 1}`}>
      <CardHeader number={index + 1} title={triggerSummary(trigger)}>
        <Select
          label={`Trigger ${index + 1} type`}
          value={type}
          options={TRIGGER_TYPES}
          onChange={(next) => onChange({ type: next })}
        />
        <Button variant="quiet" aria-label={`Remove trigger ${index + 1}`} onClick={onRemove}>
          <X size={14} aria-hidden="true" />
        </Button>
      </CardHeader>
      <div className={styles.grid}>
        {type === "keyword" && (
          <>
            <Field
              label="Keyword"
              value={trigger.keyword}
              onChange={(keyword) => onChange({ keyword })}
              placeholder="translate"
              hint="Type it in the bar to find and run the workflow, besides its name"
            />
            <div className={styles.field} data-wide>
              <span className={styles.fieldLabel}>Arguments</span>
              {args.map((argument, at) => (
                // biome-ignore lint/suspicious/noArrayIndexKey: arguments are edited in place.
                <div key={at} className={styles.argumentRow}>
                  <input
                    className={styles.input}
                    aria-label={`Argument ${at + 1} name`}
                    value={argument.name}
                    placeholder="text"
                    onChange={(event) => setArgument(at, { name: event.target.value })}
                  />
                  <input
                    className={styles.input}
                    aria-label={`Argument ${at + 1} placeholder`}
                    value={argument.placeholder ?? ""}
                    placeholder="Shown in the empty field"
                    onChange={(event) => setArgument(at, { placeholder: event.target.value })}
                  />
                  <Check
                    label="Optional"
                    checked={argument.optional ?? false}
                    onChange={(optional) => setArgument(at, { optional })}
                  />
                  <Button
                    variant="quiet"
                    aria-label={`Remove argument ${at + 1}`}
                    onClick={() => onChange({ arguments: args.filter((_, i) => i !== at) })}
                  >
                    <X size={14} aria-hidden="true" />
                  </Button>
                </div>
              ))}
              {args.length < 3 && (
                <Button
                  variant="quiet"
                  className={styles.inlineButton}
                  onClick={() =>
                    onChange({ arguments: [...args, { name: `arg${args.length + 1}` }] })
                  }
                >
                  <Plus size={14} aria-hidden="true" /> Add Argument
                </Button>
              )}
            </div>
          </>
        )}
        {type === "hotkey" && (
          <div className={styles.field} data-wide>
            <span className={styles.fieldLabel}>Hotkey</span>
            <HotkeyRecorder
              label={`Trigger ${index + 1} hotkey`}
              value={trigger.hotkey ?? ""}
              placeholder="Press a key chord"
              required
              platform={platform}
              onChange={(hotkey) => onChange({ hotkey })}
            />
            <span className={styles.fieldHint}>
              Works in every app. In the file, <code>mod</code> stands for {modKey}.
            </span>
          </div>
        )}
        {type === "schedule" && (
          <>
            <div className={styles.field} data-wide>
              <Segmented
                label={`Trigger ${index + 1} schedule`}
                value={kind}
                options={[
                  { value: "every", label: "Interval" },
                  { value: "at", label: "Time of day" },
                  { value: "cron", label: "Cron" },
                ]}
                onChange={(next) =>
                  onChange(
                    next === "every"
                      ? { every: trigger.every || "1h", at: "", days: [], cron: "" }
                      : next === "at"
                        ? { every: "", at: trigger.at || "09:00", cron: "" }
                        : { every: "", at: "", days: [], cron: trigger.cron || "0 9 * * 1-5" },
                  )
                }
              />
            </div>
            {kind === "every" && (
              <Field
                label="Every"
                value={trigger.every}
                onChange={(every) => onChange({ every })}
                placeholder="30m"
                hint="Such as 15m, 2h or 1d; one minute at least"
              />
            )}
            {kind === "at" && (
              <>
                <Field
                  label="At"
                  value={trigger.at}
                  onChange={(at) => onChange({ at })}
                  placeholder="09:00"
                  hint="Local time, HH:MM"
                />
                <fieldset className={styles.days}>
                  <legend className={styles.fieldLabel}>Days</legend>
                  {DAYS.map((day) => (
                    <Check
                      key={day}
                      label={DAY_NAMES[day]}
                      checked={trigger.days?.includes(day) ?? false}
                      onChange={(on) => onChange({ days: toggle(trigger.days, day, on) })}
                    />
                  ))}
                  <span className={styles.fieldHint}>Every day when none is ticked</span>
                </fieldset>
              </>
            )}
            {kind === "cron" && (
              <Field
                label="Cron Expression"
                value={trigger.cron}
                onChange={(cron) => onChange({ cron })}
                placeholder="0 9 * * 1-5"
                mono
                hint="minute hour day month weekday"
              />
            )}
          </>
        )}
        {type === "file" && (
          <>
            <div className={styles.field} data-wide>
              <Field
                label="Folder"
                value={trigger.folder}
                onChange={(folder) => onChange({ folder })}
                placeholder="~/Downloads"
                wide
              />
              <Button
                className={styles.inlineButton}
                onClick={() =>
                  void backend.pickFolder("Watch a Folder").then((folder) => {
                    if (folder) onChange({ folder });
                  })
                }
              >
                Choose Folder…
              </Button>
            </div>
            <Field
              label="File Names"
              value={trigger.pattern}
              onChange={(pattern) => onChange({ pattern })}
              placeholder="*.pdf"
              hint="A pattern; every file when empty"
            />
            <fieldset className={styles.days}>
              <legend className={styles.fieldLabel}>When a File Is</legend>
              {FILE_EVENTS.map((event) => (
                <Check
                  key={event}
                  label={event[0]?.toUpperCase() + event.slice(1)}
                  checked={trigger.events?.includes(event) ?? false}
                  onChange={(on) => onChange({ events: toggle(trigger.events, event, on) })}
                />
              ))}
              <Check
                label="Include Subfolders"
                checked={trigger.recursive ?? false}
                onChange={(recursive) => onChange({ recursive })}
              />
            </fieldset>
          </>
        )}
        {type === "clipboard" && (
          <Field
            label="Only Text Matching"
            value={trigger.pattern}
            onChange={(pattern) => onChange({ pattern })}
            placeholder="^https://"
            mono
            hint="A regular expression; any copied text when empty. Passwords and excluded apps are skipped."
            wide
          />
        )}
      </div>
      <CardProblems problems={problems} />
    </fieldset>
  );
}

function ConditionFields({
  label,
  condition,
  onChange,
}: {
  label: string;
  condition: ConditionSpec;
  onChange(condition: ConditionSpec): void;
}) {
  const op = (condition.op || "not-empty") as (typeof COMPARE_OPS)[number]["value"];
  const unary = op === "empty" || op === "not-empty";
  return (
    <fieldset className={styles.condition} aria-label={label}>
      <Field
        label="Value"
        value={condition.value}
        onChange={(value) => onChange({ ...condition, value })}
        placeholder="The previous output"
      />
      <SelectField
        label="Test"
        value={op}
        options={COMPARE_OPS}
        onChange={(next) => onChange({ ...condition, op: next })}
      />
      {!unary && (
        <Field
          label={op === "matches" ? "Pattern" : "Compared With"}
          value={condition.operand}
          onChange={(operand) => onChange({ ...condition, operand })}
          mono={op === "matches"}
        />
      )}
      <Check
        label="Turn Around"
        checked={condition.negate ?? false}
        onChange={(negate) => onChange({ ...condition, negate })}
      />
    </fieldset>
  );
}

function StepCard({
  index,
  count,
  step,
  meta,
  earlier,
  commandList,
  problems,
  onChange,
  onMove,
  onRemove,
}: {
  index: number;
  count: number;
  step: StepSpec;
  meta: WorkflowsMeta;
  earlier: string[];
  commandList: string;
  problems: WorkflowProblem[];
  onChange(patch: Partial<StepSpec>): void;
  onMove(to: number): void;
  onRemove(): void;
}) {
  const type = step.type ?? "template";
  const input = (
    <Field
      label="Input"
      value={step.input}
      onChange={(value) => onChange({ input: value })}
      placeholder={index === 0 ? "{{input}}" : `{{steps.${earlier[index - 1] ?? "step1"}}}`}
      hint="The previous output when empty"
    />
  );
  const text = (label: string, placeholder = "The previous output") => (
    <Field
      label={label}
      value={step.text}
      onChange={(value) => onChange({ text: value })}
      placeholder={placeholder}
      multiline
    />
  );
  const args = (
    <Field
      label="Arguments"
      value={(step.arguments ?? []).join("\n")}
      onChange={(value) => onChange({ arguments: value ? value.split("\n") : [] })}
      placeholder="One per line"
      multiline
    />
  );

  return (
    <li className={styles.card} aria-label={`Step ${index + 1}: ${stepTypeLabel(type)}`}>
      <CardHeader number={index + 1} title={step.name || stepTypeLabel(type)}>
        <Select
          label={`Step ${index + 1} type`}
          value={type}
          options={STEP_TYPES}
          onChange={(next) => onChange({ type: next })}
        />
        <Button
          variant="quiet"
          aria-label={`Move step ${index + 1} up`}
          disabled={index === 0}
          onClick={() => onMove(index - 1)}
        >
          <ArrowUp size={14} aria-hidden="true" />
        </Button>
        <Button
          variant="quiet"
          aria-label={`Move step ${index + 1} down`}
          disabled={index === count - 1}
          onClick={() => onMove(index + 1)}
        >
          <ArrowDown size={14} aria-hidden="true" />
        </Button>
        <Button variant="quiet" aria-label={`Remove step ${index + 1}`} onClick={onRemove}>
          <X size={14} aria-hidden="true" />
        </Button>
      </CardHeader>
      <div className={styles.grid}>
        {type === "command" && (
          <>
            <Field
              label="Command"
              value={step.command}
              onChange={(command) => onChange({ command })}
              placeholder="clipboard:history"
              mono
              list={commandList}
              hint="Its ID, as Settings › Commands shows it"
            />
            <Field
              label="Action"
              value={step.action}
              onChange={(action) => onChange({ action })}
              placeholder="Its primary action"
            />
            {args}
          </>
        )}
        {type === "script" && (
          <>
            <Field
              label="Shell Command"
              value={step.shell}
              onChange={(shell) => onChange({ shell })}
              placeholder="tr a-z A-Z"
              mono
              multiline
            />
            <Field
              label="Or Script File"
              value={step.path}
              onChange={(path) => onChange({ path })}
              placeholder="~/scripts/report.py"
              mono
            />
            {args}
            {input}
          </>
        )}
        {type === "ai" && (
          <>
            <Field
              label="Prompt"
              value={step.prompt}
              onChange={(prompt) => onChange({ prompt })}
              placeholder="Summarize:\n\n{{input}}"
              multiline
            />
            <Field
              label="Instructions"
              value={step.system}
              onChange={(system) => onChange({ system })}
              placeholder="Answer in one short paragraph"
              multiline
            />
            <Field
              label="Preset"
              value={step.preset}
              onChange={(preset) => onChange({ preset })}
              placeholder="The default model"
            />
          </>
        )}
        {type === "template" && text("Text", "Hello {{arguments.name}}")}
        {type === "text" && (
          <>
            <SelectField
              label="Operation"
              value={step.op || "trim"}
              options={meta.textOps.map((op) => ({ value: op, label: op }))}
              onChange={(op) => onChange({ op })}
            />
            {input}
          </>
        )}
        {type === "regex" && (
          <>
            <Field
              label="Pattern"
              value={step.pattern}
              onChange={(pattern) => onChange({ pattern })}
              placeholder="(\\d+)"
              mono
            />
            <SelectField
              label="Mode"
              value={(step.mode || "match") as (typeof REGEX_MODES)[number]["value"]}
              options={REGEX_MODES}
              onChange={(mode) => onChange({ mode })}
            />
            {step.mode === "replace" && (
              <Field
                label="Replace With"
                value={step.replace}
                onChange={(replace) => onChange({ replace })}
                placeholder="$1"
                mono
              />
            )}
            <Field
              label="Flags"
              value={step.flags}
              onChange={(flags) => onChange({ flags })}
              placeholder="i, m, s"
              hint="i ignores case; m and s change how lines match"
            />
            {input}
          </>
        )}
        {type === "json" && (
          <>
            <Field
              label="Path"
              value={step.query}
              onChange={(query) => onChange({ query })}
              placeholder="$.items[*].title"
              mono
            />
            {input}
          </>
        )}
        {type === "filter" && (
          <>
            <Field
              label="Pattern"
              value={step.pattern}
              onChange={(pattern) => onChange({ pattern })}
              placeholder="TODO"
              mono
            />
            <SelectField
              label="Lines That Match"
              value={(step.mode || "keep") as "keep" | "drop"}
              options={[
                { value: "keep", label: "Keep" },
                { value: "drop", label: "Drop" },
              ]}
              onChange={(mode) => onChange({ mode })}
            />
            {input}
          </>
        )}
        {type === "condition" && (
          <>
            <ConditionFields
              label={`Step ${index + 1} condition`}
              condition={step.condition ?? {}}
              onChange={(condition) => onChange({ condition })}
            />
            <SelectField
              label="Otherwise"
              value={(step.otherwise || "stop") as "stop" | "fail"}
              options={[
                { value: "stop", label: "Stop quietly" },
                { value: "fail", label: "Fail" },
              ]}
              onChange={(otherwise) => onChange({ otherwise })}
            />
            {step.otherwise === "fail" && (
              <Field
                label="Failure Message"
                value={step.message}
                onChange={(message) => onChange({ message })}
              />
            )}
          </>
        )}
        {(type === "copy" || type === "paste" || type === "hud") && text("Text")}
        {type === "notify" && (
          <>
            <Field
              label="Title"
              value={step.title}
              onChange={(title) => onChange({ title })}
              placeholder="The workflow's name"
            />
            {text("Text")}
          </>
        )}
        {type === "open" && (
          <Field
            label="Link, File or Folder"
            value={step.target}
            onChange={(target) => onChange({ target })}
            placeholder="The previous output"
            wide
          />
        )}
        {type === "write-file" && (
          <>
            <Field
              label="File"
              value={step.path}
              onChange={(path) => onChange({ path })}
              placeholder="~/Notes/{{date}}.md"
              mono
            />
            <Check
              label="Append"
              checked={step.append ?? false}
              onChange={(append) => onChange({ append })}
            />
            {text("Text")}
          </>
        )}
        {type === "show" && (
          <>
            <Field
              label="Title"
              value={step.title}
              onChange={(title) => onChange({ title })}
              placeholder="The workflow's name"
            />
            <SelectField
              label="As"
              value={(step.view || "detail") as "detail" | "list"}
              options={[
                { value: "detail", label: "Text (Markdown)" },
                { value: "list", label: "List (a line or JSON item per row)" },
              ]}
              onChange={(view) => onChange({ view })}
            />
            {text("Text")}
          </>
        )}
      </div>
      <details
        className={styles.more}
        open={Boolean(
          step.when || step.id || step.name || step.timeout || step["continue-on-error"],
        )}
      >
        <summary>Name, Condition and Errors</summary>
        <div className={styles.grid}>
          <Field
            label="Label"
            value={step.name}
            onChange={(name) => onChange({ name })}
            placeholder={stepTypeLabel(type)}
          />
          <Field
            label="ID"
            value={step.id}
            onChange={(id) => onChange({ id })}
            placeholder={`step${index + 1}`}
            mono
            hint={`Later steps read its output as {{steps.${step.id || `step${index + 1}`}}}`}
          />
          <Field
            label="Time Limit"
            value={step.timeout}
            onChange={(timeout) => onChange({ timeout })}
            placeholder="The workflow's"
          />
          <Check
            label="Carry On When It Fails"
            checked={step["continue-on-error"] ?? false}
            onChange={(carryOn) => onChange({ "continue-on-error": carryOn })}
          />
          <div className={styles.field} data-wide>
            <Check
              label="Run Only When…"
              checked={Boolean(step.when)}
              onChange={(on) => onChange({ when: on ? { op: "not-empty" } : null })}
            />
            {step.when && (
              <ConditionFields
                label={`Step ${index + 1} runs when`}
                condition={step.when}
                onChange={(when) => onChange({ when })}
              />
            )}
          </div>
        </div>
      </details>
      <CardProblems problems={problems} />
    </li>
  );
}

// Test runs -------------------------------------------------------------------------------

let nextRun = 1;

interface StepState {
  status: StepStatus | "running";
  record: StepRecord | null;
  output: string;
  truncated: boolean;
  effects: Extract<TestUpdate, { kind: "effect" }>[];
}

export interface TestState {
  run: number;
  steps: Record<number, StepState>;
  finished: Extract<TestUpdate, { kind: "finished" }> | null;
}

/** Applies one test event to what the panel shows. */
export function applyTestUpdate(state: TestState, update: TestUpdate): TestState {
  const step = (index: number): StepState =>
    state.steps[index] ?? {
      status: "running",
      record: null,
      output: "",
      truncated: false,
      effects: [],
    };
  switch (update.kind) {
    case "stepStarted":
      return { ...state, steps: { ...state.steps, [update.index]: step(update.index) } };
    case "stepFinished":
      return {
        ...state,
        steps: {
          ...state.steps,
          [update.index]: {
            ...step(update.index),
            status: update.record.status,
            record: update.record,
            output: update.output,
            truncated: update.truncated,
          },
        },
      };
    case "effect": {
      const current = step(update.index);
      return {
        ...state,
        steps: {
          ...state.steps,
          [update.index]: { ...current, effects: [...current.effects, update] },
        },
      };
    }
    case "finished":
      return { ...state, finished: update };
  }
}

const STEP_MARKS: Record<StepState["status"], string> = {
  running: "…",
  succeeded: "✓",
  skipped: "–",
  failed: "✗",
  stopped: "■",
};

function TestPanel({
  id,
  spec,
  blocked,
  onRan,
}: {
  id: string;
  spec: WorkflowSpec;
  blocked: boolean;
  onRan(): void;
}) {
  const { backend } = useSettings();
  const [input, setInput] = useState("");
  const [args, setArgs] = useState<string[]>([]);
  const [perform, setPerform] = useState(false);
  const [test, setTest] = useState<TestState | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const inputId = useId();
  const declared = useMemo(
    () =>
      (spec.triggers ?? []).find((trigger) => (trigger.type ?? "keyword") === "keyword")
        ?.arguments ?? [],
    [spec.triggers],
  );
  const running = test !== null && test.finished === null;
  const runRef = useRef<number | null>(null);

  useEffect(
    () =>
      backend.onWorkflowTest((event) => {
        if (event.run !== runRef.current) return;
        setTest((current) =>
          current && current.run === event.run ? applyTestUpdate(current, event.update) : current,
        );
        if (event.update.kind === "finished") onRan();
      }),
    [backend, onRan],
  );
  // Leaving the editor stops a test that is still going.
  useEffect(
    () => () => {
      if (runRef.current !== null) void backend.stopWorkflowTest(runRef.current);
    },
    [backend],
  );

  const start = async () => {
    const run = nextRun++;
    runRef.current = run;
    setFailure(null);
    setTest({ run, steps: {}, finished: null });
    try {
      await backend.testWorkflow(run, id, spec, input, args, perform);
    } catch (error) {
      runRef.current = null;
      setTest(null);
      setFailure(errorMessage(error));
    }
  };

  const steps = spec.steps ?? [];
  return (
    <Section
      title="Test Run"
      description="Runs the workflow as the editor holds it, saved or not, and shows what each step gave. Commands, scripts, the AI model and file writes run for real; copy, paste, notifications, open and show are only listed unless you let them happen."
    >
      <div className={styles.testForm}>
        <div className={styles.field} data-wide>
          <label htmlFor={inputId} className={styles.fieldLabel}>
            Input
          </label>
          <textarea
            id={inputId}
            className={styles.input}
            rows={2}
            value={input}
            placeholder="What the trigger would pass: copied text, the arguments, a file's path"
            onChange={(event) => setInput(event.target.value)}
          />
        </div>
        {declared.map((argument, index) => (
          <Field
            key={argument.name || index}
            label={`Argument “${argument.name}”`}
            value={args[index] ?? ""}
            placeholder={argument.placeholder ?? ""}
            onChange={(value) =>
              setArgs((current) => {
                const next = [...current];
                next[index] = value;
                return next;
              })
            }
          />
        ))}
        <div className={styles.testButtons}>
          <Check
            label="Let Copy, Paste, Notify, Open and Show Happen"
            checked={perform}
            onChange={setPerform}
          />
          {running ? (
            <Button variant="danger" onClick={() => void backend.stopWorkflowTest(test.run)}>
              Stop
            </Button>
          ) : (
            <Button
              variant="primary"
              disabled={blocked || steps.length === 0}
              onClick={() => void start()}
            >
              Run Test
            </Button>
          )}
        </div>
        {blocked && <p className={styles.fieldHint}>Fix the errors above to run a test.</p>}
        {failure && <p className={styles.failure}>{failure}</p>}
      </div>
      {test && (
        <ol className={styles.testSteps} aria-label="Test results">
          {steps.map((step, index) => {
            const state = test.steps[index];
            const status = state?.status ?? (test.finished ? null : undefined);
            return (
              // biome-ignore lint/suspicious/noArrayIndexKey: results follow the steps' places.
              <li key={index} className={styles.testStep} data-status={status ?? "pending"}>
                <div className={styles.testStepHead}>
                  <span className={styles.testMark} aria-hidden="true">
                    {status ? STEP_MARKS[status] : "○"}
                  </span>
                  <span className={styles.testLabel}>
                    {index + 1}. {step.name || stepTypeLabel(step.type)}
                  </span>
                  <span className={styles.testMeta}>
                    {state?.record
                      ? `${formatDuration(state.record.millis)} · ${state.record.outputChars} characters`
                      : status === "running"
                        ? "Running…"
                        : test.finished
                          ? "Did not run"
                          : "Waiting"}
                  </span>
                </div>
                {state?.record?.error && <p className={styles.failure}>{state.record.error}</p>}
                {state?.effects.map((effect, at) => (
                  // biome-ignore lint/suspicious/noArrayIndexKey: effects come in order and stay.
                  <p key={at} className={styles.effect}>
                    <Glyph name={effect.performed ? "check" : "info"} size={12} />
                    {effect.performed ? "Did" : "Would"} {effectVerb(effect.effect)}
                    {effect.title ? ` “${effect.title}”` : ""}:{" "}
                    <code>{effect.text || "(empty)"}</code>
                  </p>
                ))}
                {state && state.status !== "running" && state.output && (
                  <pre className={styles.output}>
                    {state.output}
                    {state.truncated ? "\n…" : ""}
                  </pre>
                )}
              </li>
            );
          })}
        </ol>
      )}
      {test?.finished && (
        <div className={styles.testResult}>
          <Tag color={STATUS_COLORS[test.finished.record.status]}>
            {STATUS_WORDS[test.finished.record.status]}
          </Tag>
          <span>
            in {formatDuration(test.finished.record.millis)}
            {test.finished.record.error ? ` — ${test.finished.record.error}` : ""}
          </span>
        </div>
      )}
    </Section>
  );
}

// Run history -----------------------------------------------------------------------------

function RecentRuns({ id, version }: { id: string; version: number }) {
  const { backend } = useSettings();
  const [runs, setRuns] = useState<RunRecord[] | null>(null);
  const [failure, setFailure] = useState<string | null>(null);

  // biome-ignore lint/correctness/useExhaustiveDependencies: `version` says when to read again.
  useEffect(() => {
    backend
      .workflowHistory(id, 20)
      .then(setRuns)
      .catch((error: unknown) => setFailure(errorMessage(error)));
  }, [backend, id, version]);

  const now = useNow();
  return (
    <Section
      title="Recent Runs"
      description="The run history keeps how each run went, step by step, never the text it handled."
    >
      {failure && <p className={styles.failure}>{failure}</p>}
      {runs?.length === 0 && <p className={styles.emptyCard}>No runs yet.</p>}
      {runs && runs.length > 0 && (
        <>
          <ul className={styles.runs} aria-label="Recent runs">
            {runs.map((run) => (
              <li key={`${run.started ?? 0}-${run.test}`} className={styles.run}>
                <Tag color={STATUS_COLORS[run.status]}>{STATUS_WORDS[run.status]}</Tag>
                <span
                  className={styles.runWhen}
                  title={new Date(run.started ?? 0).toLocaleString()}
                >
                  {timeAgo(run.started, now)}
                </span>
                <span className={styles.runDetail}>
                  {run.test
                    ? "Test run"
                    : run.trigger
                      ? triggerTypeLabel(run.trigger)
                      : "Run by hand"}
                  {" · "}
                  {formatDuration(run.millis)}
                  {run.error ? ` · ${run.error}` : ""}
                </span>
              </li>
            ))}
          </ul>
          <SettingRow id="workflow-history-clear" label="Clear This Workflow's History">
            <Button
              variant="quiet"
              onClick={() =>
                void backend
                  .clearWorkflowHistory(id)
                  .then(() => setRuns([]))
                  .catch((error: unknown) => setFailure(errorMessage(error)))
              }
            >
              Clear
            </Button>
          </SettingRow>
        </>
      )}
    </Section>
  );
}
