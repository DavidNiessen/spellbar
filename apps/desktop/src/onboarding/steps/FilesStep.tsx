import { useEffect, useState } from "react";
import { PRODUCT_NAME } from "../../brand";
import { IndexedFolders, useIndexedFolders } from "../../settings/IndexedFolders";
import styles from "../Onboarding.module.css";
import type { StepProps } from "../OnboardingApp";
import { StepHeader } from "./StepHeader";

/** The folders file search indexes (FILE-1): the home folder unless the user picks others. */
export function FilesStep({ backend }: StepProps) {
  const [defaultRoots, setDefaultRoots] = useState<string[]>([]);
  useEffect(() => {
    backend
      .fileIndexStatus()
      .then((status) => setDefaultRoots(status.defaultRoots))
      .catch(() => {});
  }, [backend]);
  const folders = useIndexedFolders(defaultRoots);

  return (
    <>
      <StepHeader glyph="file-search" title="Search Your Files">
        {PRODUCT_NAME} keeps its own index of file names, so files show up as you type. The index
        stays on this computer.
      </StepHeader>
      <div className={styles.card}>
        <p className={styles.fieldLabel}>Folders to Search</p>
        <IndexedFolders folders={folders} removableDefaults />
        {folders.problem && (
          <p className={styles.problem} role="alert">
            {folders.problem}
          </p>
        )}
        <p className={styles.fieldHint}>
          Folders such as <code>node_modules</code> and anything a <code>.gitignore</code> leaves
          out are skipped.
        </p>
      </div>
    </>
  );
}
