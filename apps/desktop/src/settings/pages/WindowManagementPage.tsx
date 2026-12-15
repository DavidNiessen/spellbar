import { ArrowDown, ArrowUp, X } from "lucide-react";
import {
  type KeyboardEvent,
  type PointerEvent,
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import { ItemIcon } from "../../bar/ItemIcon";
import { errorMessage } from "../../ipc/backend";
import { AppPicker } from "../AppPicker";
import { useSettings } from "../context";
import {
  Button,
  ConfirmDialog,
  NumberField,
  Path,
  rowAnchor,
  Section,
  Segmented,
  Select,
  SettingRow,
  Switch,
} from "../controls";
import type {
  AppChoice,
  LayoutDisplay,
  LayoutPosition,
  WindowCommandFields,
  WindowLayoutFields,
  WindowLayouts,
  WindowRegionFields,
  WindowSlotFields,
} from "../types";
import { useField } from "../useField";
import aiStyles from "./AiPage.module.css";
import styles from "./pages.module.css";
import own from "./WindowManagementPage.module.css";
import {
  describeDisplay,
  describePlacement,
  dragRegion,
  FULL_REGION,
  positionShares,
  regionShares,
  type Shares,
  sharesRegion,
} from "./windowRegions";

/** Window management (WIN-1, WIN-3) and menu search (MENU-1). */
export function WindowManagementPage() {
  const { backend, settings, platform } = useSettings();
  const gap = useField("window-management.gap");
  const inRoot = useField("window-management.menu-items-in-root");
  const [data, setData] = useState<WindowLayouts | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  const load = useCallback(() => {
    backend
      .windowLayouts()
      .then((layouts) => {
        setData(layouts);
        setProblem(null);
      })
      .catch((error: unknown) => setProblem(errorMessage(error)));
  }, [backend]);
  useEffect(() => {
    load();
    // Hand edits of the layouts file arrive as a change of the commands.
    return backend.onCommandsChanged(load);
  }, [backend, load]);

  const menuNote =
    platform === "macos"
      ? "Menus are read through the Accessibility permission."
      : platform === "windows"
        ? "Menus are read from the app's menu bar, or from its tool bars and ribbon through UI Automation."
        : "Only apps that export a global menu can be searched: Qt and KDE apps with the global menu on, GTK apps with appmenu-gtk-module. Not available on Wayland.";

  return (
    <>
      <Section title="Layout">
        <SettingRow
          id="gap"
          label="Gap Between Windows"
          description="Space left around windows that Spellbar moves or resizes, such as Left Half."
          controlId="window-gap"
          problem={gap.problem}
          setting={gap.key}
        >
          <NumberField
            id="window-gap"
            value={settings.windowManagement.gap}
            min={0}
            max={64}
            unit="px"
            invalid={Boolean(gap.problem)}
            describedBy="window-gap-description"
            onProblem={gap.setRefused}
            onCommit={(value) => gap.save({ setting: "windowGap", value })}
          />
        </SettingRow>
      </Section>
      <CommandsSection data={data} problem={problem} setProblem={setProblem} onSaved={load} />
      <LayoutsSection data={data} onSaved={load} />
      {data && data.problems.length > 0 && (
        <Section title="Problems in the Layouts File">
          {data.problems.map((item) => (
            <p key={`${item.list}-${item.entry}-${item.message}`} className={styles.problemLine}>
              {item.entry ? `${item.entry}: ` : ""}
              {item.message}
            </p>
          ))}
        </Section>
      )}
      <Section
        title="Menu Search"
        description={`Search Menu Items lists the menus of the app you were using, with their shortcuts. ${menuNote}`}
      >
        <SettingRow
          id="menu-items-in-root"
          label="Menu Items in Root Search"
          description="Also find the front app's menu items when you search from the bar."
          controlId="menu-items-in-root-switch"
          problem={inRoot.problem}
          setting={inRoot.key}
        >
          <Switch
            id="menu-items-in-root-switch"
            checked={settings.windowManagement.menuItemsInRoot}
            describedBy="menu-items-in-root-switch-description"
            onChange={(value) => void inRoot.save({ setting: "menuItemsInRoot", value })}
          />
        </SettingRow>
      </Section>
    </>
  );
}

const STEP = 0.05;
const FINE_STEP = 0.01;

function displayOptions(displays: readonly LayoutDisplay[], value: string, current: boolean) {
  const options = [
    ...(current ? [{ value: "current", label: "Current display" }] : []),
    { value: "primary", label: "Primary display (1)" },
    ...displays
      .filter((display) => display.number > 1)
      .map((display) => ({ value: String(display.number), label: `Display ${display.number}` })),
  ];
  const normalized = value === "1" ? "primary" : value;
  if (!options.some((option) => option.value === normalized)) {
    options.push({ value: normalized, label: `Display ${normalized} (not connected)` });
  }
  return { options, value: normalized };
}

/** The display a choice draws on: the numbered one, else the primary display. */
function displayFor(displays: readonly LayoutDisplay[], choice: string): LayoutDisplay | null {
  const number = choice === "primary" || choice === "current" || !choice ? 1 : Number(choice);
  return displays.find((display) => display.number === number) ?? displays[0] ?? null;
}

/** A display's work area, drawn to scale, with regions on it; drag to draw the active one. */
export function RegionPicker({
  display,
  regions,
  active,
  selected = active,
  label,
  onChange,
  onSelect,
}: {
  display: LayoutDisplay | null;
  regions: { label: string; shares: Shares | null }[];
  /** Which of `regions` the drag sets; `null` when none can be drawn (a built-in position). */
  active: number | null;
  /** Which of `regions` is highlighted as the one being edited; `active` unless given. */
  selected?: number | null;
  label: string;
  onChange(region: WindowRegionFields): void;
  onSelect?(index: number): void;
}) {
  const area = useRef<HTMLDivElement>(null);
  const start = useRef<{ x: number; y: number } | null>(null);
  const [drawing, setDrawing] = useState<Shares | null>(null);
  const width = display?.workWidth || 1600;
  const height = display?.workHeight || 1000;

  const point = (event: PointerEvent) => {
    const rect = area.current?.getBoundingClientRect();
    if (!rect || rect.width === 0 || rect.height === 0) return { x: 0, y: 0 };
    return {
      x: Math.min(Math.max((event.clientX - rect.left) / rect.width, 0), 1),
      y: Math.min(Math.max((event.clientY - rect.top) / rect.height, 0), 1),
    };
  };
  const drawable = active !== null;

  return (
    <div className={own.picker}>
      <div
        ref={area}
        className={own.display}
        style={{ aspectRatio: `${width} / ${height}` }}
        data-drawable={drawable || undefined}
        role="img"
        aria-label={label}
        onPointerDown={(event) => {
          if (!drawable || event.button !== 0) return;
          event.currentTarget.setPointerCapture?.(event.pointerId);
          start.current = point(event);
          setDrawing(dragRegion(start.current, start.current, event.shiftKey ? FINE_STEP : STEP));
        }}
        onPointerMove={(event) => {
          if (!start.current) return;
          setDrawing(dragRegion(start.current, point(event), event.shiftKey ? FINE_STEP : STEP));
        }}
        onPointerUp={(event) => {
          if (!start.current) return;
          const shares = dragRegion(start.current, point(event), event.shiftKey ? FINE_STEP : STEP);
          start.current = null;
          setDrawing(null);
          onChange(sharesRegion(shares));
        }}
      >
        {regions.map((region, index) => {
          const shares = index === active && drawing ? drawing : region.shares;
          if (!shares) return null;
          return (
            <div
              // biome-ignore lint/suspicious/noArrayIndexKey: regions have no IDs; two windows can share a label.
              key={`${region.label}-${index}`}
              className={own.region}
              data-active={index === selected || undefined}
              style={{
                left: `${shares.x * 100}%`,
                top: `${shares.y * 100}%`,
                width: `${shares.width * 100}%`,
                height: `${shares.height * 100}%`,
              }}
              onPointerDown={(event) => {
                if (index !== active && onSelect) {
                  event.stopPropagation();
                  onSelect(index);
                }
              }}
            >
              <span>{region.label}</span>
            </div>
          );
        })}
      </div>
      <p className={styles.hint}>
        {display
          ? `Display ${display.number} · ${display.workWidth} × ${display.workHeight}. `
          : ""}
        {drawable
          ? "Drag to draw where the window goes, holding Shift for finer steps, or type it in the fields."
          : ""}
      </p>
    </div>
  );
}

/** The left, top, width and height fields of a region. */
function RegionFields({
  region,
  onChange,
}: {
  region: WindowRegionFields;
  onChange(region: WindowRegionFields): void;
}) {
  const id = useId();
  const fields: { key: keyof WindowRegionFields; label: string }[] = [
    { key: "x", label: "Left" },
    { key: "y", label: "Top" },
    { key: "width", label: "Width" },
    { key: "height", label: "Height" },
  ];
  return (
    <div className={aiStyles.fieldRow}>
      {fields.map(({ key, label }) => (
        <label key={key} className={aiStyles.field} htmlFor={`${id}-${key}`}>
          <span>{label}</span>
          <input
            id={`${id}-${key}`}
            className={`${aiStyles.input} ${own.length}`}
            value={region[key]}
            placeholder="50%"
            spellCheck={false}
            onChange={(event) => onChange({ ...region, [key]: event.target.value })}
          />
        </label>
      ))}
    </div>
  );
}

function PositionSelect({
  id,
  value,
  positions,
  onChange,
}: {
  id: string;
  value: string;
  positions: readonly LayoutPosition[];
  onChange(value: string): void;
}) {
  const options = [
    { value: "", label: "Custom region" },
    ...positions.map((position) => ({ value: position.name, label: position.title })),
  ];
  if (value && !options.some((option) => option.value === value)) {
    options.push({ value, label: value });
  }
  return <Select id={id} value={value} options={options} onChange={onChange} />;
}

/** Escape cancels and ⌘↵ saves an editor. */
function editorKeys(onCancel: () => void, onSave: () => void) {
  return (event: KeyboardEvent) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      onCancel();
    } else if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      onSave();
    }
  };
}

const NEW_COMMAND: WindowCommandFields = {
  id: "",
  name: "",
  display: "current",
  position: "",
  region: { x: "0%", y: "0%", width: "60%", height: "100%" },
  gap: null,
};

function CommandsSection({
  data,
  problem,
  setProblem,
  onSaved,
}: {
  data: WindowLayouts | null;
  problem: string | null;
  setProblem(problem: string | null): void;
  onSaved(): void;
}) {
  const { backend } = useSettings();
  const [draft, setDraft] = useState<WindowCommandFields | null>(null);
  const [removing, setRemoving] = useState<WindowCommandFields | null>(null);

  const save = (command: WindowCommandFields) => {
    setProblem(null);
    backend
      .saveWindowCommand({ ...command, name: command.name.trim() })
      .then(() => {
        setDraft(null);
        onSaved();
      })
      .catch((error: unknown) => setProblem(errorMessage(error)));
  };

  return (
    <Section
      title="Custom Commands"
      description="Window commands of your own, such as “Left 60%”. Each one is in root search and can have an alias and a hotkey in Settings › Commands."
    >
      <div id={rowAnchor("window-commands")}>
        {data?.commands.map((command) => (
          <div className={aiStyles.command} key={command.id}>
            <div className={aiStyles.modelText}>
              <span className={aiStyles.commandName}>{command.name}</span>
              <span className={aiStyles.commandPrompt}>
                {describePlacement(command.position, command.region, data.positions)} ·{" "}
                {describeDisplay(command.display)}
                {command.gap !== null ? ` · ${command.gap}px gap` : ""}
              </span>
            </div>
            <div className={aiStyles.buttons}>
              <Button
                aria-label={`Edit ${command.name}`}
                onClick={() => {
                  setProblem(null);
                  setDraft(structuredClone(command));
                }}
              >
                Edit
              </Button>
              <Button aria-label={`Remove ${command.name}`} onClick={() => setRemoving(command)}>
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
        {draft && data ? (
          <CommandEditor
            draft={draft}
            data={data}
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
              {data?.commands.length === 0 ? "No custom commands yet. " : ""}
              {data?.file && (
                <>
                  Kept in <Path path={data.file} />
                </>
              )}
            </span>
            <Button
              variant="primary"
              disabled={!data}
              onClick={() => {
                setProblem(null);
                setDraft(structuredClone(NEW_COMMAND));
              }}
            >
              Add Command
            </Button>
          </div>
        )}
      </div>
      {removing && (
        <ConfirmDialog
          title={`Remove “${removing.name}”?`}
          message="Its alias and hotkey stop working."
          confirmLabel="Remove"
          destructive
          onCancel={() => setRemoving(null)}
          onConfirm={() => {
            const id = removing.id;
            setRemoving(null);
            backend
              .removeWindowCommand(id)
              .then(onSaved)
              .catch((error: unknown) => setProblem(errorMessage(error)));
          }}
        />
      )}
    </Section>
  );
}

function CommandEditor({
  draft,
  data,
  onChange,
  onCancel,
  onSave,
}: {
  draft: WindowCommandFields;
  data: WindowLayouts;
  onChange(draft: WindowCommandFields): void;
  onCancel(): void;
  onSave(): void;
}) {
  const id = useId();
  const display = displayOptions(data.displays, draft.display, true);
  const shown = displayFor(data.displays, draft.display);
  const shares = draft.position
    ? positionShares(draft.position)
    : regionShares(draft.region, shown?.workWidth ?? 1, shown?.workHeight ?? 1);
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: keys bubble up from the fields; the editor only delegates Escape and ⌘Enter.
    // biome-ignore lint/a11y/noNoninteractiveElementInteractions: as above.
    <div className={aiStyles.editor} onKeyDown={editorKeys(onCancel, onSave)}>
      <div className={aiStyles.fieldRow}>
        <label className={aiStyles.field} htmlFor={`${id}-name`}>
          <span>Name</span>
          <input
            id={`${id}-name`}
            className={aiStyles.input}
            value={draft.name}
            placeholder="Left 60%"
            // biome-ignore lint/a11y/noAutofocus: the editor opened to add or edit a command.
            autoFocus
            onChange={(event) => onChange({ ...draft, name: event.target.value })}
          />
        </label>
      </div>
      <div className={aiStyles.fieldRow}>
        <label className={aiStyles.field} htmlFor={`${id}-display`}>
          <span>Display</span>
          <Select
            id={`${id}-display`}
            value={display.value}
            options={display.options}
            onChange={(value) => onChange({ ...draft, display: value })}
          />
        </label>
        <label className={aiStyles.field} htmlFor={`${id}-position`}>
          <span>Position</span>
          <PositionSelect
            id={`${id}-position`}
            value={draft.position}
            positions={data.positions}
            onChange={(value) => onChange({ ...draft, position: value })}
          />
        </label>
        <label className={aiStyles.field} htmlFor={`${id}-gap`}>
          <span>Gap</span>
          <input
            id={`${id}-gap`}
            className={`${aiStyles.input} ${own.length}`}
            inputMode="numeric"
            value={draft.gap ?? ""}
            placeholder="From above"
            onChange={(event) => {
              const text = event.target.value.replace(/\D/g, "");
              onChange({ ...draft, gap: text ? Math.min(Number(text), 64) : null });
            }}
          />
        </label>
      </div>
      <RegionPicker
        display={shown}
        regions={[{ label: draft.name.trim() || "Window", shares }]}
        active={draft.position ? null : 0}
        label={`Where “${draft.name || "the command"}” puts the window`}
        onChange={(region) => onChange({ ...draft, position: "", region })}
      />
      {!draft.position && (
        <RegionFields region={draft.region} onChange={(region) => onChange({ ...draft, region })} />
      )}
      <div className={aiStyles.buttons}>
        <Button onClick={onCancel}>Cancel</Button>
        <Button variant="primary" onClick={onSave}>
          {draft.id ? "Save" : "Add Command"}
        </Button>
      </div>
    </div>
  );
}

const SLOT_KINDS = [
  { value: "app", label: "App" },
  { value: "file", label: "File" },
  { value: "url", label: "URL" },
] as const;

function newSlot(index: number): WindowSlotFields {
  return {
    kind: "app",
    target: "",
    title: "",
    display: "primary",
    position: index === 0 ? "left-half" : "right-half",
    region: FULL_REGION,
  };
}

/** The app ID a picked app is saved by: its launcher ID where the icon tells it. */
function appTarget(choice: AppChoice): string {
  return choice.icon.type === "app" ? choice.icon.appId : choice.value;
}

function LayoutsSection({ data, onSaved }: { data: WindowLayouts | null; onSaved(): void }) {
  const { backend } = useSettings();
  const [draft, setDraft] = useState<WindowLayoutFields | null>(null);
  const [removing, setRemoving] = useState<WindowLayoutFields | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [apps, setApps] = useState<AppChoice[]>([]);

  useEffect(() => {
    backend
      .installedApps()
      .then(setApps)
      .catch(() => setApps([]));
  }, [backend]);

  const save = (layout: WindowLayoutFields) => {
    setProblem(null);
    backend
      .saveWindowLayout({ ...layout, name: layout.name.trim() })
      .then(() => {
        setDraft(null);
        onSaved();
      })
      .catch((error: unknown) => setProblem(errorMessage(error)));
  };
  const capture = () => {
    setProblem(null);
    backend
      .captureWindowLayout(draft?.name ?? "")
      .then((captured) =>
        setDraft((current) => (current ? { ...current, slots: captured.slots } : current)),
      )
      .catch((error: unknown) => setProblem(errorMessage(error)));
  };

  return (
    <Section
      title="Layouts"
      description="Arrange several windows at once. Apps, files and links that aren't open are opened first. Run a layout from the bar, or give it a hotkey."
    >
      <div id={rowAnchor("window-layouts")}>
        {data?.layouts.map((layout) => (
          <div className={aiStyles.command} key={layout.id}>
            <div className={aiStyles.modelText}>
              <span className={aiStyles.commandName}>{layout.name}</span>
              <span className={aiStyles.commandPrompt}>
                {layout.slots.map((slot) => slotName(slot, apps)).join(", ")}
              </span>
            </div>
            <div className={aiStyles.buttons}>
              <Button
                aria-label={`Edit ${layout.name}`}
                onClick={() => {
                  setProblem(null);
                  setDraft(structuredClone(layout));
                }}
              >
                Edit
              </Button>
              <Button aria-label={`Remove ${layout.name}`} onClick={() => setRemoving(layout)}>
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
        {draft && data ? (
          <LayoutEditor
            draft={draft}
            data={data}
            apps={apps}
            onChange={setDraft}
            onCapture={capture}
            onCancel={() => {
              setDraft(null);
              setProblem(null);
            }}
            onSave={() => save(draft)}
          />
        ) : (
          <div className={aiStyles.modelsFooter}>
            <span className={styles.hint}>
              {data?.layouts.length === 0
                ? "No layouts yet. Save Window Layout in the bar keeps the windows you have open. "
                : ""}
            </span>
            <Button
              variant="primary"
              disabled={!data}
              onClick={() => {
                setProblem(null);
                setDraft({ id: "", name: "", slots: [newSlot(0), newSlot(1)] });
              }}
            >
              Add Layout
            </Button>
          </div>
        )}
      </div>
      {removing && (
        <ConfirmDialog
          title={`Remove “${removing.name}”?`}
          message="Its alias and hotkey stop working. The apps stay as they are."
          confirmLabel="Remove"
          destructive
          onCancel={() => setRemoving(null)}
          onConfirm={() => {
            const id = removing.id;
            setRemoving(null);
            backend
              .removeWindowLayout(id)
              .then(onSaved)
              .catch((error: unknown) => setProblem(errorMessage(error)));
          }}
        />
      )}
    </Section>
  );
}

/** What a slot shows, for lists: the app's name, the file's name or the link. */
function slotName(slot: WindowSlotFields, apps: readonly AppChoice[]): string {
  if (!slot.target) return "Nothing chosen";
  if (slot.kind === "app") {
    const app = apps.find(
      (choice) => appTarget(choice) === slot.target || choice.value === slot.target,
    );
    return app?.name ?? slot.target;
  }
  if (slot.kind === "file") return slot.target.split(/[\\/]/).pop() || slot.target;
  return slot.target.replace(/^https?:\/\//, "");
}

function LayoutEditor({
  draft,
  data,
  apps,
  onChange,
  onCapture,
  onCancel,
  onSave,
}: {
  draft: WindowLayoutFields;
  data: WindowLayouts;
  apps: readonly AppChoice[];
  onChange(draft: WindowLayoutFields): void;
  onCapture(): void;
  onCancel(): void;
  onSave(): void;
}) {
  const { backend } = useSettings();
  const id = useId();
  const [active, setActive] = useState(0);
  const [picking, setPicking] = useState(false);
  const index = Math.min(active, Math.max(draft.slots.length - 1, 0));
  const slot = draft.slots[index];
  const setSlot = (next: WindowSlotFields) =>
    onChange({
      ...draft,
      slots: draft.slots.map((other, at) => (at === index ? next : other)),
    });
  const move = (from: number, to: number) => {
    const slots = [...draft.slots];
    const [moved] = slots.splice(from, 1);
    if (!moved) return;
    slots.splice(to, 0, moved);
    onChange({ ...draft, slots });
    setActive(to);
  };

  const shown = slot ? displayFor(data.displays, slot.display) : null;
  const sameDisplay = (other: WindowSlotFields) =>
    displayFor(data.displays, other.display)?.number === shown?.number;
  const regions = draft.slots.map((other, at) => ({
    label: `${at + 1} ${slotName(other, apps)}`,
    shares:
      sameDisplay(other) || at === index
        ? other.position
          ? positionShares(other.position)
          : regionShares(other.region, shown?.workWidth ?? 1, shown?.workHeight ?? 1)
        : null,
  }));

  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: keys bubble up from the fields; the editor only delegates Escape and ⌘Enter.
    // biome-ignore lint/a11y/noNoninteractiveElementInteractions: as above.
    <div className={aiStyles.editor} onKeyDown={editorKeys(onCancel, onSave)}>
      <div className={aiStyles.fieldRow}>
        <label className={aiStyles.field} htmlFor={`${id}-name`}>
          <span>Name</span>
          <input
            id={`${id}-name`}
            className={aiStyles.input}
            value={draft.name}
            placeholder="Coding"
            // biome-ignore lint/a11y/noAutofocus: the editor opened to add or edit a layout.
            autoFocus
            onChange={(event) => onChange({ ...draft, name: event.target.value })}
          />
        </label>
      </div>
      <div className={own.slotList}>
        <span className={own.slotListTitle} id={`${id}-windows`}>
          Windows
        </span>
        <ol aria-labelledby={`${id}-windows`}>
          {draft.slots.map((other, at) => (
            <li
              // biome-ignore lint/suspicious/noArrayIndexKey: slots have no IDs, and the same app can fill two of them.
              key={`${at}-${other.kind}-${other.target}`}
              data-active={at === index || undefined}
            >
              <button
                type="button"
                className={own.slotButton}
                aria-pressed={at === index}
                onClick={() => setActive(at)}
              >
                <span className={own.slotNumber}>{at + 1}</span>
                {other.kind === "app" && other.target && (
                  <ItemIcon
                    icon={{ type: "app", appId: other.target }}
                    kind="application"
                    iconUrl={backend.iconUrl}
                    size={16}
                  />
                )}
                <span className={own.slotText}>
                  {slotName(other, apps)}
                  <small>
                    {describePlacement(other.position, other.region, data.positions)} ·{" "}
                    {describeDisplay(other.display)}
                  </small>
                </span>
              </button>
              <span className={own.slotTools}>
                <button
                  type="button"
                  aria-label={`Move window ${at + 1} up`}
                  disabled={at === 0}
                  onClick={() => move(at, at - 1)}
                >
                  <ArrowUp size={14} aria-hidden="true" />
                </button>
                <button
                  type="button"
                  aria-label={`Move window ${at + 1} down`}
                  disabled={at === draft.slots.length - 1}
                  onClick={() => move(at, at + 1)}
                >
                  <ArrowDown size={14} aria-hidden="true" />
                </button>
                <button
                  type="button"
                  aria-label={`Remove window ${at + 1}`}
                  onClick={() => {
                    onChange({ ...draft, slots: draft.slots.filter((_, other) => other !== at) });
                    setActive(Math.max(0, at - 1));
                  }}
                >
                  <X size={14} aria-hidden="true" />
                </button>
              </span>
            </li>
          ))}
        </ol>
        <div className={styles.buttonRow}>
          <Button
            disabled={draft.slots.length >= 16}
            onClick={() => {
              onChange({ ...draft, slots: [...draft.slots, newSlot(draft.slots.length)] });
              setActive(draft.slots.length);
            }}
          >
            Add Window
          </Button>
          <Button onClick={onCapture}>Use Current Windows</Button>
        </div>
        <p className={styles.hint}>The first window ends up in front.</p>
      </div>
      {slot && (
        <fieldset className={own.slotEditor}>
          <legend>Window {index + 1}</legend>
          <Segmented
            label="Opens"
            value={SLOT_KINDS.find((kind) => kind.value === slot.kind)?.value ?? "app"}
            options={SLOT_KINDS}
            onChange={(kind) => setSlot({ ...slot, kind, target: "" })}
          />
          <div className={aiStyles.fieldRow}>
            {slot.kind === "app" ? (
              <div className={aiStyles.field}>
                <span id={`${id}-app`}>App</span>
                <Button aria-describedby={`${id}-app`} onClick={() => setPicking(true)}>
                  {slot.target ? slotName(slot, apps) : "Choose App…"}
                </Button>
              </div>
            ) : (
              <label className={aiStyles.field} htmlFor={`${id}-target`}>
                <span>{slot.kind === "file" ? "File or Folder" : "URL"}</span>
                <input
                  id={`${id}-target`}
                  className={aiStyles.input}
                  value={slot.target}
                  spellCheck={false}
                  placeholder={slot.kind === "file" ? "~/Documents/plan.md" : "https://example.com"}
                  onChange={(event) => setSlot({ ...slot, target: event.target.value })}
                />
              </label>
            )}
            <label className={aiStyles.field} htmlFor={`${id}-title`}>
              <span>Window Title Contains</span>
              <input
                id={`${id}-title`}
                className={aiStyles.input}
                value={slot.title}
                placeholder="Optional"
                onChange={(event) => setSlot({ ...slot, title: event.target.value })}
              />
            </label>
          </div>
          <div className={aiStyles.fieldRow}>
            <label className={aiStyles.field} htmlFor={`${id}-display`}>
              <span>Display</span>
              <Select
                id={`${id}-display`}
                {...displayOptions(data.displays, slot.display, true)}
                onChange={(value) => setSlot({ ...slot, display: value })}
              />
            </label>
            <label className={aiStyles.field} htmlFor={`${id}-position`}>
              <span>Position</span>
              <PositionSelect
                id={`${id}-position`}
                value={slot.position}
                positions={data.positions}
                onChange={(value) => setSlot({ ...slot, position: value })}
              />
            </label>
          </div>
          <RegionPicker
            display={shown}
            regions={regions}
            active={slot.position ? null : index}
            selected={index}
            label={`Where window ${index + 1} goes`}
            onChange={(region) => setSlot({ ...slot, position: "", region })}
            onSelect={setActive}
          />
          {!slot.position && (
            <RegionFields
              region={slot.region}
              onChange={(region) => setSlot({ ...slot, region })}
            />
          )}
        </fieldset>
      )}
      <div className={aiStyles.buttons}>
        <Button onClick={onCancel}>Cancel</Button>
        <Button variant="primary" onClick={onSave}>
          {draft.id ? "Save" : "Add Layout"}
        </Button>
      </div>
      {picking && slot && (
        <AppPicker
          title="Choose an App"
          confirmLabel="Choose"
          onPick={(value) => {
            setPicking(false);
            const choice = apps.find((app) => app.value === value);
            setSlot({ ...slot, target: choice ? appTarget(choice) : value });
          }}
          onCancel={() => setPicking(false)}
        />
      )}
    </div>
  );
}
