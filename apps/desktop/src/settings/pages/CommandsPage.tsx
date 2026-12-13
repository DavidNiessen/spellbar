import { HotkeyRecorder } from "@spellbar/ui";
import { Search } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ItemIcon } from "../../bar/ItemIcon";
import { errorMessage } from "../../ipc/backend";
import { useSettings } from "../context";
import { Button, rowAnchor, Select, Switch } from "../controls";
import type { CommandGroup, CommandRow, HotkeyMode } from "../types";
import { LaunchOptionsDialog, launchSummary } from "./LaunchOptions";
import styles from "./pages.module.css";
import { QuickKeys } from "./QuickKeys";

/** Lower case without accents. */
const fold = (text: string) =>
  text
    .normalize("NFD")
    .replace(/\p{Diacritic}/gu, "")
    .toLowerCase();

/** The groups with only the rows whose title, alias, hotkey or group matches every word. */
export function filterCommands(groups: CommandGroup[], query: string): CommandGroup[] {
  const words = fold(query).split(/\s+/).filter(Boolean);
  if (!words.length) return groups;
  return groups
    .map((group) => ({
      ...group,
      commands: group.commands.filter((row) => {
        const text = fold(
          [group.title, row.title, row.subtitle, row.alias, row.ownAlias, row.hotkey]
            .filter(Boolean)
            .join(" "),
        );
        return words.every((word) => text.includes(word));
      }),
    }))
    .filter((group) => group.commands.length);
}

/**
 * Every root command, grouped by provider, with its alias, hotkey and whether root search
 * shows it (SET-1). Edits go to commands.toml through the same checks as the bar's forms.
 */
export function CommandsPage() {
  const { backend } = useSettings();
  const [groups, setGroups] = useState<CommandGroup[] | null>(null);
  const [query, setQuery] = useState("");
  const [loadError, setLoadError] = useState<string | null>(null);

  const load = useCallback(() => {
    backend
      .commandList()
      .then((list) => {
        setGroups(list);
        setLoadError(null);
      })
      .catch((error: unknown) => setLoadError(errorMessage(error)));
  }, [backend]);
  useEffect(() => {
    load();
    return backend.onCommandsChanged(load);
  }, [backend, load]);

  const shown = useMemo(() => filterCommands(groups ?? [], query), [groups, query]);
  const count = shown.reduce((total, group) => total + group.commands.length, 0);

  return (
    <div id={rowAnchor("commands")}>
      <p className={styles.intro}>
        Give commands an alias to find them by a short name, a hotkey to run them from any app, or
        hide the ones you never use. Everything here is saved in <code>commands.toml</code>.
      </p>
      <QuickKeys />
      <label className={styles.filter}>
        <Search size={15} aria-hidden="true" />
        <input
          type="search"
          placeholder="Filter commands"
          aria-label="Filter commands"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          aria-controls="commands-table"
        />
      </label>
      <p className={styles.visuallyHidden} role="status">
        {groups ? `${count} commands` : ""}
      </p>
      {loadError && <p className={styles.error}>{loadError}</p>}
      {groups && !count && <p className={styles.empty}>No commands match “{query}”.</p>}
      {count > 0 && (
        <div className={styles.tableScroll}>
          <table id="commands-table" className={styles.table}>
            <thead>
              <tr>
                <th scope="col">Name</th>
                <th scope="col">Alias</th>
                <th scope="col">Hotkey</th>
                <th scope="col">
                  <span className={styles.visuallyHidden}>Shown in root search</span>
                  <span aria-hidden="true">On</span>
                </th>
              </tr>
            </thead>
            {shown.map((group) => (
              <tbody key={group.id} className={styles.group}>
                <tr>
                  <th scope="colgroup" colSpan={4} className={styles.groupTitle}>
                    {group.title}
                  </th>
                </tr>
                {group.commands.map((row) => (
                  <CommandTableRow key={row.id} row={row} />
                ))}
              </tbody>
            ))}
          </table>
        </div>
      )}
    </div>
  );
}

function CommandTableRow({ row }: { row: CommandRow }) {
  const { backend } = useSettings();
  const [problem, setProblem] = useState<string | null>(null);
  const [launching, setLaunching] = useState(false);
  const problemId = `command-${row.id}-problem`;
  const launch = row.launch ? launchSummary(row.launch) : null;

  const run = async (task: Promise<void>) => {
    try {
      await task;
      setProblem(null);
    } catch (error) {
      setProblem(errorMessage(error));
    }
  };

  return (
    <tr data-disabled={row.enabled ? undefined : true}>
      <td>
        <span className={styles.name}>
          <ItemIcon
            icon={row.icon}
            kind={row.application ? "application" : "command"}
            iconUrl={backend.iconUrl}
            size={20}
          />
          <span className={styles.nameText}>
            <span className={styles.title}>{row.title}</span>
            {(launch ?? row.subtitle) && (
              <span className={styles.subtitle}>{launch ?? row.subtitle}</span>
            )}
          </span>
          {row.launch && (
            <Button
              variant="quiet"
              className={styles.launchButton}
              aria-label={`Launch options for ${row.title}`}
              title="Arguments, environment, administrator rights and presets"
              onClick={() => setLaunching(true)}
            >
              Launch…
            </Button>
          )}
        </span>
        {launching && <LaunchOptionsDialog row={row} onClose={() => setLaunching(false)} />}
        {problem && (
          <p id={problemId} className={styles.rowProblem} role="alert">
            {problem}
          </p>
        )}
      </td>
      <td>
        <AliasField
          row={row}
          describedBy={problem ? problemId : undefined}
          onSave={(alias) => run(backend.setAlias(row.id, alias))}
          onCancel={() => setProblem(null)}
        />
      </td>
      <td>
        <HotkeyCell
          row={row}
          describedBy={problem ? problemId : undefined}
          onSave={(hotkey, mode) => run(backend.setHotkey(row.id, hotkey, mode))}
        />
      </td>
      <td>
        <Switch
          checked={row.enabled}
          label={`Show ${row.title} in root search`}
          onChange={(enabled) => void run(backend.setEnabled(row.id, enabled))}
        />
      </td>
    </tr>
  );
}

/**
 * An alias, edited in place: saved on Enter or when focus leaves, put back with Escape. An
 * empty field removes the alias; the item's own alias shows as the placeholder.
 */
const HOTKEY_MODES: readonly { value: HotkeyMode; label: string }[] = [
  { value: "open", label: "Open" },
  { value: "toggle", label: "Toggle" },
];

/**
 * A command's hotkey: the recorder, and for applications what a press does when the app is
 * in front already (APP-2): open it again, or hide it (toggle).
 */
export function HotkeyCell({
  row,
  describedBy,
  onSave,
}: {
  row: CommandRow;
  describedBy: string | undefined;
  onSave(hotkey: string | null, mode: HotkeyMode): Promise<void>;
}) {
  const { platform } = useSettings();
  return (
    <div className={styles.hotkeyCell}>
      <HotkeyRecorder
        control={{ "aria-describedby": describedBy }}
        label={`Hotkey for ${row.title}`}
        value={row.hotkey ?? ""}
        placeholder="Record"
        required={false}
        platform={platform}
        onChange={(hotkey) => void onSave(hotkey || null, row.hotkeyMode)}
      />
      {row.application && row.hotkey && (
        <span
          className={styles.hotkeyMode}
          title="Toggle hides the app when its window is in front already"
        >
          <Select
            label={`What the hotkey of ${row.title} does when it is in front`}
            value={row.hotkeyMode}
            options={HOTKEY_MODES}
            onChange={(mode) => void onSave(row.hotkey, mode)}
          />
        </span>
      )}
    </div>
  );
}

/**
 * An alias, edited in place: saved on Enter or when focus leaves, put back with Escape. An
 * empty field removes the alias; the item's own alias shows as the placeholder.
 */
export function AliasField({
  row,
  describedBy,
  onSave,
  onCancel,
}: {
  row: CommandRow;
  describedBy: string | undefined;
  onSave(alias: string | null): Promise<void>;
  onCancel(): void;
}) {
  const saved = row.alias ?? "";
  const [text, setText] = useState(saved);
  const editing = useRef(false);
  useEffect(() => {
    if (!editing.current) setText(saved);
  }, [saved]);

  const commit = () => {
    editing.current = false;
    const trimmed = text.trim();
    if (trimmed === saved) return;
    void onSave(trimmed ? trimmed : null);
  };

  return (
    <input
      className={styles.alias}
      value={text}
      placeholder={row.ownAlias ?? "Add Alias"}
      aria-label={`Alias for ${row.title}`}
      aria-describedby={describedBy}
      aria-invalid={describedBy ? true : undefined}
      spellCheck={false}
      autoComplete="off"
      onChange={(event) => {
        editing.current = true;
        setText(event.target.value);
      }}
      onBlur={commit}
      onKeyDown={(event) => {
        if (event.key === "Enter") {
          event.preventDefault();
          commit();
        } else if (event.key === "Escape" && (text !== saved || describedBy)) {
          event.preventDefault();
          event.stopPropagation();
          editing.current = false;
          setText(saved);
          onCancel();
        }
      }}
    />
  );
}
