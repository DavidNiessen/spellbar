import { describe, expect, it } from "vitest";
import type { ListView, ScoredItem, SearchResponse } from "../ipc/types";
import {
  flatResults,
  gridMove,
  indexOfId,
  listRows,
  responseSizes,
  sectionJump,
  toRows,
} from "./model";

const result = (id: string) =>
  ({ item: { id, title: id, actions: [] }, matchRanges: [] }) as unknown as ScoredItem;
const response: SearchResponse = {
  sections: [
    { kind: "answer", title: "Calculator", items: [result("a")] },
    { kind: "applications", title: "Applications", items: [result("b"), result("c"), result("d")] },
    { kind: "files", title: "Files", items: [result("e")] },
  ],
};

describe("toRows", () => {
  it("interleaves headers and indexes results only", () => {
    const rows = toRows(response);
    expect(rows.map((row) => row.type)).toEqual([
      "header",
      "item",
      "header",
      "item",
      "item",
      "item",
      "header",
      "item",
    ]);
    expect(rows.filter((row) => row.type === "item").map((row) => row.index)).toEqual([
      0, 1, 2, 3, 4,
    ]);
    const first = rows[1];
    expect(first?.type === "item" && first.section).toBe("answer");
  });
});

describe("flatResults", () => {
  it("lists results across sections in order, with their section", () => {
    expect(flatResults(response).map((r) => `${r.section}:${r.result.item.id}`)).toEqual([
      "answer:a",
      "applications:b",
      "applications:c",
      "applications:d",
      "files:e",
    ]);
  });
});

describe("listRows", () => {
  it("gives headings only to titled, non-empty sections", () => {
    const item = (id: string) => ({
      id,
      title: id,
      subtitle: null,
      icon: { type: "none" as const },
      keywords: [],
      accessories: [],
      actions: [],
      detail: null,
      matchRanges: [],
    });
    const view = {
      sections: [
        { title: null, items: [item("a")] },
        { title: "Empty", items: [] },
        { title: "More", items: [item("b"), item("c")] },
      ],
    } as unknown as ListView;
    const rows = listRows(view);
    expect(rows.map((row) => (row.type === "header" ? `# ${row.title}` : row.entry.id))).toEqual([
      "a",
      "# More",
      "b",
      "c",
    ]);
    expect(rows.flatMap((row) => (row.type === "item" ? [row.index] : []))).toEqual([0, 1, 2]);
  });
});

describe("sectionJump", () => {
  const sizes = responseSizes(response);

  it("moves to the next section's first result", () => {
    expect(sectionJump(sizes, 0, 1)).toBe(1);
    expect(sectionJump(sizes, 2, 1)).toBe(4);
    expect(sectionJump(sizes, 4, 1)).toBe(4);
  });

  it("moves to the current section's start, then the previous section", () => {
    expect(sectionJump(sizes, 3, -1)).toBe(1);
    expect(sectionJump(sizes, 1, -1)).toBe(0);
    expect(sectionJump(sizes, 0, -1)).toBe(0);
  });

  it("skips empty sections", () => {
    expect(sectionJump([2, 0, 3], 0, 1)).toBe(2);
  });
});

describe("gridMove", () => {
  // Two sections of 4 columns: tiles 0-5 on lines 0-1, tiles 6-8 on line 2.
  //   0 1 2 3
  //   4 5
  //   6 7 8
  const sizes = [6, 3];

  it("steps through tiles in order with left and right", () => {
    expect(gridMove(sizes, 4, 3, "right")).toBe(4);
    expect(gridMove(sizes, 4, 6, "left")).toBe(5);
    expect(gridMove(sizes, 4, 0, "left")).toBe(0);
    expect(gridMove(sizes, 4, 8, "right")).toBe(8);
  });

  it("keeps the column with up and down, across sections", () => {
    expect(gridMove(sizes, 4, 1, "down")).toBe(5);
    expect(gridMove(sizes, 4, 5, "down")).toBe(7);
    expect(gridMove(sizes, 4, 7, "up")).toBe(5);
    expect(gridMove(sizes, 4, 2, "up")).toBe(2);
    expect(gridMove(sizes, 4, 8, "down")).toBe(8);
  });

  it("lands on the last tile of a shorter line", () => {
    expect(gridMove(sizes, 4, 3, "down")).toBe(5);
    expect(gridMove(sizes, 4, 2, "down")).toBe(5);
  });
});

describe("indexOfId", () => {
  it("finds an ID or falls back to the first entry", () => {
    expect(indexOfId(["a", "b"], "b")).toBe(1);
    expect(indexOfId(["a", "b"], "z")).toBe(0);
    expect(indexOfId(["a", "b"], null)).toBe(0);
  });
});
