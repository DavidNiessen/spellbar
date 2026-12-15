import { X } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { ItemIcon } from "../../bar/ItemIcon";
import { AppPicker } from "../AppPicker";
import { useSettings } from "../context";
import { Button, Path, Section, SettingRow } from "../controls";
import type { AppChoice, DeveloperTools } from "../types";
import { useField } from "../useField";
import styles from "./pages.module.css";

type Tool = "editor" | "terminal";

/** Developer projects and SSH hosts (DEV-1): where projects are found and what opens them. */
export function DeveloperPage() {
  const { backend, settings } = useSettings();
  const roots = useField("developer.project-roots");
  const editor = useField("developer.editor");
  const terminal = useField("developer.terminal");
  const [tools, setTools] = useState<DeveloperTools | null>(null);
  const [picking, setPicking] = useState<Tool | null>(null);

  const load = useCallback(() => {
    backend
      .developerTools()
      .then(setTools)
      .catch(() => setTools(null));
  }, [backend]);
  // The tools in use follow the settings, which name them or leave them to Spellbar.
  // biome-ignore lint/correctness/useExhaustiveDependencies: reload when the settings change.
  useEffect(load, [load, settings.developer]);

  const configured = settings.developer.projectRoots;
  const shown = configured.length ? configured : (tools?.defaultRoots ?? []);
  const addRoot = async () => {
    const path = await backend.pickFolder("Add a Project Folder");
    if (!path || shown.includes(path)) return;
    await roots.save({ setting: "projectRoots", value: [...new Set([...shown, path])] });
  };
  const removeRoot = (root: string) =>
    roots.save({ setting: "projectRoots", value: shown.filter((other) => other !== root) });

  const choose = (tool: Tool, value: string) => {
    const field = tool === "editor" ? editor : terminal;
    void field.save(
      tool === "editor" ? { setting: "editor", value } : { setting: "terminal", value },
    );
  };

  return (
    <>
      <Section title="Projects">
        <SettingRow
          id="project-roots"
          label="Project Folders"
          description={
            configured.length
              ? "Search Projects lists the git repositories in these folders."
              : "Search Projects looks in the usual folders for code. Add a folder to choose your own."
          }
          problem={roots.problem}
          setting={roots.key}
          stacked
        >
          <ul className={styles.pathList} aria-label="Project folders">
            {shown.map((root) => (
              <li key={root}>
                <Path path={root} />
                {configured.length > 0 && (
                  <Button
                    variant="quiet"
                    aria-label={`Stop looking in ${root}`}
                    onClick={() => void removeRoot(root)}
                  >
                    <X size={14} aria-hidden="true" />
                  </Button>
                )}
              </li>
            ))}
          </ul>
          <div className={styles.buttonRow}>
            <Button onClick={() => void addRoot()}>Add Folder…</Button>
            {configured.length > 0 && (
              <Button
                variant="quiet"
                onClick={() => void roots.save({ setting: "projectRoots", value: [] })}
              >
                Use the Usual Folders
              </Button>
            )}
          </div>
        </SettingRow>
        <ToolRow
          id="editor"
          label="Editor"
          description="Projects open in this application."
          problem={editor.problem}
          setting={editor.key}
          configured={settings.developer.editor}
          current={tools?.editor ?? null}
          onChoose={() => setPicking("editor")}
          onReset={() => choose("editor", "")}
        />
        <ToolRow
          id="terminal"
          label="Terminal"
          description="Projects and SSH hosts open in this terminal."
          problem={terminal.problem}
          setting={terminal.key}
          configured={settings.developer.terminal}
          current={tools?.terminal ?? null}
          onChoose={() => setPicking("terminal")}
          onReset={() => choose("terminal", "")}
        />
      </Section>
      {picking && (
        <AppPicker
          title={picking === "editor" ? "Choose an Editor" : "Choose a Terminal"}
          confirmLabel="Choose"
          onPick={(app) => {
            setPicking(null);
            choose(picking, app);
          }}
          onCancel={() => setPicking(null)}
        />
      )}
    </>
  );
}

function ToolRow({
  id,
  label,
  description,
  problem,
  setting,
  configured,
  current,
  onChoose,
  onReset,
}: {
  id: string;
  label: string;
  description: string;
  problem: string | null;
  /** The key in `settings.toml`. */
  setting: string;
  /** What the settings name; empty when Spellbar picks. */
  configured: string;
  current: AppChoice | null;
  onChoose(): void;
  onReset(): void;
}) {
  const { backend } = useSettings();
  let shown: string;
  if (current) shown = configured ? current.name : `Automatic (${current.name})`;
  else shown = configured ? `${configured} (not installed)` : "None found";
  return (
    <SettingRow id={id} label={label} description={description} problem={problem} setting={setting}>
      <div className={styles.buttonRow}>
        <span className={styles.toolChoice}>
          {current && (
            <ItemIcon icon={current.icon} kind="application" iconUrl={backend.iconUrl} size={18} />
          )}
          {shown}
        </span>
        <Button onClick={onChoose}>Choose…</Button>
        {configured && (
          <Button variant="quiet" onClick={onReset}>
            Automatic
          </Button>
        )}
      </div>
    </SettingRow>
  );
}
