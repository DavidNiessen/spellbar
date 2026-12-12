import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockBackend } from "../ipc/mock";
import type { ScoredItem, SearchResponse, Section, SectionKind } from "../ipc/types";
import { BarApp } from "./BarApp";
import { SETTLE_MS } from "./model";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const scored = (id: string, title: string): ScoredItem =>
  ({
    item: {
      id,
      title,
      subtitle: null,
      icon: { type: "none" },
      kind: id.startsWith("web:") ? "command" : "file",
      alias: null,
      hotkey: null,
      accessories: [],
      actions: [{ id: "open", title: "Open", shortcut: null, style: "default" }],
      arguments: [],
    },
    matchRanges: [],
  }) as unknown as ScoredItem;

const section = (kind: SectionKind, title: string, items: ScoredItem[]): Section => ({
  kind,
  title,
  items,
});

const WEB = section("fallback", "Use “report” with", [scored("web:search", "Search the Web")]);
const NOTES = scored("files:notes", "notes.md");
const REPORT = scored("files:report", "report.pdf");
const DRAFT = scored("files:draft", "draft.odt");
const APP = scored("apps:reporter", "Reporter");

/**
 * A backend whose root search answers "report" in batches, like content search or a slow
 * provider: `batches[n]` is what the n-th search for the query returns (the last one
 * repeats); `arrive()` tells the bar that results changed, as the main process does.
 */
function setup(batches: SearchResponse[]) {
  const backend = createMockBackend();
  let calls = 0;
  const search = backend.search.bind(backend);
  vi.spyOn(backend, "search").mockImplementation(async (query, scope) => {
    if (query !== "report") return search(query, scope);
    const batch = batches[Math.min(calls, batches.length - 1)];
    calls += 1;
    if (!batch) throw new Error("no batch");
    return batch;
  });
  let changed: (() => void) | null = null;
  vi.spyOn(backend, "onResultsChanged").mockImplementation((listener) => {
    changed = listener;
    return () => {
      changed = null;
    };
  });
  const runAction = vi.spyOn(backend, "runAction");
  const user = userEvent.setup({ advanceTimers: (ms) => vi.advanceTimersByTime(ms) });
  render(<BarApp backend={backend} platform="linux" vibrancy={false} startShown />);
  const input = screen.getByRole("combobox", { name: "Search for apps and commands" });
  /** The next batch arrives once the settle window is over (or `afterMs`). */
  const arrive = async (afterMs = SETTLE_MS * 4) => {
    await act(async () => {
      vi.advanceTimersByTime(afterMs);
      changed?.();
    });
  };
  return { user, input, arrive, runAction };
}

const response = (...sections: Section[]): SearchResponse => ({ sections, scope: null });

function titles() {
  return within(screen.getByRole("listbox", { name: "Results" }))
    .queryAllByRole("option")
    .map((option) => option.textContent?.trim() ?? "");
}

function selectedTitle() {
  return within(screen.getByRole("listbox", { name: "Results" }))
    .queryAllByRole("option")
    .find((option) => option.getAttribute("aria-selected") === "true")
    ?.textContent?.trim();
}

describe("results that arrive late", () => {
  it("move an untouched selection off the fallbacks to the best result", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { user, input, arrive, runAction } = setup([
      response(WEB),
      response(section("files", "Files", [REPORT]), WEB),
    ]);
    await user.type(input, "report");
    await waitFor(() => expect(selectedTitle()).toMatch(/^Search the Web/));

    await arrive();
    await waitFor(() => expect(selectedTitle()).toMatch(/^report\.pdf/));
    await user.keyboard("{Enter}");
    expect(runAction).toHaveBeenCalledWith(
      expect.objectContaining({ query: "report", itemId: "files:report" }),
    );
  });

  it("follow the best result while the selection is untouched", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { user, input, arrive } = setup([
      response(section("files", "Files", [REPORT]), WEB),
      response(
        section("applications", "Applications", [APP]),
        section("files", "Files", [REPORT]),
        WEB,
      ),
    ]);
    await user.type(input, "report");
    await waitFor(() => expect(selectedTitle()).toMatch(/^report\.pdf/));

    await arrive();
    await waitFor(() => expect(selectedTitle()).toMatch(/^Reporter/));
    expect(titles()[0]).toMatch(/^Reporter/);
  });

  it("keep a moved selection on its item and add the late results below it", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { user, input, arrive, runAction } = setup([
      response(section("files", "Files", [REPORT, NOTES]), WEB),
      response(
        section("applications", "Applications", [APP]),
        section("files", "Files", [DRAFT, REPORT, NOTES]),
        WEB,
      ),
    ]);
    await user.type(input, "report");
    await waitFor(() => expect(selectedTitle()).toMatch(/^report\.pdf/));
    await user.keyboard("{ArrowDown}");
    expect(selectedTitle()).toMatch(/^notes\.md/);

    await arrive();
    await waitFor(() => expect(titles()).toHaveLength(5));
    // Nothing moved above the selection; the newcomers follow it, the fallbacks stay last.
    expect(titles().slice(0, 2)).toEqual([
      expect.stringMatching(/^report\.pdf/),
      expect.stringMatching(/^notes\.md/),
    ]);
    expect(selectedTitle()).toMatch(/^notes\.md/);
    expect(titles().slice(2)).toEqual([
      expect.stringMatching(/^draft\.odt/),
      expect.stringMatching(/^Reporter/),
      expect.stringMatching(/^Search the Web/),
    ]);
    await user.keyboard("{Enter}");
    expect(runAction).toHaveBeenCalledWith(
      expect.objectContaining({ query: "report", itemId: "files:notes" }),
    );

    // The next keystroke shows the regular order again.
    await user.type(input, "{Backspace}t");
    await waitFor(() => expect(titles()[0]).toMatch(/^Reporter/));
    expect(selectedTitle()).toMatch(/^Reporter/);
  });

  it("never select a fallback the user did not choose while a real result exists", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { user, input, arrive } = setup([
      response(WEB),
      response(WEB),
      response(section("files", "Files", [REPORT]), WEB),
    ]);
    await user.type(input, "report");
    await waitFor(() => expect(selectedTitle()).toMatch(/^Search the Web/));
    await arrive();
    expect(selectedTitle()).toMatch(/^Search the Web/);
    await arrive();
    await waitFor(() => expect(selectedTitle()).toMatch(/^report\.pdf/));
  });

  it("keep a fallback the user chose", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { user, input, arrive } = setup([
      response(section("files", "Files", [REPORT]), WEB),
      response(section("files", "Files", [DRAFT, REPORT]), WEB),
    ]);
    await user.type(input, "report");
    await waitFor(() => expect(selectedTitle()).toMatch(/^report\.pdf/));
    await user.keyboard("{ArrowDown}");
    expect(selectedTitle()).toMatch(/^Search the Web/);

    await arrive();
    await waitFor(() => expect(titles()).toHaveLength(3));
    expect(selectedTitle()).toMatch(/^Search the Web/);
  });
});
