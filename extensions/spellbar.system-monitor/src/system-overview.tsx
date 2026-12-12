// "System Overview": processor, memory and network now, updated every two seconds while the
// view is open. Running it once is also how the user allows the widgets to read the load.
import { Action, ActionPanel, Detail, getSystemStats, type SystemStats } from "@spellbar/api";
import { useEffect, useState } from "react";
import { bytes, memoryShare, overviewMarkdown, summaryText } from "./stats";

/** Seconds between readings while the view is open. */
export const REFRESH_SECONDS = 2;
const HISTORY = 30;

export default function SystemOverview() {
  const [stats, setStats] = useState<SystemStats | null>(null);
  const [history, setHistory] = useState<number[]>([]);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let current = true;
    const read = async () => {
      try {
        const next = await getSystemStats();
        if (!current) return;
        setStats(next);
        setError(null);
        const usage = next.cpu?.usage;
        if (usage !== undefined) setHistory((list) => [...list, usage].slice(-HISTORY));
      } catch (failure) {
        if (current) setError((failure as Error).message);
      }
    };
    void read();
    const timer = setInterval(() => void read(), REFRESH_SECONDS * 1000);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, []);

  if (error && !stats) {
    return (
      <Detail
        markdown={`## The system load cannot be read\n\n${error}\n\nAllow **System Load** for System Monitor in Settings › Extensions, then open this command again.`}
      />
    );
  }
  const share = stats ? memoryShare(stats) : null;
  return (
    <Detail
      isLoading={stats === null}
      navigationTitle="System Overview"
      markdown={stats ? overviewMarkdown(stats, history) : "## System Load\n\nReading…"}
      metadata={
        stats ? (
          <Detail.Metadata>
            <Detail.Metadata.Label
              title="Processor"
              text={stats.cpu ? `${Math.round(stats.cpu.usage)}%` : "—"}
            />
            <Detail.Metadata.Label
              title="Memory"
              text={share === null ? "—" : `${Math.round(share)}% used`}
            />
            <Detail.Metadata.Label
              title="Free Memory"
              text={stats.memory ? bytes(stats.memory.total - stats.memory.used) : "—"}
            />
            <Detail.Metadata.Separator />
            <Detail.Metadata.Label
              title="Updated"
              text={new Date(stats.timestamp).toLocaleTimeString()}
            />
          </Detail.Metadata>
        ) : null
      }
      actions={
        stats ? (
          <ActionPanel>
            <Action.Copy title="Copy Summary" content={summaryText(stats)} />
          </ActionPanel>
        ) : null
      }
    />
  );
}
