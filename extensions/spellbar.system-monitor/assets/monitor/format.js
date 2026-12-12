// Helpers of the monitor widgets, kept apart from the drawing so tests can load them. A
// classic script: it adds `spellbarMonitor` to the page's globals.
(() => {
  const UNITS = ["B", "KB", "MB", "GB", "TB"];

  /** Bytes in the largest unit that keeps the number at least 1: "1.5 GB". */
  function bytes(value) {
    let amount = Math.max(0, Number(value) || 0);
    let unit = 0;
    while (amount >= 1024 && unit < UNITS.length - 1) {
      amount /= 1024;
      unit += 1;
    }
    const digits = amount >= 100 || unit === 0 ? 0 : 1;
    return `${amount.toFixed(digits)} ${UNITS[unit]}`;
  }

  /** A rate: "1.2 MB/s". */
  function rate(value) {
    return `${bytes(value)}/s`;
  }

  /** What a metric shows from a reading: its value (for the chart) and its text. */
  function read(metric, stats) {
    switch (metric) {
      case "cpu":
        return stats.cpu
          ? {
              values: [stats.cpu.usage],
              text: `${Math.round(stats.cpu.usage)}%`,
              detail: "Processor",
            }
          : null;
      case "memory": {
        if (!stats.memory || stats.memory.total <= 0) return null;
        const share = (stats.memory.used / stats.memory.total) * 100;
        return {
          values: [share],
          text: `${Math.round(share)}%`,
          detail: `${bytes(stats.memory.used)} of ${bytes(stats.memory.total)}`,
        };
      }
      case "network":
        return stats.network
          ? {
              values: [stats.network.receivedPerSecond, stats.network.transmittedPerSecond],
              text: `↓ ${rate(stats.network.receivedPerSecond)}`,
              detail: `↑ ${rate(stats.network.transmittedPerSecond)}`,
            }
          : null;
      default:
        return null;
    }
  }

  /** Keeps the last `limit` entries of `history` after adding `entry`. */
  function push(history, entry, limit) {
    const next = [...history, entry];
    return next.length > limit ? next.slice(next.length - limit) : next;
  }

  /**
   * The points of a series scaled into a `width` × `height` box: percentages against 100,
   * rates against the largest value shown (at least 1 KB/s, so a quiet line stays low).
   */
  function scale(series, width, height, max) {
    if (series.length === 0) return [];
    const top = max ?? Math.max(1024, ...series);
    const step = series.length > 1 ? width / (series.length - 1) : 0;
    return series.map((value, index) => ({
      x: index * step,
      y: height - (Math.min(Math.max(value, 0), top) / top) * height,
    }));
  }

  globalThis.spellbarMonitor = Object.freeze({ bytes, rate, read, push, scale });
})();
