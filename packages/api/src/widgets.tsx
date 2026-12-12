/**
 * Widget templates (EXT-5): what a plugin's widget renders. A widget module's default export
 * is a component that returns a `<Widget>` with one template inside; the app draws it in the
 * bar's widget row, on the desktop and in the dock with its own themed components.
 *
 * ```tsx
 * export default function Status({ size }: WidgetProps) {
 *   const { data } = useFetch<{ open: number }>("https://api.example.com/status");
 *   return (
 *     <Widget title="Issues" actions={<ActionPanel><Action.OpenUrl url="https://example.com" /></ActionPanel>}>
 *       <Widget.Stat value={String(data?.open ?? "–")} label="Open issues" />
 *     </Widget>
 *   );
 * }
 * ```
 */

import { createElement, type ReactElement, type ReactNode } from "react";
import type { Icon } from "./components";

/** The sizes of the 12-column widget row: small (3 columns), medium (6) and large (12). */
export type WidgetSize = "small" | "medium" | "large";

/** What a widget component receives. */
export interface WidgetProps {
  /** The widget's name in the manifest. */
  widget: string;
  /** The size the user gave this placement. */
  size: WidgetSize;
}

/** The color role a value is drawn in; the theme decides the colors. */
export type Tone = "neutral" | "accent" | "success" | "warning" | "danger";

/** A change shown under a value. */
export interface Trend {
  direction: "up" | "down" | "flat";
  text: string;
  tone?: Tone;
}

function slot(name: string, content: ReactNode): ReactNode {
  return content === undefined || content === null || content === false
    ? null
    : createElement("slot", { name }, content);
}

export interface WidgetComponentProps {
  /** The card's heading; the manifest's title when left out. */
  title?: string;
  /** Actions of the card: the first runs on ↵ or a click, the others are in its menu. */
  actions?: ReactNode;
  /** One template: `Widget.Stat`, `Widget.Gauge`, `Widget.List` … */
  children?: ReactNode;
}

function WidgetComponent({ title, actions, children }: WidgetComponentProps): ReactElement {
  return createElement("widget", { title }, slot("actions", actions), children);
}

export interface StatProps {
  /** The value, formatted: `"42"`, `"3.4"`. */
  value: string | number;
  label?: string;
  /** Drawn smaller after the value: `"GB"`. */
  unit?: string;
  icon?: Icon;
  tone?: Tone;
  trend?: Trend;
}

export interface TileProps {
  value: string | number;
  label: string;
  icon?: Icon;
  tone?: Tone;
}

export interface GaugeProps {
  value: number;
  /** Default 0. */
  min?: number;
  /** Default 100. */
  max?: number;
  label?: string;
  /** The value as text, such as `"72 %"`. */
  text?: string;
  /** A ring (the default) or a horizontal bar. */
  style?: "ring" | "bar";
  tone?: Tone;
}

export interface ChartProps {
  /** A sparkline (the default), a line with its end labels, or bars. */
  kind?: "sparkline" | "line" | "bar";
  /** The values, oldest first; at most 500. */
  points: number[];
  /** A label per point, for bars and the ends of a line. */
  labels?: string[];
  /** The current value, shown large beside the chart. */
  value?: string;
  label?: string;
  tone?: Tone;
}

export interface WidgetListProps {
  /** Shown when there are no rows. */
  empty?: string;
  children?: ReactNode;
}

export interface WidgetListItemProps {
  /** Unique among the rows; a stable key when left out. */
  id?: string;
  title: string;
  subtitle?: string;
  icon?: Icon;
  /** Short text at the end, such as a time. */
  accessory?: string;
  /** The row's actions: the first runs on ↵ or a click. */
  actions?: ReactNode;
}

export interface ImageProps {
  /** An image inside the plugin folder, such as `"assets/chart.png"`. */
  source: string;
  /** What it shows, for screen readers. */
  alt: string;
  fit?: "contain" | "cover";
}

export interface TextProps {
  /** Markdown, rendered without raw HTML. */
  markdown: string;
}

export interface ClockProps {
  /** The zones, the first one large; the computer's own when left out. */
  zones?: { label: string; zone?: string }[];
  seconds?: boolean;
}

export interface TimerProps {
  id: string;
  label: string;
  /** When a countdown ends. */
  endsAt?: Date;
  /** When a running stopwatch started. */
  startedAt?: Date;
  /** While paused: the milliseconds left (countdown) or elapsed (stopwatch). */
  pausedMs?: number;
  /** The whole length of a countdown, in milliseconds, for its progress. */
  totalMs?: number;
  actions?: ReactNode;
}

export interface TimersProps {
  empty?: string;
  children?: ReactNode;
}

export interface EmptyProps {
  message: string;
  icon?: Icon;
}

const host = (type: string, props: object, ...children: ReactNode[]): ReactElement =>
  createElement(type, props, ...children);

/** A widget: a card with one template. */
export const Widget = Object.assign(WidgetComponent, {
  /** One big number with a label. */
  Stat: ({ value, ...props }: StatProps) => host("widget-stat", { ...props, value: String(value) }),
  /** A grid of small labelled values: `Widget.Tile`s. */
  Tiles: ({ children }: { children?: ReactNode }) => host("widget-tiles", {}, children),
  Tile: ({ value, ...props }: TileProps) => host("widget-tile", { ...props, value: String(value) }),
  /** A value within a range, as a ring or a bar. */
  Gauge: ({ min = 0, max = 100, ...props }: GaugeProps) =>
    host("widget-gauge", { ...props, min, max }),
  /** A series of numbers. */
  Chart: (props: ChartProps) => host("widget-chart", props),
  /** A few rows, each with its own actions. */
  List: Object.assign(
    ({ empty, children }: WidgetListProps) => host("widget-list", { empty }, children),
    {
      Item: ({ actions, ...props }: WidgetListItemProps) =>
        host("widget-list-item", props, slot("actions", actions)),
    },
  ),
  /** An image of the plugin. */
  Image: (props: ImageProps) => host("widget-image", props),
  /** Markdown text. */
  Text: (props: TextProps) => host("widget-text", props),
  /** The time in one or more zones; the app ticks it. */
  Clock: (props: ClockProps) => host("widget-clock", props),
  /** Countdowns and stopwatches the app ticks: `Widget.Timer`s. */
  Timers: ({ empty, children }: TimersProps) => host("widget-timers", { empty }, children),
  Timer: ({ endsAt, startedAt, actions, ...props }: TimerProps) =>
    host(
      "widget-timer",
      {
        ...props,
        endsAtMs: endsAt ? endsAt.getTime() : undefined,
        startedAtMs: startedAt ? startedAt.getTime() : undefined,
      },
      slot("actions", actions),
    ),
  /** Nothing to show, with the reason. */
  Empty: (props: EmptyProps) => host("widget-empty", props),
});
