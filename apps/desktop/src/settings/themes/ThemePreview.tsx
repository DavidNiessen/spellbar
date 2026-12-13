import {
  type Appearance,
  appearanceFor,
  type Platform,
  type ThemeFile,
  themeTokens,
} from "@spellbar/ui";
import type { CSSProperties } from "react";
import barStyles from "../../bar/BarApp.module.css";
import { Footer } from "../../bar/Footer";
import type { Row } from "../../bar/model";
import { ResultList } from "../../bar/ResultList";
import { SearchField } from "../../bar/SearchField";
import { FormPane } from "../../bar/views/FormPane";
import type { FormView, Icon } from "../../ipc/types";
import styles from "./themes.module.css";

const glyph = (name: string): Icon => ({ type: "glyph", name });

const item = (
  key: string,
  title: string,
  subtitle: string | null,
  icon: Icon,
  extra: Partial<Extract<Row, { type: "item" }>["entry"]> = {},
): Row => ({
  type: "item",
  key,
  index: 0,
  section: null,
  entry: {
    id: key,
    title,
    subtitle,
    icon,
    kind: "command",
    alias: null,
    hotkey: null,
    accessories: [],
    matchRanges: [],
    actions: [],
    ...extra,
  },
});

/** Sample results: a heading, commands with an alias, a hotkey and tags. */
export const SAMPLE_ROWS: Row[] = (() => {
  const rows: Row[] = [
    { type: "header", key: "h1", title: "Commands" },
    item("calendar", "Calendar", "Today's events", glyph("calendar"), {
      matchRanges: [{ start: 0, end: 3 }],
      accessories: [{ type: "tag", text: "3 today" }],
    }),
    item("clipboard", "Clipboard History", "Spellbar", glyph("clipboard"), {
      alias: "cl",
      hotkey: "Ctrl+Alt+V",
    }),
    item("colors", "Pick Color", "Color", glyph("palette"), {
      accessories: [{ type: "text", text: "#6E56CF" }],
    }),
    { type: "header", key: "h2", title: "Files" },
    item("notes", "Release notes.md", "~/Documents", glyph("text"), { kind: "file" }),
    item("timer", "Start Timer", "25 minutes", glyph("timer")),
  ];
  let index = 0;
  return rows.map((row) => (row.type === "item" ? { ...row, index: index++ } : row));
})();

const SAMPLE_FORM: FormView = {
  description: "Create an event in your calendar.",
  fields: [
    {
      type: "textField",
      id: "title",
      title: "Title",
      placeholder: "Team lunch",
      info: null,
      defaultValue: "Design review",
      required: true,
    },
    {
      type: "dropdown",
      id: "calendar",
      title: "Calendar",
      placeholder: null,
      info: null,
      defaultValue: "work",
      required: false,
      sections: [
        {
          title: null,
          options: [
            { value: "work", title: "Work" },
            { value: "home", title: "Home" },
          ],
        },
      ],
    },
    {
      type: "textField",
      id: "where",
      title: "Location",
      placeholder: "Room or link",
      info: null,
      defaultValue: "",
      required: true,
    },
    {
      type: "checkbox",
      id: "remind",
      title: "",
      label: "Remind me 10 minutes before",
      info: null,
      defaultValue: true,
    },
  ],
  actions: [{ id: "create", title: "Create Event", shortcut: null, style: "regular" }],
  loading: false,
};

/** The custom properties and attributes that put `theme` on one element and what it holds. */
export function themeScope(
  theme: ThemeFile,
  wanted: Appearance,
): { style: CSSProperties; appearance: Appearance } {
  const appearance = appearanceFor(theme, wanted);
  const tokens = themeTokens(theme, appearance) ?? {};
  const style: Record<string, string> = {};
  for (const [name, value] of Object.entries(tokens)) style[`--g-${name}`] = value;
  // The material behind the panel: more vibrancy, more blur.
  style["--preview-blur"] = `${Math.round((theme.vibrancy ?? 1) * 28)}px`;
  return { style: style as CSSProperties, appearance };
}

const noop = () => {};
const noIcon = () => null;

export interface ThemePreviewProps {
  theme: ThemeFile;
  appearance: Appearance;
  platform: Platform;
  /** What to show: the bar with results, or also a form and toasts. */
  variant?: "bar" | "full";
  /** Accessible name of the preview. */
  label?: string;
}

/**
 * A live preview of a theme: the bar's own components (search field, results, footer with a
 * toast) and a form, drawn with the theme's tokens over a desktop, so the preview is what the
 * bar will look like. It is a picture: it takes no focus and ignores the pointer.
 */
export function ThemePreview({
  theme,
  appearance,
  platform,
  variant = "full",
  label = `Preview of ${theme.name}`,
}: ThemePreviewProps) {
  const scope = themeScope(theme, appearance);
  return (
    <figure
      className={styles.preview}
      data-theme={scope.appearance}
      data-density={theme.density ?? "comfortable"}
      style={scope.style}
      aria-label={label}
      inert
    >
      <div className={styles.wallpaper} data-appearance={scope.appearance} />
      <div className={styles.previewStack}>
        <div className={styles.previewBar}>
          <main className={barStyles.panel} data-phase="shown" aria-label="Spellbar">
            <SearchField
              value="cal"
              onChange={noop}
              onKeyDown={noop}
              listId="preview-list"
              activeDescendant="preview-list-option-0"
              expanded
              loading={false}
              placeholder="Search for apps and commands"
              label="Spellbar"
              back={null}
              onBack={noop}
              scope={null}
              onLeaveScope={noop}
              arguments={[]}
              argumentValues={[]}
              invalidArgument={-1}
              argumentRef={() => noop}
              onArgumentChange={noop}
              onArgumentKeyDown={noop}
              dropdown={null}
              dropdownRef={noop}
              onDropdownChange={noop}
              onDropdownKeyDown={noop}
            />
            <div className={barStyles.body}>
              <ResultList
                id="preview-list"
                rows={SAMPLE_ROWS}
                selected={0}
                platform={platform}
                showQuickKeys={false}
                instant
                iconUrl={noIcon}
                onSelect={noop}
                onRun={noop}
              />
            </div>
            <Footer
              platform={platform}
              primaryAction={{ id: "open", title: "Open", shortcut: null, style: "regular" }}
              hasActions
              toast={{ style: "success", message: "Copied to clipboard" }}
              location={null}
              iconUrl={noIcon}
              onRunPrimary={noop}
              onOpenActions={noop}
            />
          </main>
        </div>
        {variant === "full" ? (
          <div className={styles.previewForm}>
            <main className={barStyles.panel} data-phase="shown" aria-label="Create Event">
              <div className={barStyles.body}>
                <FormPane
                  view={SAMPLE_FORM}
                  label="Create Event"
                  values={{ title: "Design review", calendar: "work", where: "", remind: true }}
                  errors={{ where: "Location is required" }}
                  onChange={noop}
                  onKeyDown={noop}
                  onFocusField={noop}
                  platform={platform}
                  onPickFiles={async () => []}
                />
              </div>
              <Footer
                platform={platform}
                primaryAction={SAMPLE_FORM.actions[0]}
                primaryShortcut="mod+Enter"
                hasActions
                toast={{ style: "failure", message: "Could not reach the calendar" }}
                location={null}
                iconUrl={noIcon}
                onRunPrimary={noop}
                onOpenActions={noop}
              />
            </main>
          </div>
        ) : null}
      </div>
    </figure>
  );
}
