// The geometry the window layout editor draws: regions of a display's work area as shares,
// read from and written to the notation of the window layouts file ("60%", 0.6, "640px").
// The main process does the real placement; this is only for the picture and the picker.

import type { WindowRegionFields } from "../types";

/** A region as shares of the work area, from 0 to 1. */
export interface Shares {
  x: number;
  y: number;
  width: number;
  height: number;
}

export const FULL_REGION: WindowRegionFields = {
  x: "0%",
  y: "0%",
  width: "100%",
  height: "100%",
};

/**
 * A length as a share of `length` units, or `null` when it is not valid: "60%" and 0.6 are
 * shares, "640" and "640px" are units.
 */
export function lengthShare(text: string, length: number): number | null {
  const value = text.trim();
  const percent = /^(\d+(?:\.\d+)?)\s*%$/.exec(value);
  if (percent) {
    const share = Number(percent[1]) / 100;
    return share <= 1 ? share : null;
  }
  const units = /^(\d+)\s*(?:px)?$/.exec(value);
  if (units) return length > 0 ? Math.min(Number(units[1]) / length, 1) : null;
  if (/^\d*\.\d+$/.test(value)) {
    const share = Number(value);
    return share <= 1 ? share : null;
  }
  return null;
}

/** The shares of a region on a work area of `width` × `height`, kept inside it. */
export function regionShares(
  region: WindowRegionFields,
  width: number,
  height: number,
): Shares | null {
  const x = lengthShare(region.x, width);
  const y = lengthShare(region.y, height);
  const w = lengthShare(region.width, width);
  const h = lengthShare(region.height, height);
  if (x === null || y === null || w === null || h === null) return null;
  const clampedW = Math.max(Math.min(w, 1), 0.001);
  const clampedH = Math.max(Math.min(h, 1), 0.001);
  return {
    x: Math.min(x, 1 - clampedW),
    y: Math.min(y, 1 - clampedH),
    width: clampedW,
    height: clampedH,
  };
}

/** A share as the file writes it: "60%", "33.33%". */
export function percent(share: number): string {
  return `${Math.round(share * 10000) / 100}%`;
}

/** Shares as region fields. */
export function sharesRegion(shares: Shares): WindowRegionFields {
  return {
    x: percent(shares.x),
    y: percent(shares.y),
    width: percent(shares.width),
    height: percent(shares.height),
  };
}

/** Rounds a share to the nearest step (0.05 is 5 %). */
export function snap(share: number, step: number): number {
  const snapped = Math.round(Math.round(share / step) * step * 10000) / 10000;
  return Math.min(Math.max(snapped, 0), 1);
}

/** The region between two points the user dragged between, snapped to `step`. */
export function dragRegion(
  from: { x: number; y: number },
  to: { x: number; y: number },
  step: number,
): Shares {
  const axis = (a: number, b: number): [number, number] => {
    let start = snap(Math.min(a, b), step);
    let end = snap(Math.max(a, b), step);
    if (end - start < step) {
      end = Math.min(start + step, 1);
      start = end - step;
    }
    return [start, end];
  };
  const [left, right] = axis(from.x, to.x);
  const [top, bottom] = axis(from.y, to.y);
  const tidy = (share: number) => Math.round(share * 10000) / 10000;
  return { x: left, y: top, width: tidy(right - left), height: tidy(bottom - top) };
}

/**
 * Where a built-in position puts a window, as shares of a landscape work area (portrait
 * displays stack thirds and sixths, which the picture does not show). Positions that keep
 * the window's size are drawn at a typical size.
 */
export function positionShares(position: string): Shares | null {
  const cell = (column: number, columns: number, row: number, rows: number, span = 1) => ({
    x: column / columns,
    y: row / rows,
    width: span / columns,
    height: 1 / rows,
  });
  const sixths = [
    "top-left",
    "top-center",
    "top-right",
    "bottom-left",
    "bottom-center",
    "bottom-right",
  ];
  const sixth = sixths.findIndex((name) => position === `${name}-sixth`);
  if (sixth >= 0) return cell(sixth % 3, 3, Math.floor(sixth / 3), 2);
  switch (position) {
    case "left-half":
      return cell(0, 2, 0, 1);
    case "right-half":
      return cell(1, 2, 0, 1);
    case "top-half":
      return { x: 0, y: 0, width: 1, height: 0.5 };
    case "bottom-half":
      return { x: 0, y: 0.5, width: 1, height: 0.5 };
    case "first-third":
      return cell(0, 3, 0, 1);
    case "center-third":
      return cell(1, 3, 0, 1);
    case "last-third":
      return cell(2, 3, 0, 1);
    case "first-two-thirds":
      return cell(0, 3, 0, 1, 2);
    case "center-two-thirds":
      return { x: 1 / 6, y: 0, width: 2 / 3, height: 1 };
    case "last-two-thirds":
      return cell(1, 3, 0, 1, 2);
    case "top-left-quarter":
      return cell(0, 2, 0, 2);
    case "top-right-quarter":
      return cell(1, 2, 0, 2);
    case "bottom-left-quarter":
      return cell(0, 2, 1, 2);
    case "bottom-right-quarter":
      return cell(1, 2, 1, 2);
    case "maximize":
      return { x: 0, y: 0, width: 1, height: 1 };
    case "almost-maximize":
      return { x: 0.05, y: 0.05, width: 0.9, height: 0.9 };
    case "maximize-height":
      return { x: 0.3, y: 0, width: 0.4, height: 1 };
    case "center":
      return { x: 0.25, y: 0.2, width: 0.5, height: 0.6 };
    case "reasonable-size":
      return { x: 0.2, y: 0.125, width: 0.6, height: 0.75 };
    default:
      return null;
  }
}

/** A short description of a region: "60% × 100%", "Left Half". */
export function describePlacement(
  position: string,
  region: WindowRegionFields,
  positions: readonly { name: string; title: string }[],
): string {
  if (position) return positions.find((other) => other.name === position)?.title ?? position;
  const at = region.x === "0%" && region.y === "0%" ? "" : ` at ${region.x}, ${region.y}`;
  return `${region.width} × ${region.height}${at}`;
}

/** How a display choice reads: "Current Display", "Display 2". */
export function describeDisplay(display: string): string {
  const value = display.trim().toLowerCase();
  if (!value || value === "current") return "Current Display";
  if (value === "primary" || value === "main" || value === "1") return "Primary Display";
  return `Display ${value}`;
}
