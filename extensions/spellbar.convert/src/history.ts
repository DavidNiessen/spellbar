// The last conversions, kept in the plugin's storage.
import { LocalStorage } from "@spellbar/api";

export interface Conversion {
  value: number;
  from: string;
  to: string;
  /** When it was made, in milliseconds. */
  at: number;
}

const KEY = "history";
export const HISTORY_LIMIT = 30;

export async function loadHistory(): Promise<Conversion[]> {
  const text = await LocalStorage.getItem<string>(KEY);
  try {
    return text ? (JSON.parse(text) as Conversion[]) : [];
  } catch {
    return [];
  }
}

/** Adds a conversion at the top; the same one again moves up instead of repeating. */
export async function remember(
  conversion: Omit<Conversion, "at">,
  now = Date.now(),
): Promise<void> {
  const history = await loadHistory();
  const same = (other: Conversion) =>
    other.value === conversion.value &&
    other.from === conversion.from &&
    other.to === conversion.to;
  const next = [{ ...conversion, at: now }, ...history.filter((other) => !same(other))];
  await LocalStorage.setItem(KEY, JSON.stringify(next.slice(0, HISTORY_LIMIT)));
}

export async function clearHistory(): Promise<void> {
  await LocalStorage.removeItem(KEY);
}
