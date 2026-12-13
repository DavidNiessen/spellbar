import { DEFAULT_THEME_ID, readTheme, type ThemeFile } from "@spellbar/ui";
import { Download, Plus, Store } from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { errorMessage } from "../../ipc/backend";
import { useSettings } from "../context";
import {
  Banner,
  Button,
  ConfirmDialog,
  rowAnchor,
  Section,
  Segmented,
  SettingRow,
  Switch,
} from "../controls";
import { duplicateTheme, type GalleryTheme, galleryThemes, themeText } from "../themes/editing";
import { ThemeCard } from "../themes/ThemeCard";
import { ThemeEditor } from "../themes/ThemeEditor";
import styles from "../themes/themes.module.css";
import type { BarSize, Theme, ThemeFileState } from "../types";
import { useField } from "../useField";
import { showStoreThemes } from "./StorePage";

const MODES: readonly { value: Theme; label: string; glyph: string }[] = [
  { value: "system", label: "System", glyph: "sun-moon" },
  { value: "light", label: "Light", glyph: "palette" },
  { value: "dark", label: "Dark", glyph: "moon" },
];

/** The bar's interface sizes (BAR-11), as wide as the design spec has them. */
const SIZES: readonly { value: BarSize; label: string }[] = [
  { value: "default", label: "Default" },
  { value: "large", label: "Large" },
  { value: "larger", label: "Larger" },
];

const KIND_BADGE: Record<GalleryTheme["kind"], string | null> = {
  builtin: null,
  user: "Yours",
  installed: "Installed",
};

/**
 * Settings › Appearance (EXT-10, SET-9): light or dark, motion, and the theme: the ones that
 * ship with Spellbar, the user's own and those installed from the store, with the editor.
 */
export function AppearancePage() {
  const { backend, settings, openPage } = useSettings();
  const mode = useField("appearance.theme");
  const motion = useField("appearance.reduce-motion");
  const size = useField("bar.size");
  const compact = useField("bar.compact");
  const chosen = useField("appearance.theme-id");
  const [files, setFiles] = useState<ThemeFileState[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [editing, setEditing] = useState<{ theme: ThemeFile; savedId: string | null } | null>(null);
  const [deleting, setDeleting] = useState<ThemeFile | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const load = useCallback(
    () =>
      backend
        .themeFiles()
        .then((next) => {
          setFiles(next);
          setProblem(null);
        })
        .catch((error: unknown) => setProblem(errorMessage(error))),
    [backend],
  );
  useEffect(() => {
    void load();
  }, [load]);
  useEffect(() => backend.onThemesChanged(() => void load()), [backend, load]);

  const { themes, broken } = useMemo(() => galleryThemes(files ?? []), [files]);
  const taken = useMemo(() => new Set(themes.map((entry) => entry.theme.id)), [themes]);
  const inUse = themes.some((entry) => entry.theme.id === settings.appearance.themeId)
    ? settings.appearance.themeId
    : DEFAULT_THEME_ID;

  const use = (theme: ThemeFile) => void chosen.save({ setting: "themeId", value: theme.id });
  const duplicate = (theme: ThemeFile) =>
    setEditing({ theme: duplicateTheme(theme, taken), savedId: null });
  const importFile = async () => {
    setNotice(null);
    try {
      const text = await backend.importTheme();
      if (!text) return;
      const { theme, problems } = readTheme(text);
      if (!theme) {
        setNotice(problems.map((entry) => `${entry.path}: ${entry.message}`).join("; "));
        return;
      }
      // An imported theme is edited first, so a clash of IDs can be resolved before saving.
      const own = theme.id.startsWith("spellbar.") || taken.has(theme.id);
      setEditing({
        theme: own ? duplicateTheme(theme, taken, theme.author) : theme,
        savedId: null,
      });
    } catch (error) {
      setNotice(errorMessage(error));
    }
  };
  const exportFile = async (theme: ThemeFile) => {
    setNotice(null);
    try {
      const path = await backend.exportTheme(themeText(theme), `${theme.id}.json`);
      if (path) setNotice(`Exported to ${path}`);
    } catch (error) {
      setNotice(errorMessage(error));
    }
  };

  if (editing) {
    return (
      <ThemeEditor
        key={editing.savedId ?? editing.theme.id}
        initial={editing.theme}
        savedId={editing.savedId}
        taken={taken}
        onClose={() => {
          setEditing(null);
          void load();
        }}
      />
    );
  }

  return (
    <>
      <Section title="Light and Dark">
        <SettingRow
          id="theme"
          label="Appearance"
          description="System follows the light or dark mode of your computer."
          problem={mode.problem}
          setting={mode.key}
        >
          <Segmented
            label="Appearance"
            value={settings.appearance.theme}
            options={MODES}
            onChange={(value) => void mode.save({ setting: "theme", value })}
          />
        </SettingRow>
        <SettingRow
          id="reduce-motion"
          label="Reduce Motion"
          description="Turns off animations in Spellbar, including the fade between themes. Spellbar also does this when your system asks for less motion."
          controlId="appearance-motion"
          problem={motion.problem}
          setting={motion.key}
        >
          <Switch
            id="appearance-motion"
            checked={settings.appearance.reduceMotion}
            describedBy="appearance-motion-description"
            onChange={(value) => void motion.save({ setting: "reduceMotion", value })}
          />
        </SettingRow>
      </Section>
      <Section title="Bar">
        <SettingRow
          id="bar-size"
          label="Interface Size"
          description="Makes the whole bar larger, its text included."
          problem={size.problem}
          setting={size.key}
        >
          <Segmented
            label="Interface Size"
            value={settings.bar.size}
            options={SIZES}
            onChange={(value) => void size.save({ setting: "barSize", value })}
          />
        </SettingRow>
        <SettingRow
          id="compact-bar"
          label="Compact Mode"
          description="Shows only the search field until you type. Press ↓ to see your favorites and recent items."
          controlId="appearance-compact"
          problem={compact.problem}
          setting={compact.key}
        >
          <Switch
            id="appearance-compact"
            checked={settings.bar.compact}
            describedBy="appearance-compact-description"
            onChange={(value) => void compact.save({ setting: "compactBar", value })}
          />
        </SettingRow>
      </Section>
      <section id={rowAnchor("themes")} aria-labelledby="appearance-themes">
        <div className={styles.toolbar}>
          <h2 id="appearance-themes">Theme</h2>
          <span className={styles.spacer} />
          <Button
            onClick={() => {
              const current = themes.find((entry) => entry.theme.id === inUse);
              if (current) duplicate(current.theme);
            }}
          >
            <Plus size={14} aria-hidden="true" /> New Theme
          </Button>
          <Button onClick={() => void importFile()}>
            <Download size={14} aria-hidden="true" /> Import…
          </Button>
          <Button
            onClick={() => {
              showStoreThemes();
              openPage("store");
            }}
          >
            <Store size={14} aria-hidden="true" /> Get More Themes
          </Button>
        </div>
        {chosen.problem ? <Banner tone="danger">{chosen.problem}</Banner> : null}
        {problem ? <Banner tone="danger">{problem}</Banner> : null}
        {notice ? <Banner tone="info">{notice}</Banner> : null}
        <p className={styles.cardMeta} style={{ margin: "0 0 12px" }}>
          The default theme turns into the high-contrast one when your system asks for more
          contrast.
        </p>
        <ul className={styles.gallery} aria-label="Themes">
          {themes.map(({ theme, kind }) => {
            const badge = KIND_BADGE[kind];
            return (
              <li key={theme.id}>
                <ThemeCard
                  theme={theme}
                  current={theme.id === inUse}
                  badges={badge ? [badge] : []}
                  chooseLabel={`Use ${theme.name}`}
                  onChoose={() => use(theme)}
                >
                  {kind === "user" ? (
                    <Button
                      variant="quiet"
                      onClick={() => setEditing({ theme, savedId: theme.id })}
                    >
                      Edit
                    </Button>
                  ) : null}
                  <Button variant="quiet" onClick={() => duplicate(theme)}>
                    Duplicate
                  </Button>
                  <Button variant="quiet" onClick={() => void exportFile(theme)}>
                    Export
                  </Button>
                  {kind === "user" ? (
                    <Button variant="quiet" onClick={() => setDeleting(theme)}>
                      Delete
                    </Button>
                  ) : null}
                </ThemeCard>
              </li>
            );
          })}
        </ul>
        {broken.length ? (
          <div className={styles.broken} role="status">
            Theme files Spellbar cannot use:
            <ul>
              {broken.map((entry) => (
                <li key={entry.path}>
                  {entry.path}: {entry.problems.join("; ")}
                </li>
              ))}
            </ul>
          </div>
        ) : null}
      </section>
      {deleting ? (
        <ConfirmDialog
          title={`Delete ${deleting.name}?`}
          message={
            deleting.id === inUse
              ? "It is in use; the default theme takes its place. The file is removed from your themes folder."
              : "The file is removed from your themes folder."
          }
          confirmLabel="Delete"
          destructive
          onCancel={() => setDeleting(null)}
          onConfirm={() => {
            const id = deleting.id;
            setDeleting(null);
            backend
              .deleteTheme(id)
              .then(load)
              .catch((error: unknown) => setNotice(errorMessage(error)));
          }}
        />
      ) : null}
    </>
  );
}
