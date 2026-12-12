// The monitor widgets: one page per metric (cpu.html, memory.html, network.html) drawing a
// sparkline of the last minutes from `window.spellbar.system.stats()`. The history lives in
// the page while it is shown and in the plugin's storage between showings.
(() => {
  const { push, read, scale } = globalThis.spellbarMonitor;
  const metric = document.body.dataset.metric;
  const canvas = document.getElementById("chart");
  const value = document.getElementById("value");
  const detail = document.getElementById("detail");
  const message = document.getElementById("message");
  const context = canvas.getContext("2d");
  /** Seconds between readings, and how many are kept: two minutes. */
  const INTERVAL = 2;
  const LIMIT = 60;
  const key = `history:${metric}`;
  let history = [];
  let saved = 0;

  function color(name) {
    return getComputedStyle(document.body).getPropertyValue(name).trim();
  }

  function series(index) {
    return history.map((entry) => entry[index] ?? 0);
  }

  function line(points, stroke, fill, height) {
    if (points.length < 2) return;
    context.beginPath();
    points.forEach((point, index) => {
      if (index === 0) context.moveTo(point.x, point.y);
      else context.lineTo(point.x, point.y);
    });
    context.strokeStyle = stroke;
    context.lineWidth = 1.5;
    context.lineJoin = "round";
    context.stroke();
    if (!fill) return;
    context.lineTo(points[points.length - 1].x, height);
    context.lineTo(points[0].x, height);
    context.closePath();
    const gradient = context.createLinearGradient(0, 0, 0, height);
    gradient.addColorStop(0, fill);
    gradient.addColorStop(1, "transparent");
    context.fillStyle = gradient;
    context.fill();
  }

  function draw() {
    const { width, height } = canvas.getBoundingClientRect();
    const ratio = window.devicePixelRatio || 1;
    if (
      canvas.width !== Math.round(width * ratio) ||
      canvas.height !== Math.round(height * ratio)
    ) {
      canvas.width = Math.round(width * ratio);
      canvas.height = Math.round(height * ratio);
    }
    context.setTransform(ratio, 0, 0, ratio, 0, 0);
    context.clearRect(0, 0, width, height);
    const percent = metric !== "network";
    const max = percent ? 100 : Math.max(1024, ...series(0), ...series(1));
    line(scale(series(0), width, height - 2, max), color("--line"), color("--fill"), height);
    if (!percent) line(scale(series(1), width, height - 2, max), color("--line-2"), "", height);
  }

  async function sample() {
    // Nothing to draw while the widget is off screen.
    if (!window.spellbar.visible && history.length > 0) return;
    try {
      const stats = await window.spellbar.system.stats();
      const reading = read(metric, stats);
      message.hidden = true;
      if (!reading) {
        value.textContent = "—";
        detail.textContent = "Not available here";
        return;
      }
      history = push(history, reading.values, LIMIT);
      value.textContent = reading.text;
      detail.textContent = reading.detail;
      draw();
      // Stored now and then, so the line is back at once next time.
      if (Date.now() - saved > 30_000) {
        saved = Date.now();
        window.spellbar.storage.set(key, JSON.stringify(history));
      }
    } catch (error) {
      message.hidden = false;
      message.textContent = String(error?.message ?? error).includes("PermissionDenied")
        ? "Run “System Overview” once to allow reading the system load."
        : String(error?.message ?? error);
    }
  }

  window.spellbar.onResize(draw);
  window.addEventListener("resize", draw);
  window.spellbar.storage.get(key).then((stored) => {
    try {
      const restored = JSON.parse(stored ?? "[]");
      if (Array.isArray(restored)) history = restored.slice(-LIMIT);
    } catch {
      history = [];
    }
    draw();
    sample();
    setInterval(sample, INTERVAL * 1000);
  });
})();
