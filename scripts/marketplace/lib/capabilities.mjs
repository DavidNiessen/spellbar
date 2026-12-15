// Capability diffs between two versions of a manifest, and the Markdown report CI posts on
// a pull request.

/** Capability keys whose values are lists, with how an entry is shown. */
const LIST_KEYS = {
  network: (host) => host,
  "fs.read": (glob) => glob,
  "fs.write": (glob) => glob,
  clipboard: (access) => access,
  shell: (rule) => (rule.args ? `${rule.cmd} /${rule.args}/` : rule.cmd),
  oauth: (provider) => provider,
};

/** The order capabilities are listed in, as in the manifest schema. */
export const CAPABILITY_ORDER = [
  "network",
  "fs.read",
  "fs.write",
  "clipboard",
  "clipboard.history",
  "shell",
  "selection",
  "apps",
  "windows",
  "notifications",
  "system.stats",
  "ai",
  "ai.tools",
  "oauth",
];

/** The capabilities whose broad grants need a maintainer's sign-off (`signOffs`). */
export const SIGN_OFF_CAPABILITIES = [
  "network",
  "fs.read",
  "fs.write",
  "shell",
  "clipboard.history",
];

/** Capabilities a maintainer must sign off on whatever else changes. */
export function sensitive(key, values) {
  if (key === "shell") return values.length > 0;
  if (key === "network") return values.includes("*");
  if (key === "fs.read" || key === "fs.write") {
    // The globs the app also warns about when installing (whole home folder or disk).
    return values.some((glob) => ["/**", "/**/*", "~/**", "~/**/*", "~", "/"].includes(glob));
  }
  if (key === "clipboard.history") return values.length > 0;
  return false;
}

/** A capability's value as a list of shown entries; switches are `["on"]` or `[]`. */
function entries(capabilities, key) {
  const value = capabilities?.[key];
  if (value === undefined || value === false) return [];
  if (value === true) return ["on"];
  const show = LIST_KEYS[key];
  return Array.isArray(value)
    ? value.map((item) => (show ? show(item) : String(item)))
    : [String(value)];
}

/**
 * How capabilities changed from `before` (null for a new plugin) to `after`: one row per key
 * that differs, with what was added and removed, and whether the change widens access.
 */
export function capabilityDiff(before, after) {
  const rows = [];
  const keys = new Set([
    ...Object.keys(before?.capabilities ?? {}),
    ...Object.keys(after?.capabilities ?? {}),
  ]);
  const ordered = [...keys].sort(
    (a, b) => (CAPABILITY_ORDER.indexOf(a) >>> 0) - (CAPABILITY_ORDER.indexOf(b) >>> 0),
  );
  for (const key of ordered) {
    const old = entries(before?.capabilities, key);
    const now = entries(after?.capabilities, key);
    const added = now.filter((item) => !old.includes(item));
    const removed = old.filter((item) => !now.includes(item));
    if (added.length === 0 && removed.length === 0) continue;
    rows.push({
      key,
      before: old,
      after: now,
      added,
      removed,
      widened: added.length > 0,
      sensitive: sensitive(key, now),
    });
  }
  return rows;
}

const cell = (items) => (items.length === 0 ? "—" : items.map((item) => `\`${item}\``).join(", "));

/** The labels a pull request gets from the results. */
export function labels(results) {
  const out = new Set();
  for (const result of results) {
    if (result.isNew) out.add("new-plugin");
    if (result.diff.some((row) => row.widened)) out.add("capabilities-widened");
    if (result.diff.some((row) => row.sensitive) || result.external?.bumped) {
      out.add("maintainer-review");
    }
    if (result.problems.some((problem) => problem.severity === "error")) out.add("checks-failed");
  }
  return [...out].sort();
}

/** The Markdown report of a check run, ready to post as a pull request comment. */
export function markdownReport(results, { base } = {}) {
  const lines = ["<!-- spellbar-marketplace-check -->", "## Marketplace check", ""];
  if (results.length === 0) {
    lines.push("No plugin changed.");
    return `${lines.join("\n")}\n`;
  }
  lines.push(
    base ? `Compared with \`${base}\`.` : "Every plugin of the catalogue.",
    "",
    "| Plugin | Version | Source | Result | Package SHA-256 |",
    "| --- | --- | --- | --- | --- |",
  );
  for (const result of results) {
    const errors = result.problems.filter((problem) => problem.severity === "error").length;
    const warnings = result.problems.filter((problem) => problem.severity === "warning").length;
    const outcome =
      errors > 0
        ? `❌ ${errors} error${errors === 1 ? "" : "s"}`
        : warnings > 0
          ? `⚠️ ${warnings} warning${warnings === 1 ? "" : "s"}`
          : "✅ passed";
    const version =
      result.previousVersion && result.previousVersion !== result.version
        ? `${result.previousVersion} → ${result.version}`
        : (result.version ?? "?");
    const source = result.external
      ? `[${result.external.label}](${result.external.link})`
      : "this repository";
    lines.push(
      `| \`${result.id}\`${result.isNew ? " (new)" : ""} | ${version} | ${source} | ${outcome} | ${result.sha256 ? `\`${result.sha256.slice(0, 16)}…\`` : "—"} |`,
    );
  }
  const changed = results.filter((result) => result.diff.length > 0);
  lines.push("", "### Capabilities", "");
  if (changed.length === 0) {
    lines.push("No capability changed.", "");
  }
  for (const result of changed) {
    lines.push(
      `#### \`${result.id}\`${result.isNew ? " — new plugin" : ""}`,
      "",
      "| Capability | Before | After | Change |",
      "| --- | --- | --- | --- |",
    );
    for (const row of result.diff) {
      const change = [
        row.added.length ? `➕ ${cell(row.added)}` : "",
        row.removed.length ? `➖ ${cell(row.removed)}` : "",
        row.sensitive
          ? row.signOff
            ? `🔒 signed off: ${row.signOff.replaceAll("|", "\\|")}`
            : "🔒 needs maintainer sign-off"
          : "",
      ]
        .filter(Boolean)
        .join(" ");
      lines.push(`| \`${row.key}\` | ${cell(row.before)} | ${cell(row.after)} | ${change} |`);
    }
    lines.push("");
  }
  const failing = results.filter((result) => result.problems.length > 0);
  if (failing.length > 0) {
    lines.push("### Problems", "");
    for (const result of failing) {
      lines.push(
        `<details><summary><code>${result.id}</code>: ${result.problems.length}</summary>`,
        "",
      );
      for (const problem of result.problems) {
        const where = [problem.file, problem.line].filter(Boolean).join(":");
        lines.push(
          `- ${problem.severity === "error" ? "❌" : "⚠️"} ${where ? `\`${where}\` ` : ""}${problem.rule ? `(${problem.rule}) ` : ""}${problem.message.replaceAll("|", "\\|")}`,
        );
      }
      lines.push("", "</details>", "");
    }
  }
  const found = labels(results);
  if (found.length > 0)
    lines.push("", `Labels: ${found.map((label) => `\`${label}\``).join(", ")}`);
  return `${lines.join("\n").replace(/\n{3,}/g, "\n\n")}\n`;
}
