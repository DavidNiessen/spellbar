import { describe, expect, it } from "vitest";
import type { ScoredItem, SearchResponse } from "../ipc/types";
import { flatResults, sectionJump, toRows } from "./model";

const result = (id: string) => ({ item: { id } }) as unknown as ScoredItem;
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
  });
});

describe("flatResults", () => {
  it("lists results across sections in order", () => {
    expect(flatResults(response).map((r) => r.item.id)).toEqual(["a", "b", "c", "d", "e"]);
  });
});

describe("sectionJump", () => {
  it("moves to the next section's first result", () => {
    expect(sectionJump(response, 0, 1)).toBe(1);
    expect(sectionJump(response, 2, 1)).toBe(4);
    expect(sectionJump(response, 4, 1)).toBe(4);
  });

  it("moves to the current section's start, then the previous section", () => {
    expect(sectionJump(response, 3, -1)).toBe(1);
    expect(sectionJump(response, 1, -1)).toBe(0);
    expect(sectionJump(response, 0, -1)).toBe(0);
  });
});
