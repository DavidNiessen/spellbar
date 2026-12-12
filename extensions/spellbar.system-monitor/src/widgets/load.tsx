// The "System Load" template widget: a processor gauge when small, processor and memory side
// by side when bigger. Cheaper than the canvas charts: it renders once a minute.
import { getSystemStats, usePromise, Widget, type WidgetProps } from "@spellbar/api";
import { bytes, memoryShare, tone } from "../stats";

export default function Load({ size }: WidgetProps) {
  const { data, error } = usePromise(getSystemStats);
  if (error) {
    return (
      <Widget title="System Load">
        <Widget.Empty
          message="Run “System Overview” once to allow reading the system load."
          icon={{ glyph: "cpu" }}
        />
      </Widget>
    );
  }
  const cpu = data?.cpu ? Math.round(data.cpu.usage) : null;
  const share = data ? memoryShare(data) : null;
  if (size === "small") {
    return (
      <Widget title="Processor">
        <Widget.Gauge
          value={cpu ?? 0}
          text={cpu === null ? "—" : `${cpu}%`}
          label="CPU"
          style="ring"
          tone={tone(cpu)}
        />
      </Widget>
    );
  }
  return (
    <Widget title="System Load">
      <Widget.Tiles>
        <Widget.Tile
          value={cpu === null ? "—" : `${cpu}%`}
          label="Processor"
          icon={{ glyph: "cpu" }}
          tone={tone(cpu)}
        />
        <Widget.Tile
          value={share === null ? "—" : `${Math.round(share)}%`}
          label={data?.memory ? `of ${bytes(data.memory.total)}` : "Memory"}
          icon={{ glyph: "hard-drive" }}
          tone={tone(share)}
        />
        <Widget.Tile
          value={data?.network ? `${bytes(data.network.receivedPerSecond)}/s` : "—"}
          label="Download"
          icon={{ glyph: "network" }}
        />
      </Widget.Tiles>
    </Widget>
  );
}
