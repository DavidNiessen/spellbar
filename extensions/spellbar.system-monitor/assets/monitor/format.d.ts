// Types of format.js, for the plugin's tests.
export interface Reading {
  values: number[];
  text: string;
  detail: string;
}

export interface Point {
  x: number;
  y: number;
}

export interface SystemReading {
  cpu: { usage: number } | null;
  memory: { used: number; total: number } | null;
  network: { receivedPerSecond: number; transmittedPerSecond: number } | null;
}

declare global {
  var spellbarMonitor: {
    bytes(value: number): string;
    rate(value: number): string;
    read(metric: string, stats: SystemReading): Reading | null;
    push<T>(history: T[], entry: T, limit: number): T[];
    scale(series: number[], width: number, height: number, max?: number): Point[];
  };
}
