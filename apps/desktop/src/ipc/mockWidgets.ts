import type {
  ActionOutcome,
  DesktopWidgetChange,
  DesktopWidgetState,
  DockChange,
  DockState,
  WidgetCard,
  WidgetContent,
  WidgetInfo,
  WidgetPlacement,
  WidgetSize,
  WidgetsChanged,
} from "./types";

/** Widgets the mock offers: the built-in ones and two of an example plugin. */
export const MOCK_WIDGET_CATALOG: WidgetInfo[] = [
  info("builtin:clock", "Clock", "Spellbar", ["small", "medium"], "clock"),
  info("builtin:world-clock", "World Clock", "Spellbar", ["medium", "large"], "globe"),
  info("builtin:calendar", "Up Next", "Spellbar", ["small", "medium", "large"], "calendar"),
  info("builtin:timers", "Timers", "Spellbar", ["small", "medium"], "timer"),
  info("builtin:clipboard", "Recent Clips", "Spellbar", ["medium", "large"], "clipboard"),
  info("builtin:system", "System", "Spellbar", ["small", "medium", "large"], "cpu"),
  info("plugin:dev.example.widgets/stars", "Repository Stars", "Widget Example", ["small"], "star"),
  {
    ...info("plugin:dev.example.widgets/orbit", "Orbit", "Widget Example", ["medium"], "sparkles"),
    canvas: true,
  },
];

function info(
  id: string,
  title: string,
  source: string,
  sizes: WidgetSize[],
  glyph: string,
): WidgetInfo {
  return {
    id,
    title,
    description: null,
    source,
    sizes,
    icon: { type: "glyph", name: glyph },
    canvas: false,
  };
}

/** What each mock widget shows. */
function render(widget: string, size: WidgetSize, now: number): WidgetContent {
  const card = (body: WidgetContent["body"], title: string | null = null): WidgetContent => ({
    title,
    body,
    actions: [],
  });
  switch (widget) {
    case "builtin:clock":
      return card({
        type: "clock",
        zones: [{ label: "Local", zone: null }],
        seconds: size !== "small",
      });
    case "builtin:world-clock":
      return card(
        {
          type: "clock",
          zones: [
            { label: "Berlin", zone: "Europe/Berlin" },
            { label: "New York", zone: "America/New_York" },
            { label: "Tokyo", zone: "Asia/Tokyo" },
          ],
          seconds: false,
        },
        "World Clock",
      );
    case "builtin:calendar":
      return {
        ...card(
          size === "small"
            ? {
                type: "stat",
                value: "14:30",
                label: "Design review",
                unit: null,
                trend: null,
                icon: { type: "glyph", name: "calendar" },
                tone: "neutral",
              }
            : {
                type: "list",
                items: [
                  row("e1", "Design review", "14:30"),
                  row("e2", "1:1 with Sam", "16:00"),
                  row("e3", "Release planning", "Tue 10:00"),
                ],
                empty: "Nothing coming up",
              },
          "Up Next",
        ),
        actions: [{ ...openAction("open:calendar:schedule", "Open My Schedule") }],
      };
    case "builtin:timers":
      return card(
        {
          type: "timers",
          timers: [
            {
              id: "1",
              label: "Tea",
              endsAtMs: now + 3 * 60_000 + 12_000,
              startedAtMs: null,
              pausedMs: null,
              totalMs: 5 * 60_000,
              actions: [openAction("pause", "Pause")],
            },
          ],
          empty: "No timers running",
        },
        "Timers",
      );
    case "builtin:clipboard":
      return card(
        {
          type: "list",
          items: [
            row("1", "git push --force-with-lease", "Text"),
            row("2", "https://example.com/docs", "Link"),
          ],
          empty: "Nothing copied yet",
        },
        "Recent Clips",
      );
    case "builtin:system":
      return size === "small"
        ? card(
            {
              type: "gauge",
              value: 23,
              min: 0,
              max: 100,
              label: "CPU",
              text: "23%",
              style: "ring",
              tone: "accent",
            },
            "System",
          )
        : card(
            {
              type: "tiles",
              tiles: [
                {
                  value: "23%",
                  label: "CPU",
                  icon: { type: "glyph", name: "cpu" },
                  tone: "accent",
                },
                {
                  value: "9.1 GB",
                  label: "Memory",
                  icon: { type: "glyph", name: "hard-drive" },
                  tone: "neutral",
                },
              ],
            },
            "System",
          );
    case "plugin:dev.example.widgets/stars":
      return card(
        {
          type: "chart",
          kind: "sparkline",
          points: [3, 5, 4, 8, 9, 12, 15],
          labels: [],
          value: "1,204",
          label: "Stars",
          tone: "success",
        },
        "Repository Stars",
      );
    case "plugin:dev.example.widgets/orbit":
      return card({ type: "canvas", path: "dev.example.widgets/orbit/index.html" }, "Orbit");
    default:
      return card({
        type: "empty",
        message: "This widget is not available",
        icon: { type: "none" },
      });
  }
}

function row(id: string, title: string, accessory: string) {
  return { id, title, subtitle: null, icon: { type: "none" as const }, accessory, actions: [] };
}

function openAction(id: string, title: string) {
  return { id, title, shortcut: null, style: "regular" as const };
}

/** Where the mock's widgets are placed at first. */
export interface MockWidgetLayout {
  row?: WidgetPlacement[];
  desktop?: DesktopWidgetState[];
  dock?: Partial<DockState>;
}

/** The mock's widget row, desktop widgets and dock, and the contents of their placements. */
export function mockWidgets(initial: MockWidgetLayout) {
  let row = [...(initial.row ?? [])];
  let desktop = [...(initial.desktop ?? [])];
  let dock: DockState & { enabled: boolean } = {
    items: [],
    edge: "bottom",
    autoHide: false,
    revealed: false,
    enabled: true,
    ...initial.dock,
  };
  const all = () => [...row, ...desktop.map((widget) => widget.placement), ...dock.items];
  let next = all().length + 1;
  const listeners = new Set<(changed: WidgetsChanged) => void>();
  const customize = new Set<() => void>();
  const actions: { instance: string; row: string; action: string }[] = [];
  const calls: { instance: string; method: string; params: unknown }[] = [];
  const drags: string[] = [];
  const storage = new Map<string, unknown>();
  const changed = (event: WidgetsChanged) => {
    for (const listener of listeners) listener(event);
  };
  return {
    widgetRow: async () => ({ catalog: MOCK_WIDGET_CATALOG, row: [...row], error: null }),
    widgetContents: async (instances: string[]): Promise<WidgetCard[]> =>
      instances.map((instance) => {
        const placement = all().find((candidate) => candidate.instance === instance);
        return {
          instance,
          content: placement ? render(placement.widget, placement.size, Date.now()) : null,
        };
      }),
    setWidgetRow: async (placements: WidgetPlacement[]) => {
      if (
        new Set(placements.map((p) => p.instance).filter(Boolean)).size !==
        placements.filter((p) => p.instance).length
      )
        throw { kind: "invalidArgument", message: "A widget is placed twice" };
      row = placements.map((placement) => ({
        ...placement,
        instance: placement.instance || `w${next++}`,
      }));
      changed({ layout: true, instances: [] });
    },
    refreshWidget: async (instance: string) => changed({ layout: false, instances: [instance] }),
    widgetAction: async (
      instance: string,
      rowId: string,
      action: string,
    ): Promise<ActionOutcome> => {
      actions.push({ instance, row: rowId, action });
      return { type: "keepOpen" };
    },
    onWidgetsChanged: (listener: (changed: WidgetsChanged) => void) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    canvasUrl: (path: string) => `/canvas/${path}`,
    canvasCall: async (instance: string, method: string, params: unknown): Promise<unknown> => {
      calls.push({ instance, method, params });
      if (method === "storage.get") return storage.get((params as { key: string }).key) ?? null;
      if (method === "storage.set") {
        const { key, value } = params as { key: string; value: unknown };
        storage.set(key, value);
        return null;
      }
      throw { kind: "failed", message: `PermissionDenied: ${method} is not allowed here` };
    },
    /** The calls canvas frames made, in order. */
    canvasCalls: () => [...calls],
    desktopWidget: async (instance: string) =>
      desktop.find((widget) => widget.placement.instance === instance) ?? null,
    updateDesktopWidget: async (instance: string, change: DesktopWidgetChange) => {
      desktop = desktop.map((widget) =>
        widget.placement.instance === instance
          ? {
              placement: { ...widget.placement, size: change.size ?? widget.placement.size },
              level: change.level ?? widget.level,
              locked: change.locked ?? widget.locked,
            }
          : widget,
      );
      changed({ layout: true, instances: [] });
    },
    dragDesktopWidget: async (instance: string) => {
      drags.push(instance);
    },
    copyWidgetTo: async (instance: string, surface: "desktop" | "dock") => {
      const placement = all().find((candidate) => candidate.instance === instance);
      if (!placement) throw { kind: "notFound", message: `no widget ${instance}` };
      const copy = { ...placement, instance: `w${next++}` };
      if (surface === "desktop")
        desktop = [...desktop, { placement: copy, level: "desktop", locked: false }];
      else dock = { ...dock, enabled: true, items: [...dock.items, { ...copy, size: "small" }] };
      changed({ layout: true, instances: [] });
      return copy.instance;
    },
    removeWidget: async (instance: string) => {
      row = row.filter((placement) => placement.instance !== instance);
      desktop = desktop.filter((widget) => widget.placement.instance !== instance);
      dock = { ...dock, items: dock.items.filter((placement) => placement.instance !== instance) };
      changed({ layout: true, instances: [] });
    },
    dockState: async (): Promise<DockState> => {
      const { enabled: _, ...state } = dock;
      return state;
    },
    updateDock: async (change: DockChange) => {
      dock = {
        ...dock,
        edge: change.edge ?? dock.edge,
        autoHide: change.autoHide ?? dock.autoHide,
        enabled: change.enabled ?? dock.enabled,
      };
      changed({ layout: true, instances: [] });
    },
    dockReveal: async (revealed: boolean) => {
      dock = { ...dock, revealed };
    },
    /** The desktop widgets the UI started to drag, in order. */
    drags: () => [...drags],
    /** The desktop widgets and the dock as the main process would keep them. */
    savedLayout: () => ({ desktop: [...desktop], dock: { ...dock } }),
    onCustomizeWidgets: (listener: () => void) => {
      customize.add(listener);
      return () => customize.delete(listener);
    },
    /** Simulates the "Customize Widgets" command. */
    customizeWidgets: () => {
      for (const listener of customize) listener();
    },
    /** The row as the main process would save it. */
    savedRow: () => [...row],
    /** The widget actions the UI ran, in order. */
    widgetActions: () => [...actions],
  };
}
