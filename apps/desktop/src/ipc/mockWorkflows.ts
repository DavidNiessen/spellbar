import type { SettingsBackend } from "../settings/backend";
import type {
  RunRecord,
  StepRecord,
  StepSpec,
  WorkflowDocument,
  WorkflowProblem,
  WorkflowSpec,
  WorkflowSummary,
  WorkflowTarget,
  WorkflowTestEvent,
} from "../settings/types";
import { MOCK_NOW } from "./mockPrivacy";

const FOLDER = "/home/ada/.config/spellbar/workflows";
const MINUTE = 60_000;

/** The text step's operations, as the main process lists them. */
export const MOCK_TEXT_OPS = [
  "trim",
  "upper",
  "lower",
  "title",
  "slug",
  "sort-lines",
  "unique-lines",
  "reverse-lines",
  "remove-empty-lines",
  "count",
  "url-encode",
  "url-decode",
  "base64-encode",
  "base64-decode",
  "json-pretty",
  "json-minify",
  "first-line",
  "last-line",
];

/** The example workflows of the mock: those of `examples/workflows`. */
function mockWorkflows(): Record<string, WorkflowSpec> {
  return {
    "translate-selection": {
      name: "Clean Up and Translate",
      description: "Tidy the text you type and ask the AI model for a German version",
      icon: "🌍",
      triggers: [
        {
          type: "keyword",
          keyword: "tr",
          arguments: [{ name: "text", placeholder: "Text to translate" }],
        },
        { type: "hotkey", hotkey: "mod+shift+t" },
      ],
      steps: [
        {
          type: "text",
          id: "clean",
          name: "Tidy the text",
          op: "trim",
          input: "{{arguments.text}}",
        },
        {
          type: "ai",
          id: "german",
          name: "Translate",
          prompt: "Translate into German, answer with the translation only:\n\n{{steps.clean}}",
        },
        { type: "show", title: "German", text: "{{steps.german}}" },
      ],
    },
    "daily-standup": {
      name: "Standup Notes",
      description: "Every weekday at 9:00, start a notes file from yesterday's commits",
      icon: "📝",
      triggers: [{ type: "schedule", at: "09:00", days: ["mon", "tue", "wed", "thu", "fri"] }],
      steps: [
        {
          type: "script",
          id: "commits",
          shell: "git -C ~/code/spellbar log --since=yesterday --pretty='- %s'",
        },
        {
          type: "condition",
          condition: { op: "not-empty" },
          otherwise: "stop",
        },
        {
          type: "write-file",
          path: "~/Notes/standup-{{date}}.md",
          text: "# Standup {{date}}\n\n{{steps.commits}}\n",
        },
        { type: "notify", title: "Standup notes ready", text: "{{steps.commits | first-line}}" },
      ],
    },
    "link-cleaner": {
      name: "Clean Copied Links",
      description: "Drop tracking parameters from links as you copy them",
      icon: "glyph:link",
      enabled: false,
      triggers: [{ type: "clipboard", pattern: "^https?://\\S+[?&]utm_" }],
      steps: [
        { type: "regex", pattern: "[?&]utm_[^&#]*", mode: "replace", replace: "" },
        { type: "copy" },
        { type: "hud", text: "Link cleaned" },
      ],
    },
    "invoice-inbox": {
      name: "File Invoices",
      icon: "🧾",
      triggers: [
        { type: "file", folder: "~/Downloads", pattern: "invoice*.pdf", events: ["created"] },
      ],
      // A typo the editor points out: the placeholder is not closed.
      steps: [{ type: "open", target: "{{trigger.path}" }],
    },
  };
}

/** A few checks the main process makes, enough for the preview and tests. */
export function mockProblems(spec: WorkflowSpec): WorkflowProblem[] {
  const problems: WorkflowProblem[] = [];
  const error = (message: string, at: { trigger?: number; step?: number } = {}) =>
    problems.push({
      severity: "error",
      trigger: at.trigger ?? null,
      step: at.step ?? null,
      message,
    });
  if (!spec.name?.trim()) error("Give the workflow a name");
  if (!spec.triggers?.length) {
    problems.push({
      severity: "warning",
      trigger: null,
      step: null,
      message: "Nothing starts it: add a trigger, or run it from the editor",
    });
  }
  (spec.triggers ?? []).forEach((trigger, index) => {
    if (trigger.type === "hotkey" && !trigger.hotkey?.trim())
      error("A hotkey trigger needs a hotkey, such as mod+shift+k", { trigger: index });
    if (trigger.type === "file" && !trigger.folder?.trim())
      error("A file trigger needs a folder", { trigger: index });
  });
  if (!spec.steps?.length) error("Add a step");
  (spec.steps ?? []).forEach((step, index) => {
    for (const text of [step.text, step.target, step.input, step.prompt, step.path]) {
      if (text && text.split("{{").length !== text.split("}}").length)
        error("A placeholder is not closed: “{{” without “}}”", { step: index });
    }
    if (step.type === "command" && !step.command?.includes(":"))
      error("A command step needs a command ID, such as clipboard:history", { step: index });
    if (step.type === "script" && !step.shell?.trim() && !step.path?.trim())
      error("A script step needs a script file or a shell command", { step: index });
    if (step.type === "ai" && !step.prompt?.trim())
      error("An AI step needs a prompt", { step: index });
  });
  return problems;
}

/** The text of a workflow file, close enough to what the main process writes. */
function toToml(spec: WorkflowSpec): string {
  const value = (v: unknown): string =>
    typeof v === "string"
      ? JSON.stringify(v)
      : Array.isArray(v)
        ? `[${v.map(value).join(", ")}]`
        : typeof v === "object" && v
          ? `{ ${Object.entries(v)
              .filter(([, inner]) => inner !== "" && inner !== false)
              .map(([key, inner]) => `${key} = ${value(inner)}`)
              .join(", ")} }`
          : String(v);
  const table = (fields: object) =>
    Object.entries(fields)
      .filter(
        ([, v]) => v !== undefined && v !== "" && v !== false && !(Array.isArray(v) && !v.length),
      )
      .map(([key, v]) => `${key} = ${value(v)}`)
      .join("\n");
  const { triggers = [], steps = [], ...top } = spec;
  return [
    table({ ...top, enabled: spec.enabled === false ? false : undefined }),
    ...triggers.map((trigger) => `\n[[triggers]]\n${table(trigger)}`),
    ...steps.map((step) => `\n[[steps]]\n${table(step)}`),
  ].join("\n");
}

const slug = (name: string) =>
  name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "") || "workflow";

/** What a step gives in the mock's test runs. */
function mockOutput(step: StepSpec, input: string, outputs: Record<string, string>): string {
  const render = (text: string) =>
    text.replace(/\{\{\s*([^}|]+?)\s*(\|[^}]*)?\}\}/g, (_, name: string) => {
      if (name === "input" || name === "output") return input;
      if (name.startsWith("steps.")) return outputs[name.slice(6)] ?? "";
      if (name.startsWith("arguments.")) return input;
      if (name === "date") return "2026-12-12";
      return "";
    });
  const source = step.input ? render(step.input) : input;
  switch (step.type) {
    case "template":
      return render(step.text ?? "");
    case "text":
      if (step.op === "upper") return source.toUpperCase();
      if (step.op === "lower") return source.toLowerCase();
      return source.trim();
    case "ai":
      return `Übersetzung: ${source}`;
    case "script":
      return "- Add workflow editor\n- Fix the clipboard watch";
    case "regex":
      return step.mode === "replace"
        ? source.replace(new RegExp(step.pattern ?? "", "g"), step.replace ?? "")
        : source;
    default:
      return step.text ? render(step.text) : source;
  }
}

/** The workflows of the settings preview and tests: files, checks and test runs in memory. */
export function createMockWorkflows(wait: () => Promise<void>): Pick<
  SettingsBackend,
  | "workflowsList"
  | "workflowsMeta"
  | "workflow"
  | "checkWorkflow"
  | "saveWorkflow"
  | "saveWorkflowSource"
  | "createWorkflow"
  | "deleteWorkflow"
  | "setWorkflowEnabled"
  | "stopWorkflow"
  | "testWorkflow"
  | "stopWorkflowTest"
  | "workflowHistory"
  | "clearWorkflowHistory"
  | "revealWorkflow"
  | "takeWorkflowTarget"
  | "onWorkflowsChanged"
  | "onShowWorkflow"
  | "onWorkflowTest"
> & {
  /** Simulates Edit Workflow in the bar. */
  showWorkflow(id: string | null): void;
} {
  const specs = mockWorkflows();
  let history: RunRecord[] = [
    {
      workflow: "translate-selection",
      name: "Clean Up and Translate",
      trigger: "keyword",
      started: MOCK_NOW - 12 * MINUTE,
      millis: 1840,
      status: "succeeded",
      error: null,
      steps: [],
      test: false,
    },
    {
      workflow: "daily-standup",
      name: "Standup Notes",
      trigger: "schedule",
      started: MOCK_NOW - 30 * MINUTE,
      millis: 420,
      status: "failed",
      error: "commits: git exited with status 128",
      steps: [],
      test: false,
    },
  ];
  let target: WorkflowTarget | null = null;
  const changeListeners = new Set<() => void>();
  const showListeners = new Set<() => void>();
  const testListeners = new Set<(event: WorkflowTestEvent) => void>();
  const stopped = new Set<number>();
  const listen = <T>(set: Set<T>, listener: T) => {
    set.add(listener);
    return () => {
      set.delete(listener);
    };
  };
  const changed = () => {
    for (const listener of changeListeners) listener();
  };
  const document = (id: string): WorkflowDocument => {
    const spec = specs[id];
    if (!spec) throw { kind: "notFound", message: `There is no workflow “${id}”` };
    return {
      id,
      path: `${FOLDER}/${id}.toml`,
      source: toToml(spec),
      // The mock keeps what the editor sent; the main process fills in the defaults.
      spec: structuredClone(spec) as WorkflowDocument["spec"],
      problems: mockProblems(spec),
    };
  };
  const summary = (id: string, spec: WorkflowSpec): WorkflowSummary => {
    const problems = mockProblems(spec);
    const last = history.find((record) => record.workflow === id && !record.test);
    return {
      id,
      name: spec.name || id,
      description: spec.description ?? "",
      icon: spec.icon ?? "",
      enabled: spec.enabled !== false,
      readable: true,
      triggers: (spec.triggers ?? []).map((trigger) => trigger.type ?? "keyword"),
      errors: problems.filter((problem) => problem.severity === "error").length,
      warnings: problems.filter((problem) => problem.severity === "warning").length,
      running: false,
      lastRun: last ? { started: last.started, status: last.status, error: last.error } : null,
      nextRun: spec.triggers?.some((trigger) => trigger.type === "schedule")
        ? MOCK_NOW + 23 * 60 * MINUTE + 30 * MINUTE
        : null,
    };
  };
  const emit = (event: WorkflowTestEvent) => {
    for (const listener of testListeners) listener(event);
  };

  return {
    async workflowsList() {
      await wait();
      return {
        folder: FOLDER,
        workflows: Object.entries(specs)
          .map(([id, spec]) => summary(id, spec))
          .sort((a, b) => a.name.toLowerCase().localeCompare(b.name.toLowerCase())),
      };
    },
    async workflowsMeta() {
      return { textOps: MOCK_TEXT_OPS, modKey: "Ctrl" };
    },
    async workflow(id) {
      await wait();
      return document(id);
    },
    async checkWorkflow(spec) {
      return mockProblems(spec);
    },
    async saveWorkflow(id, spec) {
      await wait();
      specs[id] = structuredClone(spec);
      queueMicrotask(changed);
      return document(id);
    },
    async saveWorkflowSource(id, source) {
      await wait();
      const name = /^name = "(.*)"$/m.exec(source)?.[1];
      if (!name) throw { kind: "failed", message: "missing field `name`" };
      specs[id] = { ...(specs[id] ?? { steps: [] }), name };
      queueMicrotask(changed);
      return { ...document(id), source };
    },
    async createWorkflow(name) {
      await wait();
      let id = slug(name);
      for (let n = 2; specs[id]; n++) id = `${slug(name)}-${n}`;
      specs[id] = {
        name,
        triggers: [{ type: "keyword", keyword: "" }],
        steps: [{ type: "template", text: "Hello from {{workflow.name}}" }, { type: "hud" }],
      };
      queueMicrotask(changed);
      return document(id);
    },
    async deleteWorkflow(id) {
      await wait();
      delete specs[id];
      queueMicrotask(changed);
    },
    async setWorkflowEnabled(id, enabled) {
      await wait();
      const spec = specs[id];
      if (spec) spec.enabled = enabled;
      queueMicrotask(changed);
    },
    async stopWorkflow() {
      await wait();
    },
    async testWorkflow(run, id, spec, input, args, perform) {
      await wait();
      const problems = mockProblems(spec).filter((problem) => problem.severity === "error");
      if (problems.length) {
        throw { kind: "invalidArgument", message: problems.map((p) => p.message).join("\n") };
      }
      const steps = spec.steps ?? [];
      const outputs: Record<string, string> = {};
      const records: StepRecord[] = [];
      let current = input || args.filter(Boolean).join(" ");
      const started = Date.now();
      void (async () => {
        for (const [index, step] of steps.entries()) {
          if (stopped.has(run)) break;
          emit({ run, update: { kind: "stepStarted", index } });
          await wait();
          const output = mockOutput(step, current, outputs);
          const stepId = step.id || `step${index + 1}`;
          outputs[stepId] = output;
          const record: StepRecord = {
            id: stepId,
            label: step.name || stepId,
            kind: step.type ?? "template",
            status: "succeeded",
            error: null,
            millis: 3 + index * 4,
            outputChars: output.length,
            target: null,
          };
          records.push(record);
          if (["copy", "paste", "notify", "hud", "open", "show"].includes(step.type ?? "")) {
            emit({
              run,
              update: {
                kind: "effect",
                index,
                effect: step.type ?? "",
                title: step.title ?? "",
                text: step.type === "open" ? (step.target ?? output) : output,
                performed: perform,
              },
            });
          }
          emit({ run, update: { kind: "stepFinished", index, record, output, truncated: false } });
          current = output;
        }
        const cancelled = stopped.delete(run);
        const record: RunRecord = {
          workflow: id,
          name: spec.name ?? "",
          trigger: spec.triggers?.[0]?.type ?? null,
          started,
          millis: Date.now() - started,
          status: cancelled ? "cancelled" : "succeeded",
          error: null,
          steps: records,
          test: true,
        };
        history = [record, ...history];
        emit({ run, update: { kind: "finished", record, output: current, truncated: false } });
        changed();
      })();
    },
    async stopWorkflowTest(run) {
      stopped.add(run);
    },
    async workflowHistory(id, limit) {
      await wait();
      return history.filter((record) => id === null || record.workflow === id).slice(0, limit);
    },
    async clearWorkflowHistory(id) {
      await wait();
      history = history.filter((record) => id !== null && record.workflow !== id);
      changed();
    },
    async revealWorkflow() {
      await wait();
    },
    async takeWorkflowTarget() {
      const taken = target;
      target = null;
      return taken;
    },
    onWorkflowsChanged: (listener) => listen(changeListeners, listener),
    onShowWorkflow: (listener) => listen(showListeners, listener),
    onWorkflowTest: (listener) => listen(testListeners, listener),
    showWorkflow(id) {
      target = { id };
      for (const listener of showListeners) listener();
    },
  };
}
