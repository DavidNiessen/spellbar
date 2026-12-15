import { type ReactNode, useEffect, useState } from "react";
import { ItemIcon } from "../bar/ItemIcon";
import type {
  ActionSpec,
  Icon,
  TimerEntry,
  WidgetBody,
  WidgetContent,
  WidgetSize,
} from "../ipc/types";
import styles from "./WidgetCard.module.css";

/** Columns of the 12-column row each size takes. */
export const SIZE_COLUMNS: Record<WidgetSize, number> = { small: 3, medium: 6, large: 12 };

export interface WidgetCardProps {
  /** The placement, for DOM ids. */
  id: string;
  /** Shown while the widget renders for the first time and as its accessible name. */
  title: string;
  size: WidgetSize;
  /** What it shows; `null` while it renders for the first time. */
  content: WidgetContent | null;
  /**
   * Shown with the title instead of the loading placeholder while there is no content, for
   * a widget that cannot render yet (one customize mode added but did not save).
   */
  pending?: string | undefined;
  selected?: boolean;
  iconUrl(icon: Icon, size: number): string | null;
  /** Runs an action of the card (`row` `""`) or of one of its list rows. */
  onAction?(row: string, action: ActionSpec): void;
  /** Draws a canvas widget; templates are drawn here. */
  renderCanvas?(path: string, title: string): ReactNode;
}

/** One widget, drawn from its template. */
export function WidgetCard({
  id,
  title,
  size,
  content,
  selected = false,
  pending,
  iconUrl,
  onAction,
  renderCanvas,
}: WidgetCardProps) {
  const heading = content?.title ?? null;
  return (
    <section
      id={id}
      className={styles.card}
      data-size={size}
      data-selected={selected || undefined}
      data-template={content?.body.type ?? "loading"}
      aria-label={heading ?? title}
    >
      {heading ? <div className={styles.title}>{heading}</div> : null}
      <div className={styles.body}>
        {content ? (
          <Body
            body={content.body}
            size={size}
            title={heading ?? title}
            iconUrl={iconUrl}
            onRow={(row, action) => onAction?.(row, action)}
            renderCanvas={renderCanvas}
          />
        ) : pending ? (
          <div className={styles.pending}>
            <span className={styles.pendingTitle}>{title}</span>
            <span>{pending}</span>
          </div>
        ) : (
          <div className={styles.loading} />
        )}
      </div>
    </section>
  );
}

interface BodyProps {
  body: WidgetBody;
  size: WidgetSize;
  title: string;
  iconUrl(icon: Icon, size: number): string | null;
  onRow(row: string, action: ActionSpec): void;
  renderCanvas: ((path: string, title: string) => ReactNode) | undefined;
}

function Body({ body, size, title, iconUrl, onRow, renderCanvas }: BodyProps) {
  switch (body.type) {
    case "stat":
      return (
        <div className={styles.stat} data-tone={body.tone}>
          {body.icon.type !== "none" ? (
            <ItemIcon icon={body.icon} kind="other" iconUrl={iconUrl} size={20} />
          ) : null}
          <div className={styles.value}>
            {body.value}
            {body.unit ? <span className={styles.unit}>{body.unit}</span> : null}
          </div>
          {body.label ? <div className={styles.label}>{body.label}</div> : null}
          {body.trend ? (
            <div className={styles.trend} data-tone={body.trend.tone}>
              {body.trend.direction === "up" ? "▲" : body.trend.direction === "down" ? "▼" : "▬"}{" "}
              {body.trend.text}
            </div>
          ) : null}
        </div>
      );
    case "tiles":
      return (
        <div className={styles.tiles}>
          {body.tiles.map((tile, index) => (
            // Tiles have no IDs; their order is their identity.
            // biome-ignore lint/suspicious/noArrayIndexKey: see above.
            <div key={index} className={styles.tile} data-tone={tile.tone}>
              <div className={styles.tileValue}>{tile.value}</div>
              <div className={styles.label}>{tile.label}</div>
            </div>
          ))}
        </div>
      );
    case "gauge": {
      const min = body.min ?? 0;
      const span = (body.max ?? 100) - min;
      const fraction = span > 0 ? Math.min(1, Math.max(0, ((body.value ?? min) - min) / span)) : 0;
      const text = body.text ?? `${Math.round(fraction * 100)}%`;
      return body.style === "ring" ? (
        <div className={styles.gauge} data-tone={body.tone}>
          <svg
            viewBox="0 0 36 36"
            className={styles.ring}
            role="img"
            aria-label={`${body.label ?? title}: ${text}`}
          >
            <circle cx="18" cy="18" r="15.5" className={styles.track} />
            <circle
              cx="18"
              cy="18"
              r="15.5"
              className={styles.fill}
              pathLength={100}
              strokeDasharray={`${fraction * 100} 100`}
            />
            <text x="18" y="21" textAnchor="middle" className={styles.ringText}>
              {text}
            </text>
          </svg>
          {body.label ? <div className={styles.label}>{body.label}</div> : null}
        </div>
      ) : (
        <div className={styles.gaugeBar} data-tone={body.tone}>
          <div className={styles.value}>{text}</div>
          <div className={styles.bar} aria-hidden="true">
            <div className={styles.barFill} style={{ transform: `scaleX(${fraction})` }} />
          </div>
          {body.label ? <div className={styles.label}>{body.label}</div> : null}
        </div>
      );
    }
    case "chart":
      return (
        <div className={styles.chart} data-tone={body.tone}>
          {body.value || body.label ? (
            <div className={styles.chartHead}>
              {body.value ? <div className={styles.value}>{body.value}</div> : null}
              {body.label ? <div className={styles.label}>{body.label}</div> : null}
            </div>
          ) : null}
          <Chart
            kind={body.kind}
            points={body.points.map((point) => point ?? 0)}
            label={body.label ?? title}
          />
        </div>
      );
    case "list":
      return body.items.length ? (
        <ul className={styles.list}>
          {body.items.slice(0, size === "large" ? 6 : 3).map((item) => {
            const action = item.actions[0];
            const content = (
              <>
                {item.icon.type !== "none" ? (
                  <ItemIcon icon={item.icon} kind="other" iconUrl={iconUrl} size={16} />
                ) : null}
                <span className={styles.rowTitle}>{item.title}</span>
                {item.accessory ? <span className={styles.accessory}>{item.accessory}</span> : null}
              </>
            );
            return (
              <li key={item.id} className={styles.row}>
                {action ? (
                  <button
                    type="button"
                    tabIndex={-1}
                    className={styles.rowButton}
                    title={action.title}
                    onClick={(event) => {
                      event.stopPropagation();
                      onRow(item.id, action);
                    }}
                  >
                    {content}
                  </button>
                ) : (
                  <div className={styles.rowButton}>{content}</div>
                )}
              </li>
            );
          })}
        </ul>
      ) : (
        <Empty message={body.empty ?? "Nothing to show"} />
      );
    case "image": {
      const url = iconUrl(body.image, 256);
      return url ? (
        <img className={styles.image} data-fit={body.fit} src={url} alt={body.alt} />
      ) : (
        <ItemIcon icon={body.image} kind="other" iconUrl={iconUrl} size={48} />
      );
    }
    case "text":
      return <div className={styles.text}>{body.markdown}</div>;
    case "clock":
      return <Clock zones={body.zones} seconds={body.seconds} size={size} />;
    case "timers":
      return body.timers.length ? (
        <ul className={styles.list}>
          {body.timers.slice(0, size === "small" ? 1 : 3).map((timer) => (
            <TimerRow key={timer.id} timer={timer} onRow={onRow} />
          ))}
        </ul>
      ) : (
        <Empty message={body.empty ?? "No timers running"} />
      );
    case "empty":
      return <Empty message={body.message} />;
    case "canvas":
      return renderCanvas ? (
        renderCanvas(body.path, title)
      ) : (
        <Empty message="Shown on the desktop and in the bar" />
      );
  }
}

function Empty({ message }: { message: string }) {
  return <div className={styles.empty}>{message}</div>;
}

/** The current time, every `everyMs` while the page is visible. */
export function useNow(everyMs: number, enabled = true): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!enabled) return;
    let timer: ReturnType<typeof setInterval> | null = null;
    const start = () => {
      setNow(Date.now());
      timer ??= setInterval(() => setNow(Date.now()), everyMs);
    };
    const stop = () => {
      if (timer !== null) clearInterval(timer);
      timer = null;
    };
    const visibility = () => (document.hidden ? stop() : start());
    visibility();
    document.addEventListener("visibilitychange", visibility);
    return () => {
      stop();
      document.removeEventListener("visibilitychange", visibility);
    };
  }, [everyMs, enabled]);
  return now;
}

function Clock({
  zones,
  seconds,
  size,
}: {
  zones: { label: string; zone: string | null }[];
  seconds: boolean;
  size: WidgetSize;
}) {
  const now = useNow(seconds ? 1000 : 10_000);
  const shown = zones.length ? zones : [{ label: "", zone: null }];
  const one = shown.length === 1;
  return (
    <div className={styles.clock} data-single={one || undefined}>
      {shown.slice(0, size === "large" ? 8 : size === "medium" ? 4 : 1).map((zone) => (
        <div key={`${zone.label}-${zone.zone}`} className={styles.zone}>
          <div className={one ? styles.clockTime : styles.zoneTime}>
            {formatTime(now, zone.zone, seconds)}
          </div>
          <div className={styles.label}>{zone.label || formatDate(now, zone.zone)}</div>
        </div>
      ))}
    </div>
  );
}

function formatTime(now: number, zone: string | null, seconds: boolean): string {
  try {
    return new Intl.DateTimeFormat(undefined, {
      hour: "2-digit",
      minute: "2-digit",
      ...(seconds ? { second: "2-digit" } : {}),
      ...(zone ? { timeZone: zone } : {}),
    }).format(now);
  } catch {
    return "--:--";
  }
}

function formatDate(now: number, zone: string | null): string {
  return new Intl.DateTimeFormat(undefined, {
    weekday: "long",
    day: "numeric",
    month: "long",
    ...(zone ? { timeZone: zone } : {}),
  }).format(now);
}

/** `h:mm:ss` or `m:ss`. */
export function formatDuration(ms: number): string {
  const total = Math.max(0, Math.round(ms / 1000));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const secs = total % 60;
  const pad = (value: number) => String(value).padStart(2, "0");
  return hours ? `${hours}:${pad(minutes)}:${pad(secs)}` : `${minutes}:${pad(secs)}`;
}

/** What a timer shows at `now`: remaining time of a countdown, elapsed of a stopwatch. */
export function timerText(timer: TimerEntry, now: number): string {
  if (timer.pausedMs !== null) return formatDuration(timer.pausedMs);
  if (timer.endsAtMs !== null) return formatDuration(timer.endsAtMs - now);
  if (timer.startedAtMs !== null) return formatDuration(now - timer.startedAtMs);
  return "0:00";
}

function TimerRow({
  timer,
  onRow,
}: {
  timer: TimerEntry;
  onRow(row: string, action: ActionSpec): void;
}) {
  const running = timer.pausedMs === null;
  const now = useNow(1000, running);
  const progress =
    timer.totalMs && timer.endsAtMs !== null
      ? Math.min(1, Math.max(0, 1 - (timer.endsAtMs - now) / timer.totalMs))
      : null;
  const action = timer.actions[0];
  return (
    <li className={styles.timer}>
      <span className={styles.rowTitle}>{timer.label}</span>
      <span className={styles.timerTime} data-paused={!running || undefined}>
        {timerText(timer, now)}
      </span>
      {action ? (
        <button
          type="button"
          tabIndex={-1}
          className={styles.timerAction}
          aria-label={`${action.title} ${timer.label}`}
          onClick={(event) => {
            event.stopPropagation();
            onRow(timer.id, action);
          }}
        >
          <span aria-hidden="true">{running ? "❚❚" : "▶"}</span>
        </button>
      ) : null}
      {progress !== null ? (
        <div className={styles.timerProgress} style={{ transform: `scaleX(${progress})` }} />
      ) : null}
    </li>
  );
}

const CHART_WIDTH = 100;
const CHART_HEIGHT = 32;

/** A sparkline, line or bar chart scaled to its points. */
function Chart({
  kind,
  points,
  label,
}: {
  kind: "sparkline" | "line" | "bar";
  points: number[];
  label: string;
}) {
  if (!points.length) return null;
  const min = Math.min(0, ...points);
  const max = Math.max(...points);
  const span = max - min || 1;
  const y = (value: number) => CHART_HEIGHT - ((value - min) / span) * (CHART_HEIGHT - 2) - 1;
  const step = points.length > 1 ? CHART_WIDTH / (points.length - 1) : CHART_WIDTH;
  return (
    <svg
      className={styles.chartSvg}
      viewBox={`0 0 ${CHART_WIDTH} ${CHART_HEIGHT}`}
      preserveAspectRatio="none"
      role="img"
      aria-label={`${label}: ${points.join(", ")}`}
    >
      {kind === "bar" ? (
        points.map((value, index) => {
          const width = CHART_WIDTH / points.length;
          return (
            <rect
              // biome-ignore lint/suspicious/noArrayIndexKey: points are positional.
              key={index}
              className={styles.chartBar}
              x={index * width + width * 0.15}
              width={width * 0.7}
              y={y(value)}
              height={CHART_HEIGHT - y(value)}
            />
          );
        })
      ) : (
        <polyline
          className={styles.chartLine}
          data-kind={kind}
          points={points.map((value, index) => `${index * step},${y(value)}`).join(" ")}
          vectorEffect="non-scaling-stroke"
        />
      )}
    </svg>
  );
}
