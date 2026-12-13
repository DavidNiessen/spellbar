import { cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import type { Entry } from "./model";
import { ResultRow } from "./ResultRow";

afterEach(cleanup);

const noop = () => {};

describe("ResultRow", () => {
  it("emphasises the words a content search found in the subtitle", () => {
    const entry: Entry = {
      id: "file:/home/ada/notes/budget.md",
      title: "budget.md",
      subtitle: "…the quarterly budget for the garden project…",
      subtitleRanges: [{ start: 15, end: 21 }],
      icon: { type: "file", path: "/home/ada/notes/budget.md" },
      kind: "file",
      alias: null,
      hotkey: null,
      accessories: [],
      matchRanges: [],
      actions: [],
    };
    const { container } = render(
      <ResultRow
        id="row"
        entry={entry}
        index={0}
        selected={false}
        quickKey={null}
        showQuickKey={false}
        platform="linux"
        iconUrl={() => null}
        onHover={noop}
        onRun={noop}
      />,
    );
    expect(Array.from(container.querySelectorAll("mark"), (mark) => mark.textContent)).toEqual([
      "budget",
    ]);
  });
});
