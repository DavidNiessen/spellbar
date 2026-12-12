// A canvas widget: plain HTML, CSS and JavaScript in a sandboxed frame. It reaches the app
// only through `window.spellbar`, the bridge Spellbar loads first. The bridge pauses
// animation frames while the widget is hidden and caps them at 30 a second.
const sky = document.getElementById("sky");
const label = document.getElementById("years");
const context = sky.getContext("2d");
const planets = [
  { radius: 0.22, size: 3, speed: 4.1, color: "#b0b6c2" },
  { radius: 0.36, size: 5, speed: 1.6, color: "#f2c46d" },
  { radius: 0.52, size: 5.5, speed: 1, color: "#5b9cff" },
  { radius: 0.7, size: 4, speed: 0.53, color: "#ff7a59" },
];
let years = 0;
let last = 0;

// The year count survives restarts in the plugin's storage.
window.spellbar.storage.get("years").then((saved) => {
  years = Number(saved ?? 0);
});

function draw(time) {
  const { width, height } = sky.getBoundingClientRect();
  const scale = window.devicePixelRatio || 1;
  if (sky.width !== Math.round(width * scale)) {
    sky.width = Math.round(width * scale);
    sky.height = Math.round(height * scale);
  }
  context.setTransform(scale, 0, 0, scale, 0, 0);
  context.clearRect(0, 0, width, height);
  const cx = width / 2;
  const cy = height / 2;
  const reach = Math.min(width, height) / 2 - 6;
  const sun = context.createRadialGradient(cx, cy, 0, cx, cy, 14);
  sun.addColorStop(0, "#fff3c4");
  sun.addColorStop(1, "rgba(255, 190, 80, 0)");
  context.fillStyle = sun;
  context.beginPath();
  context.arc(cx, cy, 14, 0, Math.PI * 2);
  context.fill();
  const seconds = time / 1000;
  for (const planet of planets) {
    const orbit = planet.radius * reach * 1.35;
    context.strokeStyle = "rgba(138, 143, 152, 0.25)";
    context.beginPath();
    context.ellipse(cx, cy, orbit, orbit * 0.6, 0, 0, Math.PI * 2);
    context.stroke();
    const angle = seconds * planet.speed * 0.6;
    context.fillStyle = planet.color;
    context.beginPath();
    context.arc(
      cx + Math.cos(angle) * orbit,
      cy + Math.sin(angle) * orbit * 0.6,
      planet.size,
      0,
      Math.PI * 2,
    );
    context.fill();
  }
  // The third planet's year.
  const year = Math.floor((seconds * 0.6) / (Math.PI * 2));
  if (year > last) {
    years += year - last;
    if (years % 5 === 0) window.spellbar.storage.set("years", years);
  }
  last = year;
  label.textContent = `Year ${years}`;
  requestAnimationFrame(draw);
}

requestAnimationFrame(draw);
