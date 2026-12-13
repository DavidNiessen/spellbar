import { describe, expect, it } from "vitest";
import {
  describeDisplay,
  describePlacement,
  dragRegion,
  lengthShare,
  positionShares,
  regionShares,
  sharesRegion,
} from "./windowRegions";

describe("window regions", () => {
  it("reads lengths as shares of the work area", () => {
    expect(lengthShare("60%", 1000)).toBeCloseTo(0.6);
    expect(lengthShare("0.25", 1000)).toBeCloseTo(0.25);
    expect(lengthShare("640", 1280)).toBeCloseTo(0.5);
    expect(lengthShare("640px", 1280)).toBeCloseTo(0.5);
    expect(lengthShare("4000", 1280)).toBe(1);
    expect(lengthShare("150%", 1000)).toBeNull();
    expect(lengthShare("wide", 1000)).toBeNull();
  });

  it("keeps a region inside the work area", () => {
    expect(regionShares({ x: "80%", y: "0%", width: "60%", height: "100%" }, 1920, 1080)).toEqual({
      x: 0.4,
      y: 0,
      width: 0.6,
      height: 1,
    });
    expect(regionShares({ x: "0%", y: "0%", width: "?", height: "1" }, 1920, 1080)).toBeNull();
  });

  it("snaps a drag to steps in either direction", () => {
    expect(dragRegion({ x: 0.61, y: 0.98 }, { x: 0.02, y: 0.01 }, 0.05)).toEqual({
      x: 0,
      y: 0,
      width: 0.6,
      height: 1,
    });
    const click = dragRegion({ x: 0.5, y: 0.5 }, { x: 0.5, y: 0.5 }, 0.05);
    expect(click.width).toBeCloseTo(0.05);
    expect(click.height).toBeCloseTo(0.05);
    expect(sharesRegion({ x: 0, y: 0, width: 1 / 3, height: 1 })).toEqual({
      x: "0%",
      y: "0%",
      width: "33.33%",
      height: "100%",
    });
  });

  it("draws the built-in positions", () => {
    expect(positionShares("left-half")).toEqual({ x: 0, y: 0, width: 0.5, height: 1 });
    expect(positionShares("bottom-right-sixth")).toEqual({
      x: 2 / 3,
      y: 0.5,
      width: 1 / 3,
      height: 0.5,
    });
    expect(positionShares("last-two-thirds")?.x).toBeCloseTo(1 / 3);
    expect(positionShares("next-display")).toBeNull();
  });

  it("describes placements and displays", () => {
    const positions = [{ name: "left-half", title: "Left Half" }];
    const region = { x: "0%", y: "0%", width: "60%", height: "100%" };
    expect(describePlacement("left-half", region, positions)).toBe("Left Half");
    expect(describePlacement("", region, positions)).toBe("60% × 100%");
    expect(describePlacement("", { ...region, x: "40%" }, positions)).toBe("60% × 100% at 40%, 0%");
    expect(describeDisplay("current")).toBe("Current Display");
    expect(describeDisplay("1")).toBe("Primary Display");
    expect(describeDisplay("2")).toBe("Display 2");
  });
});
