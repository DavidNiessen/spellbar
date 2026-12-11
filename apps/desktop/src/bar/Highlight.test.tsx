import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Highlight } from "./Highlight";

describe("Highlight", () => {
  it("marks the matched ranges", () => {
    const { container } = render(
      <Highlight
        text="Text Editor"
        ranges={[
          { start: 0, end: 2 },
          { start: 5, end: 6 },
        ]}
      />,
    );
    expect(Array.from(container.querySelectorAll("mark"), (mark) => mark.textContent)).toEqual([
      "Te",
      "E",
    ]);
    expect(container.textContent).toBe("Text Editor");
  });

  it("indexes code points, not UTF-16 units", () => {
    const { container } = render(<Highlight text="😀 café" ranges={[{ start: 2, end: 6 }]} />);
    expect(container.querySelector("mark")?.textContent).toBe("café");
  });
});
