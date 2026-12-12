import { useEffect, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Action, ActionPanel } from "./components";
import { cleanup, renderWidget } from "./testing";
import { Widget, type WidgetProps } from "./widgets";

// The counter ticks on an interval; only the tests move it, so no tick lands between a render
// and its assertion however busy the machine is. Promises and the settling timeouts stay real.
beforeEach(() => {
  vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

function Counter({ size }: WidgetProps) {
  const [count, setCount] = useState(0);
  useEffect(() => {
    const timer = setInterval(() => setCount((value) => value + 1), 10);
    return () => clearInterval(timer);
  }, []);
  return (
    <Widget
      title={`Counter (${size})`}
      actions={
        <ActionPanel>
          <Action title="Reset" onAction={() => setCount(0)} />
        </ActionPanel>
      }
    >
      <Widget.Stat value={count} label="Ticks" trend={{ direction: "up", text: "+1" }} />
    </Widget>
  );
}

const ends = new Date(2030, 0, 1);

function All() {
  return (
    <Widget>
      <Widget.Gauge value={30} label="CPU" style="bar" tone="warning" />
      <Widget.Chart kind="bar" points={[1, 2, 3]} labels={["a", "b", "c"]} />
      <Widget.Tiles>
        <Widget.Tile value={1} label="One" />
      </Widget.Tiles>
      <Widget.List empty="Nothing">
        <Widget.List.Item
          id="a"
          title="Alpha"
          actions={
            <ActionPanel>
              <Action.OpenUrl url="https://example.com" />
            </ActionPanel>
          }
        />
      </Widget.List>
      <Widget.Timers>
        <Widget.Timer id="t" label="Tea" endsAt={ends} totalMs={60_000} />
      </Widget.Timers>
      <Widget.Clock zones={[{ label: "Berlin", zone: "Europe/Berlin" }]} />
      <Widget.Text markdown="**Hi**" />
      <Widget.Empty message="Nothing yet" />
    </Widget>
  );
}

describe("Widget", () => {
  it("renders a template with its title, size and actions", async () => {
    const { view } = await renderWidget(Counter, { size: "medium" });
    expect(view.tree.type).toBe("widget");
    expect(view.tree.props.title).toBe("Counter (medium)");
    const stat = view.find("widget-stat");
    expect(stat?.props.value).toBe("0");
    expect(stat?.props.trend).toEqual({ direction: "up", text: "+1" });
    expect(view.actionTitles()).toEqual(["Reset"]);
  });

  it("renders again on its own", async () => {
    const { view } = await renderWidget(Counter);
    expect(view.find("widget-stat")?.props.value).toBe("0");
    vi.advanceTimersByTime(30);
    await view.settle();
    expect(view.find("widget-stat")?.props.value).toBe("3");
    await view.action("Reset");
    expect(view.find("widget-stat")?.props.value).toBe("0");
  });

  it("serialises every template", async () => {
    const { view } = await renderWidget(All);
    expect(view.find("widget-gauge")?.props).toMatchObject({ min: 0, max: 100, value: 30 });
    expect(view.find("widget-timer")?.props.endsAtMs).toBe(ends.getTime());
    expect(view.findRow("a").type).toBe("widget-list-item");
    expect(view.find("slot", { name: "actions" })).toBeDefined();
    const types = view.tree.children.map((child) => child.type);
    expect(types).toEqual([
      "widget-gauge",
      "widget-chart",
      "widget-tiles",
      "widget-list",
      "widget-timers",
      "widget-clock",
      "widget-text",
      "widget-empty",
    ]);
  });
});
