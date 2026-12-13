import { useCallback, useEffect, useState } from "react";
import { errorMessage } from "../../ipc/backend";
import { useSettings } from "../context";
import { Button, Path, Section, SettingRow, Switch } from "../controls";
import { useField } from "../useField";
import styles from "./pages.module.css";

/** Notes (NOTE-1): where the Markdown files live and whether root search shows them. */
export function NotesPage() {
  const { backend, settings } = useSettings();
  const folder = useField("notes.folder");
  const inRoot = useField("notes.in-root");
  const [current, setCurrent] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  const load = useCallback(() => {
    backend
      .notesFolder()
      .then(setCurrent)
      .catch(() => setCurrent(null));
  }, [backend]);
  // The folder in use follows the setting, which names it or leaves it to Spellbar.
  // biome-ignore lint/correctness/useExhaustiveDependencies: reload when the setting changes.
  useEffect(load, [load, settings.notes.folder]);

  const configured = settings.notes.folder;
  const change = async () => {
    const path = await backend.pickFolder("Choose a Notes Folder");
    if (path) await folder.save({ setting: "notesFolder", value: path });
  };

  return (
    <Section
      title="Notes"
      description="Notes are plain Markdown files. Edit them here or in any editor; Spellbar picks up changes made outside."
    >
      <SettingRow
        id="notes-folder"
        label="Notes Folder"
        description={
          configured
            ? "New notes go here, and every Markdown file in it is a note."
            : "Notes are kept in Spellbar's data folder. Choose a folder to keep them elsewhere, such as a synced one."
        }
        problem={folder.problem ?? problem}
        stacked
      >
        {current && <Path>{current}</Path>}
        <div className={styles.buttonRow}>
          <Button onClick={() => void change()}>Change Folder…</Button>
          <Button
            onClick={() => {
              setProblem(null);
              backend
                .revealNotesFolder()
                .catch((error: unknown) => setProblem(errorMessage(error)));
            }}
          >
            Show in Folder
          </Button>
          {configured && (
            <Button
              variant="quiet"
              onClick={() => void folder.save({ setting: "notesFolder", value: "" })}
            >
              Use the Default Folder
            </Button>
          )}
        </div>
      </SettingRow>
      <SettingRow
        id="notes-in-root"
        label="Notes in Root Search"
        description="Find notes by title from the bar. Type “n” and Space to search inside them."
        controlId="notes-in-root-switch"
        problem={inRoot.problem}
      >
        <Switch
          id="notes-in-root-switch"
          checked={settings.notes.inRoot}
          describedBy="notes-in-root-switch-description"
          onChange={(value) => void inRoot.save({ setting: "notesInRoot", value })}
        />
      </SettingRow>
    </Section>
  );
}
