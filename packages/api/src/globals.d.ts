// Globals of the plugin runtime that the ES library types leave out. The plugin host
// provides them (timers through the app, `console` into the app's log, the rest from the
// SDK's polyfills).

declare global {
  interface Console {
    log(...values: unknown[]): void;
    info(...values: unknown[]): void;
    warn(...values: unknown[]): void;
    error(...values: unknown[]): void;
    debug(...values: unknown[]): void;
  }
  var console: Console;
  function setTimeout(
    callback: (...args: unknown[]) => void,
    ms?: number,
    ...args: unknown[]
  ): number;
  function clearTimeout(id: number | undefined): void;
  function setInterval(
    callback: (...args: unknown[]) => void,
    ms?: number,
    ...args: unknown[]
  ): number;
  function clearInterval(id: number | undefined): void;
  function queueMicrotask(callback: () => void): void;
  function atob(data: string): string;
  function btoa(data: string): string;
  interface URLSearchParams {
    toString(): string;
  }
}

export {};
