import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { AnswerCard } from "./AnswerCard";
import type { Entry } from "./model";

const entry = (overrides: Partial<Entry>): Entry => ({
  id: "answer",
  title: "rgb(255, 136, 0)",
  subtitle: "#ff8800",
  icon: { type: "color", color: "#ff8800" },
  kind: "answer",
  alias: null,
  hotkey: null,
  accessories: [{ type: "tag", text: "Color" }],
  matchRanges: [],
  actions: [],
  ...overrides,
});

const noop = () => {};

afterEach(cleanup);

describe("AnswerCard", () => {
  it("shows the color of color answers", () => {
    render(<AnswerCard id="a" entry={entry({})} index={0} selected onHover={noop} onRun={noop} />);
    const swatch = screen.getByTestId("answer-swatch");
    expect(swatch.style.background).toBe("rgb(255, 136, 0)");
    expect(screen.getByText("Color")).toBeTruthy();
  });

  it("keeps the glyph for other answers", () => {
    render(
      <AnswerCard
        id="a"
        entry={entry({
          title: "84",
          subtitle: "12 * 7",
          icon: { type: "glyph", name: "calculator" },
          accessories: [],
        })}
        index={0}
        selected={false}
        onHover={noop}
        onRun={noop}
      />,
    );
    expect(screen.queryByTestId("answer-swatch")).toBeNull();
    expect(screen.getAllByText("Answer").length).toBeGreaterThan(0);
  });

  it("does not label the answer side with a pill", () => {
    render(
      <AnswerCard
        id="a"
        entry={entry({
          title: "84",
          subtitle: "12 * 7",
          accessories: [{ type: "tag", text: "Math" }],
        })}
        index={0}
        selected={false}
        onHover={noop}
        onRun={noop}
      />,
    );
    // The section header names the answer; the card only captions the question.
    expect(screen.queryByText("Answer")).toBeNull();
    expect(screen.getByText("Math")).toBeTruthy();
  });
});
