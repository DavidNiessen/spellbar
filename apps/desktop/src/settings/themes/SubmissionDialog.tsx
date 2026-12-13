import type { ThemeFile } from "@spellbar/ui";
import { useEffect, useState } from "react";
import { errorMessage } from "../../ipc/backend";
import { useSettings } from "../context";
import { Button, ConfirmDialog } from "../controls";
import type { SubmissionWritten } from "../types";
import { themeText } from "./editing";
import { themeScreenshots } from "./screenshot";
import styles from "./themes.module.css";

/** Where the last submission went, so the next one starts there. */
const FOLDER_KEY = "spellbar.themes.submission-folder";

export interface SubmissionDialogProps {
  theme: ThemeFile;
  readme: string;
  changelog: string;
  onClose(): void;
  onWritten(written: SubmissionWritten): void;
}

/**
 * "Prepare for Submission": writes `themes/<id>/` into a clone of a marketplace repository,
 * with the theme file, a README and a changelog to edit here, and store screenshots drawn
 * from the preview, ready for a pull request.
 */
export function SubmissionDialog({
  theme,
  readme: initialReadme,
  changelog: initialChangelog,
  onClose,
  onWritten,
}: SubmissionDialogProps) {
  const { backend, platform } = useSettings();
  const [folder, setFolder] = useState(() => localStorage.getItem(FOLDER_KEY) ?? "");
  const [readme, setReadme] = useState(initialReadme);
  const [changelog, setChangelog] = useState(initialChangelog);
  const [shots, setShots] = useState<string[]>([]);
  const [problem, setProblem] = useState<string | null>(null);
  const [writing, setWriting] = useState(false);

  useEffect(() => {
    try {
      setShots(themeScreenshots(theme, platform));
    } catch (error) {
      setProblem(`Could not draw the screenshots: ${errorMessage(error)}`);
    }
  }, [theme, platform]);

  const write = async () => {
    if (writing) return;
    setWriting(true);
    setProblem(null);
    try {
      const written = await backend.prepareThemeSubmission(
        { theme: themeText(theme), readme, changelog, screenshots: shots },
        folder.trim() || null,
      );
      if (!written) return;
      const root = written.folder.replace(/[\\/]themes[\\/][^\\/]+$/, "");
      localStorage.setItem(FOLDER_KEY, root);
      onWritten(written);
      onClose();
    } catch (error) {
      setProblem(errorMessage(error));
    } finally {
      setWriting(false);
    }
  };

  return (
    <ConfirmDialog
      title="Prepare for Submission"
      message={`Writes themes/${theme.id}/ with the theme, its README, changelog and screenshots into your clone of the marketplace repository. Check them, commit and open a pull request.`}
      confirmLabel={writing ? "Writing…" : "Write Folder"}
      onConfirm={() => void write()}
      onCancel={onClose}
    >
      <div className={styles.submission}>
        <label>
          Marketplace repository
          <span className={styles.folderRow}>
            <input
              className={styles.field}
              aria-label="Marketplace repository"
              value={folder}
              placeholder="Choose when writing"
              spellCheck={false}
              onChange={(event) => setFolder(event.target.value)}
            />
            <Button
              onClick={() =>
                void backend
                  .pickFolder("Choose the Marketplace Repository")
                  .then((picked) => picked && setFolder(picked))
              }
            >
              Choose…
            </Button>
          </span>
        </label>
        <span>Screenshots ({shots.length})</span>
        <div className={styles.shots}>
          {shots.map((shot, index) => (
            <img
              key={shot.slice(-32)}
              src={shot}
              alt={`Screenshot ${index + 1} of ${theme.name}`}
            />
          ))}
        </div>
        <label>
          README.md
          <textarea
            className={styles.field}
            rows={6}
            value={readme}
            onChange={(event) => setReadme(event.target.value)}
          />
        </label>
        <label>
          CHANGELOG.md
          <textarea
            className={styles.field}
            rows={4}
            value={changelog}
            onChange={(event) => setChangelog(event.target.value)}
          />
        </label>
        {problem ? (
          <p className={styles.problems} role="alert" data-severity="error">
            {problem}
          </p>
        ) : null}
      </div>
    </ConfirmDialog>
  );
}
