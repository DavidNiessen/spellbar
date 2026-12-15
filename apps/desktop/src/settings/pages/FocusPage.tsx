import { X } from "lucide-react";
import { type KeyboardEvent, useCallback, useEffect, useId, useState } from "react";
import { errorMessage } from "../../ipc/backend";
import { AppPicker } from "../AppPicker";
import { useSettings } from "../context";
import {
  Button,
  ConfirmDialog,
  describedBy,
  NumberField,
  Path,
  rowAnchor,
  Section,
  Segmented,
  Select,
  SettingRow,
  Switch,
} from "../controls";
import type { BlockedApps, FocusCategory, FocusMode, FocusPreset, FocusPresets } from "../types";
import { useField } from "../useField";
import aiStyles from "./AiPage.module.css";
import styles from "./pages.module.css";

/** The longest session, as the main process allows. */
const MAX_MINUTES = 720;

const BLOCKED_APPS: { value: BlockedApps; label: string }[] = [
  { value: "minimize", label: "Minimize" },
  { value: "quit", label: "Quit" },
  { value: "warn", label: "Only Remind" },
];

const BLOCKED_APPS_HINTS: Record<BlockedApps, string> = {
  minimize:
    "A blocked app's window is minimized as it comes to the front, and the focus bar offers to quit it.",
  quit: "A blocked app is asked to quit as it comes to the front. Unsaved work prompts as usual.",
  warn: "The focus bar only reminds you of your goal; nothing is minimized or quit.",
};

const MODES: { value: FocusMode; label: string }[] = [
  { value: "block", label: "Block What's Listed" },
  { value: "allow", label: "Allow Only What's Listed" },
];

/** Focus sessions (FOCUS-1): length, preset, what happens to distractions, and the presets. */
export function FocusPage() {
  const { backend, settings } = useSettings();
  const minutes = useField("focus.default-minutes");
  const preset = useField("focus.preset");
  const blocked = useField("focus.blocked-apps");
  const dnd = useField("focus.do-not-disturb");
  const bar = useField("focus.focus-bar");
  const [presets, setPresets] = useState<FocusPresets | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  const load = useCallback(() => {
    backend
      .focusPresets()
      .then(setPresets)
      .catch((error: unknown) => setProblem(errorMessage(error)));
  }, [backend]);
  useEffect(load, [load]);

  const focus = settings.focus;
  const presetOptions = [
    { value: "none", label: "None (only the timer)" },
    ...(presets?.presets ?? []).map((item) => ({ value: item.id, label: item.name })),
  ];
  if (!presetOptions.some((option) => option.value === focus.preset)) {
    presetOptions.push({ value: focus.preset, label: `${focus.preset} (not found)` });
  }
  const dndWorks = presets?.doNotDisturb ?? true;

  return (
    <>
      <Section
        title="Sessions"
        description="Start a session from the bar: “focus 45m write the report”, or the Start Focus Session command."
      >
        <SettingRow
          id="focus-minutes"
          label="Default Session Length"
          description="Used when a session starts without a length."
          controlId="focus-minutes-field"
          problem={minutes.problem}
          setting={minutes.key}
        >
          <NumberField
            id="focus-minutes-field"
            value={focus.defaultMinutes}
            min={1}
            max={MAX_MINUTES}
            unit="min"
            invalid={Boolean(minutes.problem)}
            describedBy={
              describedBy("focus-minutes-field", { description: true, problem: minutes.problem })[
                "aria-describedby"
              ]
            }
            onProblem={minutes.setRefused}
            onCommit={(value) => minutes.save({ setting: "focusMinutes", value })}
          />
        </SettingRow>
        <SettingRow
          id="focus-preset"
          label="Default Preset"
          description="The apps and sites a session blocks unless you pick another preset."
          controlId="focus-preset-select"
          problem={preset.problem}
          setting={preset.key}
        >
          <Select
            id="focus-preset-select"
            value={focus.preset}
            options={presetOptions}
            describedBy="focus-preset-select-description"
            onChange={(value) => void preset.save({ setting: "focusPreset", value })}
          />
        </SettingRow>
        <SettingRow
          id="focus-blocked-apps"
          label="Blocked Apps"
          description={BLOCKED_APPS_HINTS[focus.blockedApps]}
          problem={blocked.problem}
          setting={blocked.key}
        >
          <Segmented
            label="What happens to a blocked app"
            value={focus.blockedApps}
            options={BLOCKED_APPS}
            onChange={(value) => void blocked.save({ setting: "focusBlockedApps", value })}
          />
        </SettingRow>
        <SettingRow
          id="focus-dnd"
          label="Do Not Disturb"
          description={
            dndWorks
              ? "Silence notifications during sessions; the previous state comes back when a session ends."
              : "This system doesn't let apps turn on Do Not Disturb, so notifications stay as they are."
          }
          controlId="focus-dnd-switch"
          problem={dnd.problem}
          setting={dnd.key}
        >
          <Switch
            id="focus-dnd-switch"
            checked={focus.doNotDisturb && dndWorks}
            disabled={!dndWorks}
            describedBy="focus-dnd-switch-description"
            onChange={(value) => void dnd.save({ setting: "focusDoNotDisturb", value })}
          />
        </SettingRow>
        <SettingRow
          id="focus-bar"
          label="Focus Bar"
          description="A small floating bar with your goal and the time left. Without it, reminders show as a brief message."
          controlId="focus-bar-switch"
          problem={bar.problem}
          setting={bar.key}
        >
          <Switch
            id="focus-bar-switch"
            checked={focus.focusBar}
            describedBy="focus-bar-switch-description"
            onChange={(value) => void bar.save({ setting: "focusBar", value })}
          />
        </SettingRow>
      </Section>
      <PresetsSection presets={presets} problem={problem} setProblem={setProblem} onSaved={load} />
    </>
  );
}

interface Draft {
  id: string;
  name: string;
  mode: FocusMode;
  categories: string[];
  apps: string[];
  sites: string[];
}

const EMPTY_DRAFT: Draft = {
  id: "",
  name: "",
  mode: "block",
  categories: [],
  apps: [],
  sites: [],
};

/** One line about a preset: its mode and what it lists. */
export function focusPresetSummary(preset: FocusPreset, categories: FocusCategory[]): string {
  const names = preset.categories.map(
    (id) => categories.find((category) => category.id === id)?.name ?? id,
  );
  const listed = [
    ...names,
    ...(preset.apps.length
      ? [`${preset.apps.length} ${preset.apps.length === 1 ? "app" : "apps"}`]
      : []),
    ...(preset.sites.length
      ? [`${preset.sites.length} ${preset.sites.length === 1 ? "site" : "sites"}`]
      : []),
  ];
  if (!listed.length)
    return preset.mode === "allow" ? "Allows only the system's apps" : "Blocks nothing yet";
  return `${preset.mode === "allow" ? "Allows only" : "Blocks"} ${listed.join(", ")}`;
}

/** A site as presets keep it: the domain, without scheme, `www.` or path. */
export function siteDomain(text: string): string {
  return (
    text
      .trim()
      .toLowerCase()
      .replace(/^[a-z]+:\/\//, "")
      .replace(/^www\./, "")
      .split(/[/?#]/)[0]
      ?.replace(/:\d+$/, "") ?? ""
  );
}

function PresetsSection({
  presets,
  problem,
  setProblem,
  onSaved,
}: {
  presets: FocusPresets | null;
  problem: string | null;
  setProblem(problem: string | null): void;
  onSaved(): void;
}) {
  const { backend } = useSettings();
  const [draft, setDraft] = useState<Draft | null>(null);
  const [removing, setRemoving] = useState<FocusPreset | null>(null);

  const run = (action: () => Promise<unknown>, then?: () => void) => {
    setProblem(null);
    action()
      .then(() => {
        then?.();
        onSaved();
      })
      .catch((error: unknown) => setProblem(errorMessage(error)));
  };
  const save = (current: Draft) => {
    if (!current.name.trim()) {
      setProblem("Give the preset a name");
      return;
    }
    run(
      () => backend.saveFocusPreset({ ...current, name: current.name.trim() }),
      () => setDraft(null),
    );
  };

  return (
    <Section
      title="Presets"
      description="Sets of apps and sites a session blocks, or the only ones it allows. Sites are recognized by the browser's window title, so blocking them is a gentle reminder rather than a filter: nothing is blocked on the network."
    >
      <div id={rowAnchor("focus-presets")}>
        {presets?.presets.map((item) => (
          <div className={aiStyles.command} key={item.id}>
            <div className={aiStyles.modelText}>
              <span className={aiStyles.commandName}>{item.name}</span>
              <span className={aiStyles.commandPrompt}>
                {focusPresetSummary(item, presets.categories)}
              </span>
            </div>
            <div className={aiStyles.buttons}>
              <Button
                aria-label={`Edit ${item.name}`}
                onClick={() => {
                  setProblem(null);
                  setDraft({ ...item });
                }}
              >
                Edit
              </Button>
              <Button aria-label={`Remove ${item.name}`} onClick={() => setRemoving(item)}>
                Remove
              </Button>
            </div>
          </div>
        ))}
        {problem && (
          <p className={styles.problemLine} role="alert">
            {problem}
          </p>
        )}
        {draft && presets ? (
          <PresetEditor
            draft={draft}
            categories={presets.categories}
            onChange={setDraft}
            onCancel={() => {
              setDraft(null);
              setProblem(null);
            }}
            onSave={() => save(draft)}
          />
        ) : (
          <div className={aiStyles.modelsFooter}>
            <span className={styles.hint}>
              {presets?.presets.length === 0 ? "No presets yet. " : ""}
              {presets?.file && (
                <>
                  Kept in <Path path={presets.file} />
                </>
              )}
            </span>
            <Button
              variant="primary"
              disabled={!presets}
              onClick={() => {
                setProblem(null);
                setDraft({ ...EMPTY_DRAFT });
              }}
            >
              Add Preset
            </Button>
          </div>
        )}
      </div>
      {removing && (
        <ConfirmDialog
          title={`Remove “${removing.name}”?`}
          message="Sessions already running keep their rules until they end."
          confirmLabel="Remove"
          destructive
          onCancel={() => setRemoving(null)}
          onConfirm={() => {
            const id = removing.id;
            setRemoving(null);
            run(() => backend.removeFocusPreset(id));
          }}
        />
      )}
    </Section>
  );
}

function PresetEditor({
  draft,
  categories,
  onChange,
  onCancel,
  onSave,
}: {
  draft: Draft;
  categories: FocusCategory[];
  onChange(draft: Draft): void;
  onCancel(): void;
  onSave(): void;
}) {
  const { backend } = useSettings();
  const id = useId();
  const [site, setSite] = useState("");
  const [picking, setPicking] = useState(false);
  const set = <K extends keyof Draft>(key: K, value: Draft[K]) =>
    onChange({ ...draft, [key]: value });
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      onCancel();
    } else if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      onSave();
    }
  };
  const addSite = () => {
    const domain = siteDomain(site);
    if (!domain) return;
    if (!draft.sites.includes(domain)) set("sites", [...draft.sites, domain]);
    setSite("");
  };
  const toggleCategory = (category: string, on: boolean) =>
    set(
      "categories",
      on ? [...draft.categories, category] : draft.categories.filter((other) => other !== category),
    );

  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: keys bubble up from the fields; the editor only delegates Escape and ⌘Enter.
    // biome-ignore lint/a11y/noNoninteractiveElementInteractions: as above.
    <div className={aiStyles.editor} onKeyDown={onKeyDown}>
      <div className={aiStyles.fieldRow}>
        <label className={aiStyles.field} htmlFor={`${id}-name`}>
          <span>Name</span>
          <input
            id={`${id}-name`}
            className={aiStyles.input}
            value={draft.name}
            placeholder="Writing"
            // biome-ignore lint/a11y/noAutofocus: the editor opened to add or edit a preset.
            autoFocus
            onChange={(event) => set("name", event.target.value)}
          />
        </label>
      </div>
      <Segmented
        label="Mode"
        value={draft.mode}
        options={MODES}
        onChange={(value) => set("mode", value)}
      />
      <fieldset className={`${aiStyles.field} ${aiStyles.toolsField}`}>
        <legend>Categories</legend>
        <div className={aiStyles.toolChecks}>
          {categories.map((category) => (
            <label
              key={category.id}
              className={aiStyles.toolCheck}
              title={[...category.apps, ...category.sites].join(", ")}
            >
              <input
                type="checkbox"
                checked={draft.categories.includes(category.id)}
                onChange={(event) => toggleCategory(category.id, event.target.checked)}
              />
              {category.name}
            </label>
          ))}
        </div>
      </fieldset>
      <div className={aiStyles.field}>
        <span id={`${id}-apps`}>Apps</span>
        <ul className={styles.chips} aria-labelledby={`${id}-apps`}>
          {draft.apps.map((app) => (
            <li key={app} className={styles.chip}>
              {app}
              <button
                type="button"
                className={styles.chipRemove}
                aria-label={`Remove ${app}`}
                onClick={() =>
                  set(
                    "apps",
                    draft.apps.filter((other) => other !== app),
                  )
                }
              >
                <X size={12} aria-hidden="true" />
              </button>
            </li>
          ))}
          <li>
            <Button onClick={() => setPicking(true)}>Add App…</Button>
          </li>
        </ul>
      </div>
      <div className={aiStyles.field}>
        <label htmlFor={`${id}-site`}>Sites</label>
        {draft.sites.length > 0 && (
          <ul className={styles.chips} aria-label="Sites">
            {draft.sites.map((domain) => (
              <li key={domain} className={styles.chip}>
                {domain}
                <button
                  type="button"
                  className={styles.chipRemove}
                  aria-label={`Remove ${domain}`}
                  onClick={() =>
                    set(
                      "sites",
                      draft.sites.filter((other) => other !== domain),
                    )
                  }
                >
                  <X size={12} aria-hidden="true" />
                </button>
              </li>
            ))}
          </ul>
        )}
        <div className={styles.buttonRow}>
          <input
            id={`${id}-site`}
            className={aiStyles.input}
            value={site}
            placeholder="youtube.com"
            onChange={(event) => setSite(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter" && !event.metaKey && !event.ctrlKey) {
                event.preventDefault();
                addSite();
              }
            }}
          />
          <Button onClick={addSite} disabled={!siteDomain(site)}>
            Add Site
          </Button>
        </div>
      </div>
      <div className={aiStyles.buttons}>
        <Button onClick={onCancel}>Cancel</Button>
        <Button variant="primary" onClick={onSave}>
          {draft.id ? "Save" : "Add Preset"}
        </Button>
      </div>
      {picking && (
        <AppPicker
          title="Add an App"
          confirmLabel="Add"
          excluded={draft.apps}
          onPick={(value) => {
            setPicking(false);
            // Presets keep the app's name: windows report it on every system, unlike the
            // launcher's ID for it (a .desktop file, a bundle ID).
            void backend
              .installedApps()
              .then((apps) => apps.find((app) => app.value === value)?.name ?? value)
              .catch(() => value)
              .then((name) => {
                if (!draft.apps.includes(name)) set("apps", [...draft.apps, name]);
              });
          }}
          onCancel={() => setPicking(false)}
        />
      )}
    </div>
  );
}
