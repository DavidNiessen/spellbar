/**
 * Store screenshots of a theme, drawn from the same tokens and layout as the live preview:
 * the bar with results and a toast beside a form, over a desktop, once per appearance. They
 * are drawn on a canvas rather than captured from the page, so they come out the same on
 * every computer and the webview never has to read its own pixels.
 */

import {
  type Appearance,
  type Platform,
  parseColor,
  type ThemeFile,
  themeAppearances,
  themeTokens,
} from "@spellbar/ui";

export const SHOT_WIDTH = 1280;
export const SHOT_HEIGHT = 720;

/** Whether keys are drawn as on a Mac; set per call of `drawThemeShot`. */
let mac = false;

type Tokens = Record<string, string>;

/** A token as a color the canvas takes for sure: `rgba(r, g, b, a)`. */
function paint(tokens: Tokens, name: string, fallback = "#000"): string {
  const color = parseColor(tokens[name] ?? "") ?? parseColor(fallback);
  if (!color) return fallback;
  return `rgba(${Math.round(color.r)}, ${Math.round(color.g)}, ${Math.round(color.b)}, ${color.a})`;
}

function px(tokens: Tokens, name: string, fallback: number): number {
  const value = Number.parseFloat(tokens[name] ?? "");
  return Number.isFinite(value) ? value : fallback;
}

function roundRect(
  context: CanvasRenderingContext2D,
  x: number,
  y: number,
  width: number,
  height: number,
  radius: number,
) {
  const r = Math.max(0, Math.min(radius, width / 2, height / 2));
  context.beginPath();
  context.moveTo(x + r, y);
  context.arcTo(x + width, y, x + width, y + height, r);
  context.arcTo(x + width, y + height, x, y + height, r);
  context.arcTo(x, y + height, x, y, r);
  context.arcTo(x, y, x + width, y, r);
  context.closePath();
}

/** Flat shapes on a flat color: a desktop that compresses well and shows translucency. */
function wallpaper(context: CanvasRenderingContext2D, appearance: Appearance) {
  const dark = appearance === "dark";
  context.fillStyle = dark ? "#151a24" : "#e9e4dc";
  context.fillRect(0, 0, SHOT_WIDTH, SHOT_HEIGHT);
  const blobs: [number, number, number, string, string][] = [
    [220, 170, 260, "#e8a3b4", "#5b2a63"],
    [1060, 210, 300, "#94c5ea", "#1d4f7a"],
    [760, 690, 280, "#b4dfa9", "#1f5a43"],
  ];
  for (const [x, y, r, light, darkColor] of blobs) {
    context.beginPath();
    context.arc(x, y, r, 0, Math.PI * 2);
    context.fillStyle = dark ? darkColor : light;
    context.fill();
  }
}

interface Panel {
  x: number;
  y: number;
  width: number;
  height: number;
}

function panel(context: CanvasRenderingContext2D, tokens: Tokens, { x, y, width, height }: Panel) {
  const radius = px(tokens, "radius-lg", 14);
  context.save();
  context.shadowColor = "rgba(0, 0, 0, 0.28)";
  context.shadowBlur = 40;
  context.shadowOffsetY = 16;
  roundRect(context, x, y, width, height, radius);
  context.fillStyle = paint(tokens, "panel-translucent");
  context.fill();
  context.restore();
  roundRect(context, x + 0.5, y + 0.5, width - 1, height - 1, radius);
  context.strokeStyle = paint(tokens, "panel-border");
  context.lineWidth = 1;
  context.stroke();
}

function text(
  context: CanvasRenderingContext2D,
  value: string,
  x: number,
  y: number,
  { size, color, weight = 400, font, align = "left" }: TextStyle,
) {
  context.font = `${weight} ${size}px ${font}`;
  context.fillStyle = color;
  context.textAlign = align;
  context.textBaseline = "middle";
  context.fillText(value, x, y);
  return context.measureText(value).width;
}

interface TextStyle {
  size: number;
  color: string;
  weight?: number;
  font: string;
  align?: CanvasTextAlign;
}

function separator(
  context: CanvasRenderingContext2D,
  tokens: Tokens,
  x: number,
  y: number,
  w: number,
) {
  context.fillStyle = paint(tokens, "separator");
  context.fillRect(x, y, w, 1);
}

function kbd(
  context: CanvasRenderingContext2D,
  tokens: Tokens,
  font: string,
  label: string,
  right: number,
  y: number,
) {
  context.font = `500 12px ${font}`;
  const width = Math.max(22, context.measureText(label).width + 12);
  roundRect(context, right - width, y - 11, width, 22, 5);
  context.fillStyle = paint(tokens, "kbd-bg");
  context.fill();
  context.strokeStyle = paint(tokens, "kbd-border");
  context.stroke();
  text(context, label, right - width / 2, y, {
    size: 12,
    color: paint(tokens, "text-secondary"),
    weight: 500,
    font,
    align: "center",
  });
  return width;
}

function footer(
  context: CanvasRenderingContext2D,
  tokens: Tokens,
  font: string,
  box: Panel,
  toast: { message: string; failure: boolean },
  primary: string,
) {
  const actionsKey = mac ? "⌘K" : "Ctrl K";
  const height = px(tokens, "bar-footer-height", 40);
  const top = box.y + box.height - height;
  const middle = top + height / 2;
  const size = px(tokens, "text-sm", 13);
  separator(context, tokens, box.x, top, box.width);
  context.beginPath();
  context.arc(box.x + 22, middle, 6, 0, Math.PI * 2);
  context.fillStyle = paint(tokens, toast.failure ? "danger" : "success");
  context.fill();
  text(context, toast.message, box.x + 36, middle, {
    size,
    color: paint(tokens, "text-secondary"),
    font,
  });
  let right = box.x + box.width - 16;
  right -= kbd(context, tokens, font, actionsKey, right, middle) + 6;
  right -= text(context, "Actions", right, middle, {
    size,
    color: paint(tokens, "text-secondary"),
    font,
    align: "right",
  });
  right -= 18;
  right -= kbd(context, tokens, font, "↵", right, middle) + 6;
  text(context, primary, right, middle, {
    size,
    color: paint(tokens, "text-primary"),
    weight: 500,
    font,
    align: "right",
  });
}

const ROWS: { title: string; subtitle: string; tag?: string; section?: string }[] = [
  { section: "Commands", title: "Calendar", subtitle: "Today's events", tag: "3 today" },
  { title: "Clipboard History", subtitle: "Spellbar", tag: "cl" },
  { title: "Pick Color", subtitle: "Color" },
  { section: "Files", title: "Release notes.md", subtitle: "~/Documents" },
  { title: "Start Timer", subtitle: "25 minutes" },
];

function bar(context: CanvasRenderingContext2D, tokens: Tokens, font: string, box: Panel) {
  panel(context, tokens, box);
  const search = px(tokens, "bar-search-height", 56);
  const row = px(tokens, "bar-row-height", 44);
  const section = px(tokens, "bar-section-height", 28);
  const md = px(tokens, "text-md", 14);
  const radius = px(tokens, "radius-md", 8);
  // The search field: what was typed and the caret.
  const typed = text(context, "cal", box.x + 24, box.y + search / 2, {
    size: 18,
    color: paint(tokens, "text-primary"),
    font,
  });
  context.fillStyle = paint(tokens, "accent");
  context.fillRect(box.x + 26 + typed, box.y + search / 2 - 11, 2, 22);
  separator(context, tokens, box.x, box.y + search, box.width);

  let y = box.y + search;
  ROWS.forEach((entry, index) => {
    if (entry.section) {
      text(context, entry.section, box.x + 20, y + section - 10, {
        size: px(tokens, "text-xs", 12),
        color: paint(tokens, "text-tertiary"),
        weight: 600,
        font,
      });
      y += section;
    }
    const left = box.x + 8;
    const width = box.width - 16;
    if (index === 0) {
      roundRect(context, left, y, width, row, radius);
      context.fillStyle = paint(tokens, "row-selected");
      context.fill();
    }
    const middle = y + row / 2;
    roundRect(context, left + 12, middle - 12, 24, 24, 6);
    context.fillStyle = paint(tokens, "accent-soft");
    context.fill();
    roundRect(context, left + 18, middle - 6, 12, 12, 3);
    context.fillStyle = paint(tokens, "accent");
    context.fill();
    const title = text(context, entry.title, left + 48, middle, {
      size: md,
      color: paint(tokens, "text-primary"),
      weight: index === 0 ? 600 : 400,
      font,
    });
    text(context, entry.subtitle, left + 48 + title + 10, middle, {
      size: px(tokens, "text-sm", 13),
      color: paint(tokens, "text-secondary"),
      font,
    });
    if (entry.tag) {
      context.font = `500 12px ${font}`;
      const tagWidth = context.measureText(entry.tag).width + 14;
      roundRect(context, left + width - 12 - tagWidth, middle - 10, tagWidth, 20, 10);
      context.fillStyle = paint(tokens, entry.tag === "cl" ? "accent-soft" : "kbd-bg");
      context.fill();
      text(context, entry.tag, left + width - 12 - tagWidth / 2, middle, {
        size: 12,
        color: paint(tokens, entry.tag === "cl" ? "accent-strong" : "text-secondary"),
        weight: 500,
        font,
        align: "center",
      });
    }
    y += row;
  });
  footer(context, tokens, font, box, { message: "Copied to clipboard", failure: false }, "Open");
}

function form(context: CanvasRenderingContext2D, tokens: Tokens, font: string, box: Panel) {
  panel(context, tokens, box);
  const md = px(tokens, "text-md", 14);
  const sm = px(tokens, "text-sm", 13);
  const radius = px(tokens, "radius-sm", 6);
  text(context, "Create an event in your calendar.", box.x + 24, box.y + 36, {
    size: md,
    color: paint(tokens, "text-secondary"),
    font,
  });
  const fields: [string, string, string | null][] = [
    ["Title", "Design review", null],
    ["Calendar", "Work", null],
    ["Location", "", "Location is required"],
  ];
  let y = box.y + 70;
  for (const [label, value, error] of fields) {
    text(context, label, box.x + 24, y + 16, {
      size: sm,
      color: paint(tokens, "text-secondary"),
      weight: 500,
      font,
    });
    const left = box.x + 120;
    const width = box.width - 144;
    roundRect(context, left, y, width, 32, radius);
    context.fillStyle = paint(tokens, "surface-raised");
    context.fill();
    context.strokeStyle = paint(tokens, error ? "danger" : "panel-border");
    context.stroke();
    text(context, value || "Room or link", left + 10, y + 16, {
      size: md,
      color: paint(tokens, value ? "text-primary" : "text-placeholder"),
      font,
    });
    y += 44;
    if (error) {
      text(context, error, left, y - 4, { size: sm, color: paint(tokens, "danger"), font });
      y += 18;
    }
  }
  // The checkbox, checked in the accent color.
  roundRect(context, box.x + 120, y + 4, 18, 18, 4);
  context.fillStyle = paint(tokens, "accent");
  context.fill();
  context.strokeStyle = paint(tokens, "accent-contrast");
  context.lineWidth = 2;
  context.beginPath();
  context.moveTo(box.x + 124, y + 13);
  context.lineTo(box.x + 128, y + 17);
  context.lineTo(box.x + 134, y + 9);
  context.stroke();
  context.lineWidth = 1;
  text(context, "Remind me 10 minutes before", box.x + 146, y + 13, {
    size: md,
    color: paint(tokens, "text-primary"),
    font,
  });
  // The submit button.
  const buttonY = y + 48;
  roundRect(context, box.x + 120, buttonY, 140, 34, radius);
  context.fillStyle = paint(tokens, "accent");
  context.fill();
  text(context, "Create Event", box.x + 190, buttonY + 17, {
    size: md,
    color: paint(tokens, "accent-contrast"),
    weight: 600,
    font,
    align: "center",
  });
  footer(
    context,
    tokens,
    font,
    box,
    { message: "Could not reach the calendar", failure: true },
    "Create Event",
  );
}

/** Draws one screenshot of `theme` in `appearance` on `canvas`. */
export function drawThemeShot(
  canvas: HTMLCanvasElement,
  theme: ThemeFile,
  appearance: Appearance,
  platform: Platform = "linux",
): boolean {
  mac = platform === "macos";
  const tokens = themeTokens(theme, appearance);
  const context = canvas.getContext("2d");
  if (!tokens || !context) return false;
  canvas.width = SHOT_WIDTH;
  canvas.height = SHOT_HEIGHT;
  const font = tokens["font-sans"] ?? "system-ui, sans-serif";
  wallpaper(context, appearance);
  bar(context, tokens, font, { x: 64, y: 96, width: 700, height: 520 });
  form(context, tokens, font, { x: 800, y: 96, width: 416, height: 520 });
  return true;
}

/** PNG screenshots of every appearance of `theme`, as `data:` URLs. */
export function themeScreenshots(
  theme: ThemeFile,
  platform: Platform = "linux",
  doc: Document = document,
): string[] {
  const shots: string[] = [];
  for (const appearance of themeAppearances(theme)) {
    const canvas = doc.createElement("canvas");
    if (drawThemeShot(canvas, theme, appearance, platform))
      shots.push(canvas.toDataURL("image/png"));
  }
  return shots;
}
