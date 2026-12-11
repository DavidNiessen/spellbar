import type { ScoredItem, SearchResponse, Section } from "../ipc/types";

/** One line of the result list: a section heading or a result. */
export type Row =
  | { type: "header"; key: string; title: string }
  | { type: "item"; key: string; index: number; section: Section; result: ScoredItem };

/** Flattens sections into rows. `index` counts results only, which is what selection uses. */
export function toRows(response: SearchResponse | null): Row[] {
  if (!response) return [];
  const rows: Row[] = [];
  let index = 0;
  for (const section of response.sections) {
    rows.push({ type: "header", key: `header:${section.kind}`, title: section.title });
    for (const result of section.items) {
      rows.push({ type: "item", key: `${section.kind}:${result.item.id}`, index, section, result });
      index += 1;
    }
  }
  return rows;
}

/** The results in display order. */
export function flatResults(response: SearchResponse | null): ScoredItem[] {
  return response?.sections.flatMap((section) => section.items) ?? [];
}

/** Index of the first result of the next (`+1`) or previous (`-1`) section. */
export function sectionJump(
  response: SearchResponse | null,
  selected: number,
  direction: 1 | -1,
): number {
  if (!response) return selected;
  const starts: number[] = [];
  let index = 0;
  for (const section of response.sections) {
    if (section.items.length) starts.push(index);
    index += section.items.length;
  }
  if (direction === 1) return starts.find((start) => start > selected) ?? selected;
  const current = starts.filter((start) => start <= selected).at(-1) ?? 0;
  if (current < selected) return current;
  return starts.filter((start) => start < current).at(-1) ?? current;
}
