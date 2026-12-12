import type {
  Accessory,
  ActionSpec,
  FieldError,
  FormField,
  FormValue,
  FormValues,
  FormView,
  GridItem,
  GridView,
  Icon,
  ItemKind,
  ListItem,
  ListView,
  ScoredItem,
  SearchResponse,
  SectionKind,
  TextRange,
} from "../ipc/types";

/** What a list row shows, whether it is a root search result or a row of a view. */
/** The action the app adds to root items a link can run; it needs no argument values. */
export const COPY_DEEP_LINK = "copy-deep-link";

export interface Entry {
  id: string;
  title: string;
  subtitle: string | null;
  icon: Icon;
  /** Picks the default icon and the kind label; rows of views are `other`. */
  kind: ItemKind;
  alias: string | null;
  /** The global hotkey the user gave a root result, such as `Ctrl+Alt+T`. */
  hotkey: string | null;
  accessories: Accessory[];
  matchRanges: TextRange[];
  actions: ActionSpec[];
}

/** One line of a list: a section heading or an entry. */
export type Row =
  | { type: "header"; key: string; title: string }
  | {
      type: "item";
      key: string;
      /** Position among the entries (headers not counted), which is what selection uses. */
      index: number;
      /** The section kind for root results; `null` in views. */
      section: SectionKind | null;
      entry: Entry;
    };

/** A root search result together with the section it is listed in. */
export interface Result {
  result: ScoredItem;
  section: SectionKind;
}

function resultEntry({ item, matchRanges }: ScoredItem): Entry {
  return { ...item, matchRanges };
}

function listEntry(item: ListItem): Entry {
  return { ...item, kind: "other", alias: null, hotkey: null };
}

/** Root search rows: every section with its heading. */
export function toRows(response: SearchResponse | null): Row[] {
  if (!response) return [];
  const rows: Row[] = [];
  let index = 0;
  for (const section of response.sections) {
    rows.push({ type: "header", key: `header:${section.kind}`, title: section.title });
    for (const result of section.items) {
      rows.push({
        type: "item",
        key: `${section.kind}:${result.item.id}`,
        index,
        section: section.kind,
        entry: resultEntry(result),
      });
      index += 1;
    }
  }
  return rows;
}

/** The root results in display order. */
export function flatResults(response: SearchResponse | null): Result[] {
  return (
    response?.sections.flatMap((section) =>
      section.items.map((result) => ({ result, section: section.kind })),
    ) ?? []
  );
}

/** Rows of a list view. Sections without a title get no heading. */
export function listRows(view: ListView): Row[] {
  const rows: Row[] = [];
  let index = 0;
  view.sections.forEach((section, sectionIndex) => {
    if (section.items.length === 0) return;
    if (section.title) {
      rows.push({ type: "header", key: `header:${sectionIndex}`, title: section.title });
    }
    for (const item of section.items) {
      rows.push({
        type: "item",
        key: `${sectionIndex}:${item.id}`,
        index,
        section: null,
        entry: listEntry(item),
      });
      index += 1;
    }
  });
  return rows;
}

/** The rows of a list view in display order. */
export function listItems(view: ListView): ListItem[] {
  return view.sections.flatMap((section) => section.items);
}

/** The tiles of a grid view in display order. */
export function gridItems(view: GridView): GridItem[] {
  return view.sections.flatMap((section) => section.items);
}

/** Index of the first entry of each non-empty section, for section jumps. */
export function sectionStarts(sizes: number[]): number[] {
  const starts: number[] = [];
  let index = 0;
  for (const size of sizes) {
    if (size) starts.push(index);
    index += size;
  }
  return starts;
}

/** Index of the first entry of the next (`+1`) or previous (`-1`) section. */
export function sectionJump(sizes: number[], selected: number, direction: 1 | -1): number {
  const starts = sectionStarts(sizes);
  if (direction === 1) return starts.find((start) => start > selected) ?? selected;
  const current = starts.filter((start) => start <= selected).at(-1) ?? 0;
  if (current < selected) return current;
  return starts.filter((start) => start < current).at(-1) ?? current;
}

/** Number of entries per section of a root search response. */
export function responseSizes(response: SearchResponse | null): number[] {
  return response?.sections.map((section) => section.items.length) ?? [];
}

/** Position of a tile on screen: each section starts a new line of `columns` tiles. */
interface Cell {
  line: number;
  column: number;
}

function gridCells(sizes: number[], columns: number): Cell[] {
  const cells: Cell[] = [];
  let line = 0;
  for (const size of sizes) {
    for (let i = 0; i < size; i++) {
      cells.push({ line: line + Math.floor(i / columns), column: i % columns });
    }
    if (size) line += Math.ceil(size / columns);
  }
  return cells;
}

/**
 * The tile reached from `index` with the arrow keys. Left and right step through the tiles
 * in order (crossing lines and sections); up and down keep the column, landing on the last
 * tile of a shorter line, and stay put at the top and bottom.
 */
export function gridMove(
  sizes: number[],
  columns: number,
  index: number,
  direction: "left" | "right" | "up" | "down",
): number {
  const cells = gridCells(sizes, Math.max(1, columns));
  const from = cells[index];
  if (!from) return index;
  if (direction === "left") return Math.max(0, index - 1);
  if (direction === "right") return Math.min(cells.length - 1, index + 1);
  const targetLine = from.line + (direction === "down" ? 1 : -1);
  let best = -1;
  cells.forEach((cell, i) => {
    if (cell.line === targetLine && cell.column <= from.column) best = i;
  });
  return best === -1 ? index : best;
}

/** Index of the entry with `id`, or 0 when it is absent. */
export function indexOfId(ids: string[], id: string | null | undefined): number {
  if (id == null) return 0;
  return Math.max(0, ids.indexOf(id));
}

/** A form field that takes input (not a description or separator). */
export type FormInput = Exclude<FormField, { type: "description" } | { type: "separator" }>;

/** The fields of a form that take input, in order. */
export function formInputs(view: FormView): FormInput[] {
  return view.fields.filter(
    (field): field is FormInput => field.type !== "description" && field.type !== "separator",
  );
}

/** Options of a dropdown field, in display order. */
function dropdownOptions(field: Extract<FormField, { type: "dropdown" }>) {
  return field.sections.flatMap((section) => section.options);
}

/**
 * The value a field starts with. A dropdown starts with its default value if that is one of
 * its options, otherwise empty when it has a placeholder, otherwise its first option.
 */
export function defaultFormValue(field: FormInput): FormValue {
  if (field.type !== "dropdown") return field.defaultValue;
  const options = dropdownOptions(field);
  if (field.defaultValue != null && options.some((option) => option.value === field.defaultValue))
    return field.defaultValue;
  if (field.placeholder != null) return "";
  return options[0]?.value ?? "";
}

/**
 * The values of a form: what the user changed, and the default for every other field. Edits
 * are kept by field ID, so they survive the view being rendered again.
 */
export function formValues(
  view: FormView,
  edited: Readonly<Record<string, FormValue>>,
): FormValues {
  const values: FormValues = {};
  for (const field of formInputs(view)) {
    values[field.id] = Object.hasOwn(edited, field.id)
      ? (edited[field.id] as FormValue)
      : defaultFormValue(field);
  }
  return values;
}

/** The message for an empty required field; the main process words it the same way. */
export function requiredMessage(title: string): string {
  return title.trim() ? `${title} is required` : "This field is required";
}

/** Messages for the required fields that are empty, by field ID. */
export function missingRequired(view: FormView, values: FormValues): Record<string, string> {
  const errors: Record<string, string> = {};
  for (const field of formInputs(view)) {
    if (field.type === "checkbox" || !field.required) continue;
    const value = values[field.id];
    if (typeof value !== "string" || !value.trim()) errors[field.id] = requiredMessage(field.title);
  }
  return errors;
}

/** Field errors from the main process, by field ID; the first message for a field wins. */
export function fieldErrors(errors: FieldError[]): Record<string, string> {
  const byField: Record<string, string> = {};
  for (const error of errors) byField[error.field] ??= error.message;
  return byField;
}
