import { describe, expect, it } from "vitest";
import { isHexColor, isMediaPath } from "./media";

describe("media paths", () => {
  it("accepts the backend's paths", () => {
    expect(isMediaPath("clipboard/42")).toBe(true);
    expect(isMediaPath("color/ff8800")).toBe(true);
  });

  it("rejects anything that could leave them", () => {
    for (const path of [
      "",
      "/clipboard/1",
      "clipboard/../x",
      "a//b",
      "a/b?c",
      "a/b#c",
      "a b",
      "x/%2e%2e",
    ]) {
      expect(isMediaPath(path), path).toBe(false);
    }
  });
});

describe("hex colors", () => {
  it("accepts six and eight digits", () => {
    expect(isHexColor("#ff8800")).toBe(true);
    expect(isHexColor("#FF880080")).toBe(true);
  });

  it("rejects anything else", () => {
    for (const color of ["ff8800", "#fff", "#ff88001", "red", "#ff8800;background:url(x)"]) {
      expect(isHexColor(color), color).toBe(false);
    }
  });
});
