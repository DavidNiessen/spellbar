import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { App } from "./App";

describe("App", () => {
  it("renders a labelled search field that accepts input", () => {
    render(<App />);
    const input = screen.getByLabelText("Search");
    fireEvent.change(input, { target: { value: "term" } });
    expect(input).toHaveProperty("value", "term");
  });
});
