import {
  APPEARANCES,
  type Appearance,
  COLOR_ROLES,
  type ColorRole,
  type ContrastResult,
  contrastResults,
  formatRatio,
  LIMITS,
  parseColor,
  REQUIRED_ROLES,
  ROLE_INFO,
  resolvePalette,
  type ThemeFile,
  themeAppearances,
  toCss,
  toHex,
  withAlpha,
} from "@spellbar/ui";
import { ChevronLeft, Pipette, RotateCcw } from "lucide-react";
import { type ReactNode, useEffect, useId, useMemo, useState } from "react";
import { errorMessage } from "../../ipc/backend";
import { displayPath } from "../../paths";
import { useSettings } from "../context";
import { Banner, Button, Section, Segmented, SettingRow, Switch } from "../controls";
import type { SubmissionWritten } from "../types";
import {
  changelogFor,
  isThemeId,
  problemsOf,
  readmeFor,
  setAppearance,
  setColor,
  themeText,
} from "./editing";
import { SubmissionDialog } from "./SubmissionDialog";
import { ScaledStage } from "./ThemeCard";
import { ThemePreview } from "./ThemePreview";
import styles from "./themes.module.css";

/** The appearance windows show for the Light and Dark setting: a preview starts there. */
export function preferredAppearance(setting: string): Appearance {
  if (setting === "light" || setting === "dark") return setting;
  return window.matchMedia?.("(prefers-color-scheme: light)").matches ? "light" : "dark";
}

/** The natural size of the editor's preview: the bar and a form side by side. */
export const PREVIEW_SIZE = { width: 1120, height: 520 } as const;

const GROUND_NAMES: Record<string, string> = {
  panel: "panel",
  surfaceRaised: "raised",
  selection: "selection",
  accent: "accent",
};

/** The contrast chips of one role: each pair it is checked in, with its ratio. */
function Contrasts({ results }: { results: ContrastResult[] }) {
  if (results.length === 0) return null;
  return (
    <span className={styles.contrasts}>
      {results.map((result) => (
        <span
          key={`${result.role}-${result.ground}`}
          className={styles.contrast}
          data-level={result.level}
          title={
            result.level === "pass"
              ? `Meets ${formatRatio(result.target)} on the ${GROUND_NAMES[result.ground]}`
              : `Needs ${formatRatio(result.target)} on the ${GROUND_NAMES[result.ground]}`
          }
        >
          {result.level === "pass" ? "✓" : result.level === "error" ? "✕" : "!"} on{" "}
          {GROUND_NAMES[result.ground]} {formatRatio(result.ratio)}
        </span>
      ))}
    </span>
  );
}

interface ColorRowProps {
  role: ColorRole;
  value: string | undefined;
  /** The color the role resolves to, derived when `value` is empty. */
  shown: string;
  results: ContrastResult[];
  onChange(value: string): void;
  onPick(): void;
}

/** One color: a swatch with the system's picker, the value as text, pick from screen, reset. */
function ColorRow({ role, value, shown, results, onChange, onPick }: ColorRowProps) {
  const id = useId();
  const [text, setText] = useState(value ?? "");
  useEffect(() => setText(value ?? ""), [value]);
  const required = REQUIRED_ROLES.includes(role);
  const invalid = text.trim() !== "" && parseColor(text) === null;
  const commit = () => {
    if (invalid || text.trim() === (value ?? "")) return;
    if (!text.trim() && required) {
      setText(value ?? "");
      return;
    }
    onChange(text.trim());
  };
  const info = ROLE_INFO[role];
  const color = parseColor(shown);
  return (
    <div className={styles.colorRow}>
      <span className={styles.colorLabel}>
        <label htmlFor={id}>{info.label}</label>
        <span>{info.description}</span>
      </span>
      <span className={styles.colorControl}>
        <span className={styles.swatch}>
          <span style={{ background: shown }} />
          <input
            type="color"
            aria-label={`${info.label}: choose a color`}
            value={color ? toHex({ ...color, a: 1 }) : "#000000"}
            onChange={(event) => {
              const picked = parseColor(event.target.value);
              if (!picked) return;
              onChange(toCss(withAlpha(picked, color?.a ?? 1)));
            }}
          />
        </span>
        <input
          id={id}
          className={styles.colorText}
          value={text}
          placeholder={shown}
          data-derived={value ? undefined : ""}
          aria-invalid={invalid}
          spellCheck={false}
          autoComplete="off"
          onChange={(event) => setText(event.target.value)}
          onBlur={commit}
          onKeyDown={(event) => {
            if (event.key === "Enter") commit();
            if (event.key === "Escape" && text !== (value ?? "")) {
              event.stopPropagation();
              setText(value ?? "");
            }
          }}
        />
        <button
          type="button"
          className={styles.iconButton}
          aria-label={`${info.label}: pick from the screen`}
          title="Pick from the screen"
          onClick={onPick}
        >
          <Pipette size={15} aria-hidden="true" />
        </button>
        <button
          type="button"
          className={styles.iconButton}
          aria-label={`${info.label}: work it out from the other colors`}
          title="Work it out from the other colors"
          disabled={required || !value}
          onClick={() => onChange("")}
        >
          <RotateCcw size={15} aria-hidden="true" />
        </button>
      </span>
      <Contrasts results={results} />
    </div>
  );
}

function Slider({
  id,
  value,
  min,
  max,
  step = 1,
  format,
  onChange,
}: {
  id: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  format(value: number): string;
  onChange(value: number): void;
}) {
  return (
    <span className={styles.slider}>
      <input
        id={id}
        type="range"
        min={min}
        max={max}
        step={step}
        value={value}
        onChange={(event) => onChange(Number(event.target.value))}
      />
      <output htmlFor={id}>{format(value)}</output>
    </span>
  );
}

function TextRow({
  id,
  label,
  description,
  value,
  problem,
  onChange,
  maxLength,
}: {
  id: string;
  label: string;
  description?: ReactNode;
  value: string;
  problem?: string | null;
  maxLength?: number;
  onChange(value: string): void;
}) {
  const controlId = `theme-${id}`;
  return (
    <SettingRow
      id={`theme-${id}`}
      label={label}
      description={description}
      controlId={controlId}
      problem={problem ?? null}
    >
      <input
        id={controlId}
        className={styles.field}
        style={{ width: 220 }}
        value={value}
        maxLength={maxLength}
        spellCheck={false}
        aria-invalid={problem ? true : undefined}
        onChange={(event) => onChange(event.target.value)}
      />
    </SettingRow>
  );
}

export interface ThemeEditorProps {
  /** The theme as it starts. */
  initial: ThemeFile;
  /** The ID it is saved under, `null` for a theme not saved yet. */
  savedId: string | null;
  /** IDs other themes have. */
  taken: ReadonlySet<string>;
  onClose(): void;
}

/**
 * The theme editor (EXT-10): every color of each appearance with its contrast, the shape and
 * type settings, and a live preview of the bar and a form with toasts. Themes are saved to the
 * user's themes folder, where windows pick them up at once.
 */
export function ThemeEditor({ initial, savedId, taken, onClose }: ThemeEditorProps) {
  const { backend, platform, settings, update } = useSettings();
  const [theme, setTheme] = useState(initial);
  const [saved, setSaved] = useState<{ id: string | null; text: string }>({
    id: savedId,
    text: savedId ? themeText(initial) : "",
  });
  const appearances = themeAppearances(theme);
  const preferred = preferredAppearance(settings.appearance.theme);
  const [appearance, setShownAppearance] = useState<Appearance>(
    appearances.includes(preferred) ? preferred : (appearances[0] ?? "dark"),
  );
  const shownAppearance = appearances.includes(appearance)
    ? appearance
    : (appearances[0] ?? "dark");
  const [status, setStatus] = useState<{ tone: "info" | "danger"; text: string } | null>(null);
  const [submitting, setSubmitting] = useState(false);

  const problems = useMemo(() => problemsOf(theme), [theme]);
  const errors = problems.filter((problem) => problem.severity === "error");
  const contrasts = useMemo(
    () => contrastResults(theme, shownAppearance),
    [theme, shownAppearance],
  );
  const palette = theme.colors[shownAppearance] ?? {};
  const resolved = useMemo(
    () => resolvePalette(palette, shownAppearance),
    [palette, shownAppearance],
  );
  const text = themeText(theme);
  const dirty = text !== saved.text;
  const idTaken = theme.id !== saved.id && taken.has(theme.id);
  const idProblem = !isThemeId(theme.id)
    ? "Lowercase words joined by dots, such as me.ocean"
    : theme.id.startsWith("spellbar.")
      ? "IDs starting with spellbar. are for themes that ship with Spellbar"
      : idTaken
        ? "Another theme has this ID"
        : null;
  const canSave = errors.length === 0 && idProblem === null;

  const change = (next: Partial<ThemeFile>) => setTheme((current) => ({ ...current, ...next }));
  /** Sets an optional field, or leaves it out of the file. */
  const optional = <K extends keyof ThemeFile>(key: K, value: ThemeFile[K] | undefined) =>
    setTheme((current) => {
      const next = { ...current };
      if (value === undefined) delete next[key];
      else next[key] = value;
      return next;
    });

  const save = async (use: boolean) => {
    setStatus(null);
    try {
      const file = await backend.saveTheme(text, saved.id);
      setSaved({ id: file.id, text });
      if (use) {
        const reason = await update({ setting: "themeId", value: file.id });
        if (reason) throw new Error(reason);
      }
      setStatus({
        tone: "info",
        text: use ? `Saved and in use` : `Saved to ${displayPath(file.path)}`,
      });
    } catch (error) {
      setStatus({ tone: "danger", text: errorMessage(error) });
    }
  };

  const exportFile = async () => {
    setStatus(null);
    try {
      const path = await backend.exportTheme(text, `${theme.id}.json`);
      if (path) setStatus({ tone: "info", text: `Exported to ${path}` });
    } catch (error) {
      setStatus({ tone: "danger", text: errorMessage(error) });
    }
  };

  const pick = async (role: ColorRole) => {
    try {
      const picked = await backend.pickScreenColor();
      if (picked) setTheme((current) => setColor(current, shownAppearance, role, picked));
    } catch (error) {
      setStatus({ tone: "danger", text: errorMessage(error) });
    }
  };

  const radius = { panel: theme.radius?.panel ?? 14, control: theme.radius?.control ?? 8 };

  return (
    <div className={styles.editor}>
      <div className={styles.editorHeader}>
        <Button variant="quiet" onClick={onClose} aria-label="Back to themes">
          <ChevronLeft size={15} aria-hidden="true" /> Themes
        </Button>
        <h2>{theme.name || "Untitled Theme"}</h2>
        <span className={styles.editorButtons}>
          <Button onClick={() => void exportFile()} disabled={!canSave}>
            Export…
          </Button>
          <Button onClick={() => setSubmitting(true)} disabled={!canSave}>
            Prepare for Submission…
          </Button>
          <Button onClick={() => void save(false)} disabled={!canSave || !dirty}>
            Save
          </Button>
          <Button
            variant="primary"
            onClick={() => void save(true)}
            disabled={!canSave || (!dirty && settings.appearance.themeId === saved.id)}
          >
            Save and Use
          </Button>
        </span>
      </div>
      {status ? <Banner tone={status.tone}>{status.text}</Banner> : null}
      <div className={styles.editorLayout}>
        <div className={styles.editorPreview}>
          <div className={styles.previewControls}>
            <Segmented
              label="Preview appearance"
              value={shownAppearance}
              options={appearances.map((value) => ({
                value,
                label: value === "light" ? "Light" : "Dark",
                glyph: value === "light" ? "palette" : "moon",
              }))}
              onChange={(value) => setShownAppearance(value as Appearance)}
            />
            <span className={styles.badge}>
              {errors.length
                ? `${errors.length} problem${errors.length === 1 ? "" : "s"}`
                : problems.length
                  ? `${problems.length} warning${problems.length === 1 ? "" : "s"}`
                  : "Meets WCAG AA"}
            </span>
          </div>
          <ScaledStage width={PREVIEW_SIZE.width} height={PREVIEW_SIZE.height} maxHeight={250}>
            <ThemePreview theme={theme} appearance={shownAppearance} platform={platform} />
          </ScaledStage>
        </div>
        <div className={styles.editorControls}>
          {problems.length ? (
            <Section title="Problems">
              <ul className={styles.problems} aria-label="Problems">
                {problems.map((problem) => (
                  <li key={`${problem.path}:${problem.message}`} data-severity={problem.severity}>
                    {problem.message}
                  </li>
                ))}
              </ul>
            </Section>
          ) : null}
          <Section title="Details">
            <TextRow
              id="name"
              label="Name"
              value={theme.name}
              maxLength={LIMITS.nameLength}
              onChange={(name) => change({ name })}
            />
            <TextRow
              id="id"
              label="ID"
              description="Your own prefix and a name, such as me.ocean."
              value={theme.id}
              problem={idProblem}
              onChange={(id) => change({ id: id.trim().toLowerCase() })}
            />
            <TextRow
              id="version"
              label="Version"
              value={theme.version}
              onChange={(version) => change({ version })}
            />
            <TextRow
              id="author"
              label="Author"
              value={theme.author}
              onChange={(author) => change({ author })}
            />
            <TextRow
              id="description"
              label="Description"
              value={theme.description ?? ""}
              maxLength={LIMITS.descriptionLength}
              onChange={(description) => optional("description", description || undefined)}
            />
          </Section>
          <Section
            title="Appearances"
            description="A theme with one appearance shows it whether the system is light or dark."
          >
            {APPEARANCES.map((value) => (
              <SettingRow
                key={value}
                id={`theme-${value}`}
                label={value === "light" ? "Light" : "Dark"}
                controlId={`theme-appearance-${value}`}
              >
                <Switch
                  id={`theme-appearance-${value}`}
                  checked={appearances.includes(value)}
                  disabled={appearances.length === 1 && appearances.includes(value)}
                  onChange={(on) => {
                    setTheme((current) => setAppearance(current, value, on));
                    if (on) setShownAppearance(value);
                  }}
                />
              </SettingRow>
            ))}
          </Section>
          <Section
            title={`Colors: ${shownAppearance === "light" ? "Light" : "Dark"}`}
            description="Any CSS hex or rgb() color. Leave a color empty to work it out from the panel, text and accent. Contrast is measured as people see it, over the panel."
          >
            {COLOR_ROLES.map((role) => (
              <ColorRow
                key={`${shownAppearance}-${role}`}
                role={role}
                value={palette[role]}
                shown={resolved ? toCss(resolved[role]) : ""}
                results={contrasts.filter((result) => result.role === role)}
                onChange={(value) =>
                  setTheme((current) => setColor(current, shownAppearance, role, value))
                }
                onPick={() => void pick(role)}
              />
            ))}
          </Section>
          <Section title="Shape and Type">
            <SettingRow
              id="theme-panel-radius"
              label="Panel Corners"
              controlId="theme-panel-radius"
            >
              <Slider
                id="theme-panel-radius"
                value={radius.panel}
                min={LIMITS.panelRadius.min}
                max={LIMITS.panelRadius.max}
                format={(value) => `${value} px`}
                onChange={(panel) => change({ radius: { ...radius, panel } })}
              />
            </SettingRow>
            <SettingRow
              id="theme-control-radius"
              label="Control Corners"
              controlId="theme-control-radius"
            >
              <Slider
                id="theme-control-radius"
                value={radius.control}
                min={LIMITS.controlRadius.min}
                max={LIMITS.controlRadius.max}
                format={(value) => `${value} px`}
                onChange={(control) => change({ radius: { ...radius, control } })}
              />
            </SettingRow>
            <SettingRow id="theme-font-size" label="Text Size" controlId="theme-font-size">
              <Slider
                id="theme-font-size"
                value={theme.font?.size ?? 14}
                min={LIMITS.fontSize.min}
                max={LIMITS.fontSize.max}
                format={(value) => `${value} px`}
                onChange={(size) => change({ font: { ...theme.font, size } })}
              />
            </SettingRow>
            <TextRow
              id="font-family"
              label="Font"
              description="Font names separated by commas; the system font stands in for missing ones."
              value={theme.font?.family ?? ""}
              maxLength={LIMITS.fontFamilyLength}
              onChange={(family) => {
                const font: NonNullable<ThemeFile["font"]> = { ...theme.font };
                if (family) font.family = family;
                else delete font.family;
                optional("font", font.family || font.size ? font : undefined);
              }}
            />
            <SettingRow
              id="theme-vibrancy"
              label="Translucency"
              description="How much of the desktop shows through the bar where the system blurs it."
              controlId="theme-vibrancy"
            >
              <Slider
                id="theme-vibrancy"
                value={theme.vibrancy ?? 1}
                min={0}
                max={1}
                step={0.05}
                format={(value) => `${Math.round(value * 100)} %`}
                onChange={(vibrancy) => change({ vibrancy })}
              />
            </SettingRow>
            <SettingRow id="theme-density" label="Density">
              <Segmented
                label="Density"
                value={theme.density ?? "comfortable"}
                options={[
                  { value: "comfortable", label: "Comfortable" },
                  { value: "compact", label: "Compact" },
                ]}
                onChange={(density) => change({ density })}
              />
            </SettingRow>
            <SettingRow
              id="theme-high-contrast"
              label="Made for High Contrast"
              description="Holds the theme to WCAG AAA: 7:1 for text. Spellbar lists it for people who need more contrast."
              controlId="theme-high-contrast"
            >
              <Switch
                id="theme-high-contrast"
                checked={theme.highContrast === true}
                onChange={(on) => optional("highContrast", on || undefined)}
              />
            </SettingRow>
          </Section>
        </div>
      </div>
      {submitting ? (
        <SubmissionDialog
          theme={theme}
          readme={readmeFor(theme)}
          changelog={changelogFor(theme)}
          onClose={() => setSubmitting(false)}
          onWritten={(written: SubmissionWritten) =>
            setStatus({
              tone: "info",
              text: `Wrote ${displayPath(written.folder)}. Add ${written.entry} under "themes" in spellbar-marketplace.json and open a pull request.`,
            })
          }
        />
      ) : null}
    </div>
  );
}
