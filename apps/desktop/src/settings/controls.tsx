import { Glyph } from "@spellbar/ui";
import { ChevronDown, CircleAlert, Ellipsis } from "lucide-react";
import {
  type ComponentProps,
  createContext,
  type KeyboardEvent,
  type ReactNode,
  useContext,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import { displayPath } from "../paths";
import { useOptionalSettings } from "./context";
import styles from "./controls.module.css";

/** A titled group of rows on a page. */
export function Section({
  title,
  description,
  plain = false,
  children,
}: {
  title?: string;
  description?: ReactNode;
  /** Children without the card around them, such as a field with its button. */
  plain?: boolean;
  children: ReactNode;
}) {
  const id = useId();
  return (
    <section className={styles.section} aria-labelledby={title ? id : undefined}>
      {title && (
        <h2 id={id} className={styles.sectionTitle}>
          {title}
        </h2>
      )}
      {description && <p className={styles.sectionDescription}>{description}</p>}
      {plain ? children : <div className={styles.card}>{children}</div>}
    </section>
  );
}

/** The anchor of a setting's row, for search results. */
export function rowAnchor(id: string): string {
  return `setting-${id}`;
}

export interface SettingRowProps {
  /** Anchor ID, as the search catalog has it. */
  id: string;
  label: string;
  description?: ReactNode;
  /** ID of the control, so the label names it. */
  controlId?: string;
  /** A problem with the setting: invalid input, or a value the file has that is wrong. */
  problem?: string | null;
  /** Lay the control out under the text instead of beside it (lists, text areas). */
  stacked?: boolean;
  /**
   * The key in `settings.toml` (`bar.hotkey`), so the row can say when an
   * `[os.<os>.<table>]` or `[machine.<name>.<table>]` table overrides it here (SET-3, SET-4).
   */
  setting?: string;
  /**
   * Why the row's controls can't be used now, such as a feature that is off. The controls
   * are disabled and the reason shows under the description.
   */
  disabledReason?: string | null;
  children?: ReactNode;
}

/** Hands `useRowAria()` to a control that does not read the row itself (a hotkey recorder). */
export function RowAria({
  children,
}: {
  children(aria: ReturnType<typeof useRowAria>): ReactNode;
}) {
  return <>{children(useRowAria())}</>;
}

/** What a row tells the controls in it: what describes them, and their state. */
interface RowState {
  /** IDs of the description, the disabled reason and the problem, for `aria-describedby`. */
  describedBy: string | undefined;
  invalid: boolean;
  disabled: boolean;
}

const RowContext = createContext<RowState | null>(null);

/**
 * ARIA attributes linking a control to the description, disabled reason and problem of the
 * row it is in, by the IDs the row generated. Switch, Select and NumberField use them on
 * their own; other controls in a row spread these.
 */
export function useRowAria() {
  const row = useContext(RowContext);
  return {
    "aria-describedby": row?.describedBy,
    "aria-invalid": row?.invalid ? true : undefined,
  } as const;
}

const SYSTEM_NAMES: Record<string, string> = {
  macos: "macOS",
  windows: "Windows",
  linux: "Linux",
};

/**
 * Says that a setting comes from an override in `settings.toml`, for this system or this
 * computer, and offers to use the shared value instead.
 */
function OverrideNote({ setting }: { setting: string }) {
  const context = useOptionalSettings();
  const [problem, setProblem] = useState<string | null>(null);
  const found = context?.overrideOf(setting);
  if (!context || !found) return null;
  const { os, machine } = context.state;
  const table = setting.split(".")[0];
  const system = SYSTEM_NAMES[os] ?? os;
  const [tag, title] =
    found.layer === "machine"
      ? [
          "This computer only",
          `Set in [machine.${machine ?? "…"}.${table}] of settings.toml, which wins over [${table}] on this computer`,
        ]
      : [
          `${system} only`,
          `Set in [os.${os}.${table}] of settings.toml, which wins over [${table}] on ${system}`,
        ];
  return (
    <span className={styles.override}>
      <span className={styles.overrideTag} title={title}>
        {tag}
      </span>
      <button
        type="button"
        className={styles.overrideButton}
        onClick={() => {
          void context.removeOverride(setting).then(setProblem);
        }}
      >
        Use Shared Value
      </button>
      {problem && <span role="alert">{problem}</span>}
    </span>
  );
}

/**
 * One setting: label and description on the left, its control on the right, and a problem
 * under them. The controls in it are described by the row's description, disabled reason and
 * problem through generated IDs (`useRowAria`), so screen readers announce all three.
 */
export function SettingRow({
  id,
  label,
  description,
  controlId,
  problem,
  stacked = false,
  setting,
  disabledReason,
  children,
}: SettingRowProps) {
  const descriptionId = useId();
  const disabledId = useId();
  const problemId = useId();
  const describedBy =
    [
      description ? descriptionId : null,
      disabledReason ? disabledId : null,
      problem ? problemId : null,
    ]
      .filter(Boolean)
      .join(" ") || undefined;
  const row: RowState = {
    describedBy,
    invalid: Boolean(problem),
    disabled: Boolean(disabledReason),
  };
  return (
    <div
      className={styles.row}
      id={rowAnchor(id)}
      data-stacked={stacked || undefined}
      data-disabled={disabledReason ? true : undefined}
    >
      <div className={styles.text}>
        <span className={styles.labelLine}>
          {controlId ? (
            <label className={styles.label} htmlFor={controlId}>
              {label}
            </label>
          ) : (
            <span className={styles.label}>{label}</span>
          )}
          {setting && <OverrideNote setting={setting} />}
        </span>
        {description && (
          <p className={styles.description} id={descriptionId}>
            {description}
          </p>
        )}
        {disabledReason && (
          <p className={styles.disabledReason} id={disabledId}>
            {disabledReason}
          </p>
        )}
      </div>
      <div className={styles.control}>
        <RowContext.Provider value={row}>{children}</RowContext.Provider>
      </div>
      {problem && (
        <p className={styles.problem} id={problemId} role="alert">
          <CircleAlert size={13} aria-hidden="true" />
          {problem}
        </p>
      )}
    </div>
  );
}

export interface SwitchProps {
  id?: string;
  checked: boolean;
  /** Accessible name, when no label names the switch. */
  label?: string;
  disabled?: boolean;
  onChange(checked: boolean): void;
  describedBy?: string | undefined;
}

/** An on/off switch: a button with the switch role, toggled with Space or Enter. */
export function Switch({ id, checked, label, disabled, onChange, describedBy }: SwitchProps) {
  const row = useContext(RowContext);
  return (
    <button
      id={id}
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      aria-describedby={describedBy ?? row?.describedBy}
      disabled={disabled || row?.disabled}
      className={styles.switch}
      onClick={() => onChange(!checked)}
    >
      <span className={styles.thumb} />
    </button>
  );
}

export interface SelectProps<T extends string> {
  id?: string;
  value: T;
  options: readonly { value: T; label: string }[];
  onChange(value: T): void;
  label?: string;
  invalid?: boolean;
  describedBy?: string | undefined;
  disabled?: boolean;
}

/** A native dropdown in the bar's style. */
export function Select<T extends string>({
  id,
  value,
  options,
  onChange,
  label,
  invalid,
  describedBy,
  disabled,
}: SelectProps<T>) {
  const row = useContext(RowContext);
  return (
    <span className={styles.selectWrap}>
      <select
        id={id}
        className={styles.select}
        value={value}
        disabled={disabled || row?.disabled}
        aria-label={label}
        aria-invalid={(invalid ?? row?.invalid) || undefined}
        aria-describedby={describedBy ?? row?.describedBy}
        onChange={(event) => onChange(event.target.value as T)}
      >
        {options.map((option) => (
          <option key={option.value} value={option.value}>
            {option.label}
          </option>
        ))}
      </select>
      <ChevronDown size={14} aria-hidden="true" />
    </span>
  );
}

export interface SegmentedProps<T extends string> {
  value: T;
  options: readonly { value: T; label: string; glyph?: string }[];
  onChange(value: T): void;
  label: string;
  id?: string;
}

/**
 * A choice among a few options shown side by side: a radio group, moved through with the
 * arrow keys.
 */
export function Segmented<T extends string>({
  value,
  options,
  onChange,
  label,
  id,
}: SegmentedProps<T>) {
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  /** With nothing chosen yet, Tab still reaches the first option. */
  const chosen = options.some((option) => option.value === value);
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
    if (!step) return;
    event.preventDefault();
    const index = options.findIndex((option) => option.value === value);
    const next = (index + step + options.length) % options.length;
    const option = options[next];
    if (!option) return;
    onChange(option.value);
    refs.current[next]?.focus();
  };
  return (
    <div
      className={styles.segmented}
      role="radiogroup"
      aria-label={label}
      id={id}
      onKeyDown={onKeyDown}
    >
      {options.map((option, index) => {
        const selected = option.value === value;
        return (
          // biome-ignore lint/a11y/useSemanticElements: a segmented control; native radios can't be styled as one.
          <button
            key={option.value}
            ref={(element) => {
              refs.current[index] = element;
            }}
            type="button"
            role="radio"
            aria-checked={selected}
            tabIndex={selected || (!chosen && index === 0) ? 0 : -1}
            className={styles.segment}
            onClick={() => onChange(option.value)}
          >
            {option.glyph && <Glyph name={option.glyph} size={14} />}
            {option.label}
          </button>
        );
      })}
    </div>
  );
}

export interface NumberFieldProps {
  id: string;
  value: number;
  min: number;
  max: number;
  /** The field's name, when its row's label does not name it (several fields in a row). */
  label?: string;
  /** Unit shown after the field, such as "px". */
  unit?: string;
  /** Saves a value; resolves to an error message when it was refused. */
  onCommit(value: number): Promise<string | null>;
  describedBy?: string | undefined;
  invalid?: boolean;
  disabled?: boolean;
  /** Reports a local problem (out of range) or clears it. */
  onProblem?(message: string | null): void;
}

/**
 * A whole number, saved on Enter or when focus leaves. Escape puts back the saved value.
 * Values outside `min`–`max` are refused before saving.
 */
export function NumberField({
  id,
  value,
  min,
  max,
  label,
  unit,
  onCommit,
  describedBy,
  invalid,
  disabled,
  onProblem,
}: NumberFieldProps) {
  const row = useContext(RowContext);
  const [text, setText] = useState(String(value));
  const editing = useRef(false);
  useEffect(() => {
    if (!editing.current) setText(String(value));
  }, [value]);

  const commit = async () => {
    editing.current = false;
    const trimmed = text.trim();
    const number = Number(trimmed);
    if (trimmed === String(value)) {
      onProblem?.(null);
      return;
    }
    if (!trimmed || !Number.isInteger(number) || number < min || number > max) {
      onProblem?.(`Enter a whole number from ${min} to ${max}`);
      return;
    }
    onProblem?.(await onCommit(number));
  };

  return (
    <span className={styles.numberWrap}>
      <input
        id={id}
        className={styles.number}
        inputMode="numeric"
        value={text}
        aria-label={label}
        disabled={disabled || row?.disabled}
        aria-describedby={describedBy ?? row?.describedBy}
        aria-invalid={(invalid ?? row?.invalid) || undefined}
        onChange={(event) => {
          editing.current = true;
          setText(event.target.value);
        }}
        onBlur={() => void commit()}
        onKeyDown={(event) => {
          if (event.key === "Enter") {
            event.preventDefault();
            void commit();
          } else if (event.key === "Escape" && text !== String(value)) {
            event.preventDefault();
            event.stopPropagation();
            editing.current = false;
            setText(String(value));
            onProblem?.(null);
          } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
            event.preventDefault();
            const current = Number(text);
            const base = Number.isFinite(current) ? current : value;
            const next = Math.min(max, Math.max(min, base + (event.key === "ArrowUp" ? 1 : -1)));
            setText(String(next));
            editing.current = true;
          }
        }}
        autoComplete="off"
        spellCheck={false}
      />
      {unit && <span className={styles.unit}>{unit}</span>}
    </span>
  );
}

type ButtonVariant = "default" | "primary" | "danger" | "quiet";

/** A push button in the bar's style. */
export function Button({
  variant = "default",
  className,
  ...props
}: ComponentProps<"button"> & { variant?: ButtonVariant }) {
  return (
    <button
      type="button"
      {...props}
      className={[styles.button, className].filter(Boolean).join(" ")}
      data-variant={variant}
    />
  );
}

export interface MenuAction {
  label: string;
  run(): void;
  destructive?: boolean;
}

/**
 * A "⋯" button with a menu of less used actions, so a row keeps one or two buttons. Arrow
 * keys, Home and End move; ↵ runs; Esc and Tab close it and go back to the button.
 */
export function MenuButton({ label, items }: { label: string; items: readonly MenuAction[] }) {
  const [open, setOpen] = useState(false);
  const wrap = useRef<HTMLSpanElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const menuId = useId();
  useEffect(() => {
    if (!open) return;
    wrap.current?.querySelector<HTMLButtonElement>("[role=menuitem]")?.focus();
    const away = (event: MouseEvent) => {
      if (!wrap.current?.contains(event.target as Node)) setOpen(false);
    };
    window.addEventListener("mousedown", away);
    return () => window.removeEventListener("mousedown", away);
  }, [open]);
  const close = () => {
    setOpen(false);
    trigger.current?.focus();
  };
  const onKey = (event: KeyboardEvent<HTMLDivElement>) => {
    const buttons = [
      ...(wrap.current?.querySelectorAll<HTMLButtonElement>("[role=menuitem]") ?? []),
    ];
    const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const step = event.key === "ArrowDown" ? 1 : -1;
      buttons[(at + step + buttons.length) % buttons.length]?.focus();
    } else if (event.key === "Home" || event.key === "End") {
      event.preventDefault();
      buttons[event.key === "Home" ? 0 : buttons.length - 1]?.focus();
    } else if (event.key === "Escape" || event.key === "Tab") {
      event.preventDefault();
      event.stopPropagation();
      close();
    }
  };
  return (
    <span ref={wrap} className={styles.menuWrap}>
      <button
        ref={trigger}
        type="button"
        className={`${styles.button} ${styles.menuTrigger}`}
        data-variant="quiet"
        aria-label={label}
        title={label}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        onClick={() => setOpen((current) => !current)}
      >
        <Ellipsis size={16} aria-hidden="true" />
      </button>
      {open && (
        <div id={menuId} className={styles.menu} role="menu" aria-label={label} onKeyDown={onKey}>
          {items.map((item) => (
            <button
              key={item.label}
              type="button"
              role="menuitem"
              tabIndex={-1}
              className={styles.menuItem}
              data-destructive={item.destructive || undefined}
              onClick={() => {
                close();
                item.run();
              }}
            >
              {item.label}
            </button>
          ))}
        </div>
      )}
    </span>
  );
}

/** A note across the top of a page, such as a settings file that does not parse. */
export function Banner({
  tone = "warning",
  children,
}: {
  tone?: "warning" | "danger" | "info";
  children: ReactNode;
}) {
  return (
    <div className={styles.banner} data-tone={tone} role={tone === "info" ? "status" : "alert"}>
      <Glyph name={tone === "info" ? "info" : "warning"} size={16} />
      <div>{children}</div>
    </div>
  );
}

export interface ConfirmDialogProps {
  title: string;
  message?: ReactNode;
  confirmLabel: string;
  destructive?: boolean;
  /** Turns the confirm button off, such as while a choice is missing. */
  confirmDisabled?: boolean;
  /** A wider dialog that scrolls, for previews of what changes. */
  wide?: boolean;
  /** Extra controls, such as an option for what to keep. */
  children?: ReactNode;
  onConfirm(): void;
  onCancel(): void;
}

/**
 * Asks before something that cannot be undone. Focus starts on Cancel and stays in the
 * dialog; Escape cancels.
 */
export function ConfirmDialog({
  title,
  message,
  confirmLabel,
  destructive = false,
  confirmDisabled = false,
  wide = false,
  children,
  onConfirm,
  onCancel,
}: ConfirmDialogProps) {
  const titleId = useId();
  const messageId = useId();
  const dialogRef = useRef<HTMLDivElement>(null);
  const cancelRef = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    cancelRef.current?.focus();
    return () => previous?.focus?.();
  }, []);

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      onCancel();
      return;
    }
    if (event.key !== "Tab") return;
    const focusable = dialogRef.current?.querySelectorAll<HTMLElement>(
      "button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex='-1'])",
    );
    if (!focusable?.length) return;
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    if (event.shiftKey && document.activeElement === first) {
      event.preventDefault();
      last?.focus();
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault();
      first?.focus();
    }
  };

  return (
    <div className={styles.scrim}>
      {/* biome-ignore lint/a11y/noNoninteractiveElementInteractions: the dialog keeps focus inside and closes on Escape. */}
      <div
        ref={dialogRef}
        className={styles.dialog}
        data-wide={wide || undefined}
        role="alertdialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={message ? messageId : undefined}
        onKeyDown={onKeyDown}
      >
        <h2 id={titleId} className={styles.dialogTitle}>
          {title}
        </h2>
        {message && (
          <p id={messageId} className={styles.dialogMessage}>
            {message}
          </p>
        )}
        {children}
        <div className={styles.dialogButtons}>
          <Button ref={cancelRef} onClick={onCancel}>
            Cancel
          </Button>
          <Button
            variant={destructive ? "danger" : "primary"}
            disabled={confirmDisabled}
            onClick={onConfirm}
          >
            {confirmLabel}
          </Button>
        </div>
      </div>
    </div>
  );
}

/**
 * A value shown in monospace, selectable: a command (`<Path>spellbar toggle</Path>`) or a
 * file system path (`<Path path={folder} />`), which shows as `~/…` inside the home folder
 * with the full path as its tooltip.
 */
export function Path({ children, path }: { children?: ReactNode; path?: string }) {
  if (path !== undefined) {
    const shown = displayPath(path);
    return (
      <code className={styles.path} title={shown === path ? undefined : path}>
        {shown}
      </code>
    );
  }
  return <code className={styles.path}>{children}</code>;
}
