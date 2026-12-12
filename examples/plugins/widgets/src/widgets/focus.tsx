import {
  Action,
  ActionPanel,
  getPreferenceValues,
  LocalStorage,
  Widget,
  type WidgetProps,
} from "@spellbar/api";
import { useEffect, useState } from "react";

interface Preferences {
  goal: string;
}

/** Focus minutes by day, `YYYY-MM-DD`, for the last week. */
type History = Record<string, number>;

const SESSION_MINUTES = 25;

function day(offset = 0): string {
  const date = new Date();
  date.setDate(date.getDate() - offset);
  return date.toISOString().slice(0, 10);
}

/** The minutes of the last seven days, oldest first. */
export function lastWeek(history: History): number[] {
  return Array.from({ length: 7 }, (_, index) => history[day(6 - index)] ?? 0);
}

/**
 * A template widget: a gauge of today's focus against the goal when small, the week as a
 * chart when medium, and both with tiles when large. Its actions log a session or start over.
 */
export default function Focus({ size }: WidgetProps) {
  const goal = Number(getPreferenceValues<Preferences>().goal) || 120;
  const [history, setHistory] = useState<History>({});

  useEffect(() => {
    LocalStorage.getItem<string>("history").then((saved) => {
      if (saved) setHistory(JSON.parse(saved) as History);
    });
  }, []);

  const save = async (next: History) => {
    const week = new Set(Array.from({ length: 7 }, (_, index) => day(index)));
    const kept = Object.fromEntries(Object.entries(next).filter(([date]) => week.has(date)));
    await LocalStorage.setItem("history", JSON.stringify(kept));
    setHistory(kept);
  };

  const today = history[day()] ?? 0;
  const actions = (
    <ActionPanel>
      <Action
        title={`Log ${SESSION_MINUTES} Minutes`}
        onAction={() => save({ ...history, [day()]: today + SESSION_MINUTES })}
      />
      <Action title="Start Today Over" onAction={() => save({ ...history, [day()]: 0 })} />
    </ActionPanel>
  );
  const tone = today >= goal ? "success" : "accent";

  if (size === "small") {
    return (
      <Widget title="Focus" actions={actions}>
        <Widget.Gauge
          value={today}
          max={goal}
          label="Today"
          text={`${today}m`}
          style="ring"
          tone={tone}
        />
      </Widget>
    );
  }
  const week = lastWeek(history);
  const chart = (
    <Widget.Chart
      kind="bar"
      points={week}
      value={`${today} min`}
      label={`today, goal ${goal}`}
      tone={tone}
    />
  );
  if (size === "medium") {
    return (
      <Widget title="Focus" actions={actions}>
        {chart}
      </Widget>
    );
  }
  const total = week.reduce((sum, minutes) => sum + minutes, 0);
  return (
    <Widget title="Focus" actions={actions}>
      <Widget.Tiles>
        <Widget.Tile value={`${today}m`} label="Today" tone={tone} />
        <Widget.Tile value={`${Math.round(total / 60)}h`} label="This week" />
        <Widget.Tile value={week.filter((minutes) => minutes >= goal).length} label="Goals met" />
      </Widget.Tiles>
      {chart}
    </Widget>
  );
}
