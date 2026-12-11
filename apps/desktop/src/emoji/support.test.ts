import { describe, expect, it } from "vitest";
import { newestDrawn } from "./support";

const probes = ["13.0", "13.1", "14.0", "15.0", "15.1"].map((version) => ({
  version,
  glyph: `glyph ${version}`,
}));

describe("newestDrawn", () => {
  it("stops at the first version the font lacks", () => {
    const drawn = new Set(["glyph 13.0", "glyph 13.1", "glyph 14.0", "glyph 15.1"]);
    expect(newestDrawn(probes, (glyph) => drawn.has(glyph))).toBe("14.0");
  });

  it("reports the newest version when everything is drawn, and null when nothing is", () => {
    expect(newestDrawn(probes, () => true)).toBe("15.1");
    expect(newestDrawn(probes, () => false)).toBeNull();
  });
});
