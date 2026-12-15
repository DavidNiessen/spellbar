import { X } from "lucide-react";
import { useSettings } from "./context";
import { Button, Path } from "./controls";
import pageStyles from "./pages/pages.module.css";
import { useField } from "./useField";

/**
 * The folders file search indexes (`files.roots`), with Add Folder…, remove and Use Home
 * Folder. While the settings name none, the index's default folders are shown and the first
 * edit starts from them. Shared by the Files page and onboarding.
 */
export function useIndexedFolders(defaultRoots: readonly string[]) {
  const { backend, settings } = useSettings();
  const field = useField("files.roots");
  const configured = settings.files.roots;
  const shown = configured.length ? configured : defaultRoots;

  const add = async () => {
    const path = await backend.pickFolder("Add a Folder to File Search");
    if (!path || configured.includes(path)) return;
    await field.save({ setting: "fileRoots", value: [...new Set([...shown, path])] });
  };
  const remove = (root: string) =>
    field.save({ setting: "fileRoots", value: shown.filter((other) => other !== root) });
  const resetToDefault = () => field.save({ setting: "fileRoots", value: [] });

  return { configured, shown, problem: field.problem, add, remove, resetToDefault };
}

/** The list and its buttons, for the state `useIndexedFolders` keeps (which has the problem). */
export function IndexedFolders({
  folders,
  removableDefaults = false,
}: {
  folders: ReturnType<typeof useIndexedFolders>;
  /** Offer to remove the default folders too, which makes the list the user's own. */
  removableDefaults?: boolean;
}) {
  const custom = folders.configured.length > 0;
  return (
    <>
      <ul className={pageStyles.pathList} aria-label="Indexed folders">
        {folders.shown.map((root) => (
          <li key={root}>
            <Path path={root} />
            {(custom || (removableDefaults && folders.shown.length > 1)) && (
              <Button
                variant="quiet"
                aria-label={`Stop indexing ${root}`}
                onClick={() => void folders.remove(root)}
              >
                <X size={14} aria-hidden="true" />
              </Button>
            )}
          </li>
        ))}
      </ul>
      <div className={pageStyles.buttonRow}>
        <Button onClick={() => void folders.add()}>Add Folder…</Button>
        {custom && (
          <Button variant="quiet" onClick={() => void folders.resetToDefault()}>
            Use Home Folder
          </Button>
        )}
      </div>
    </>
  );
}
