#!/usr/bin/env node

// Runs axe-core against every window of the desktop app in a real browser (SET-9). The
// windows run on the Vite development server with their in-memory backends, exactly as
// `pnpm --filter @spellbar/desktop dev` serves them, so no Tauri build is needed.
//
//   pnpm --filter @spellbar/desktop dev            # in another terminal
//   node scripts/a11y-audit.mjs [--base http://localhost:1420] [--theme dark|light]
//                               [--themeId spellbar.high-contrast] [--only settings]
//                               [--screenshots dir] [--focus]
//
// With --focus it also tabs through each window and lists the controls that look the same
// focused and not (no outline, shadow, border or background change on them or the two
// elements around them), and where focus got stuck.
//
// Playwright is not a dependency of the repository; the script uses the one installed on the
// machine (`npm i -g playwright && npx playwright install chromium`). It exits with 1 when
// any window has a violation.

import { mkdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { parseArgs } from "node:util";

const require = createRequire(import.meta.url);
const root = new URL("..", import.meta.url).pathname;

const { values } = parseArgs({
  options: {
    base: { type: "string", default: "http://localhost:1420" },
    theme: { type: "string", default: "dark" },
    themeId: { type: "string" },
    only: { type: "string" },
    screenshots: { type: "string" },
    zoom: { type: "string" },
    focus: { type: "boolean", default: false },
  },
});

let playwright;
try {
  playwright = require("playwright");
} catch {
  process.stderr.write(
    "Playwright is not installed: npm i -g playwright && npx playwright install chromium\n",
  );
  process.exit(2);
}
const axeSource = readFileSync(
  require.resolve("axe-core/axe.min.js", { paths: [join(root, "apps/desktop")] }),
  "utf8",
);

const SETTINGS_PAGES = [
  "general",
  "appearance",
  "commands",
  "fallbacks",
  "clipboard",
  "files",
  "browsers",
  "developer",
  "contacts-calendar",
  "window-management",
  "notes",
  "focus",
  "snippets",
  "quicklinks",
  "scripts",
  "workflows",
  "ai",
  "extensions",
  "store",
  "privacy",
  "sync",
  "advanced",
  "about",
];

/** The button that moves onboarding on, whatever the step calls it. */
const NEXT = /^(Get Started|Continue|Skip for Now)$/;

/** Each window, with what to do before checking it. */
const TARGETS = [
  { name: "bar", path: "/index.html" },
  { name: "bar-query", path: "/index.html", type: "te" },
  { name: "bar-actions", path: "/index.html", type: "term", keys: ["Control+k"] },
  { name: "bar-compact", path: "/index.html?compact=1" },
  { name: "hud", path: "/index.html?view=hud" },
  { name: "alert", path: "/index.html?view=alert" },
  { name: "picker", path: "/index.html?view=picker" },
  { name: "dock", path: "/index.html?view=dock" },
  { name: "desktop-widget", path: "/index.html?view=desktop-widget&instance=w4" },
  { name: "focus-bar", path: "/index.html?view=focus-bar" },
  { name: "onboarding", path: "/onboarding.html" },
  { name: "chat", path: "/chat.html" },
  { name: "translator", path: "/translator.html" },
  { name: "notes", path: "/notes.html" },
  ...SETTINGS_PAGES.map((page) => ({
    name: `settings-${page}`,
    path: `/settings.html?page=${page}`,
  })),
  // Screens reached by clicking: buttons by their accessible names.
  { name: "onboarding-hotkey", path: "/onboarding.html", clicks: [NEXT] },
  { name: "onboarding-permissions", path: "/onboarding.html", clicks: [NEXT, NEXT] },
  { name: "onboarding-ai", path: "/onboarding.html", clicks: [NEXT, NEXT, NEXT, NEXT, NEXT] },
  {
    name: "onboarding-done",
    path: "/onboarding.html",
    clicks: [NEXT, NEXT, NEXT, NEXT, NEXT, NEXT],
  },
  {
    name: "settings-workflows-editor",
    path: "/settings.html?page=workflows",
    clicks: ["Edit Clean Up and Translate"],
  },
  {
    name: "settings-window-management-editor",
    path: "/settings.html?page=window-management",
    clicks: ["Edit Left 60%"],
  },
  { name: "settings-focus-editor", path: "/settings.html?page=focus", clicks: ["Edit Deep Work"] },
  { name: "settings-theme-editor", path: "/settings.html?page=appearance", clicks: ["New Theme"] },
  { name: "settings-store-detail", path: "/settings.html?page=store", clicks: ["Weather by Acme"] },
];

const query = (path) => {
  const url = new URL(path, values.base);
  url.searchParams.set("theme", values.theme);
  if (values.themeId) url.searchParams.set("themeId", values.themeId);
  return url.toString();
};

const say = (line) => process.stdout.write(`${line}\n`);

const browser = await playwright.chromium.launch();
const context = await browser.newContext({
  viewport: { width: 1000, height: 720 },
  colorScheme: values.theme === "light" ? "light" : "dark",
  reducedMotion: "reduce",
});
if (values.screenshots) mkdirSync(values.screenshots, { recursive: true });

let failures = 0;
for (const target of TARGETS) {
  if (values.only && !target.name.includes(values.only)) continue;
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.goto(query(target.path), { waitUntil: "networkidle" });
  if (values.zoom) await page.evaluate((zoom) => (document.body.style.zoom = zoom), values.zoom);
  await page.waitForTimeout(400);
  if (target.type) {
    await page.keyboard.type(target.type);
    await page.waitForTimeout(400);
  }
  for (const name of target.clicks ?? []) {
    await page
      .getByRole("button", { name, exact: typeof name === "string" })
      .first()
      .click();
    await page.waitForTimeout(400);
  }
  for (const key of target.keys ?? []) {
    await page.keyboard.press(key);
    await page.waitForTimeout(250);
  }
  await page.addScriptTag({ content: axeSource });
  const result = await page.evaluate(async () => {
    // axe is the global the script tag added.
    const { axe } = window;
    // Every rule but the experimental ones: WCAG 2.2 A and AA and best practices. Not
    // label-content-name-mismatch: it wants all text inside a control in its name, where
    // WCAG 2.5.3 asks for the visible label. Rows such as "Edit Standup Notes" hold a title, a
    // description and tags; their names start from the title, which is what 2.5.3 needs.
    const run = await axe.run(document, {
      resultTypes: ["violations"],
      rules: {
        "label-content-name-mismatch": { enabled: false },
        // WCAG 2.2 AA target size (24 px, or enough space around), off in axe by default.
        "target-size": { enabled: true },
      },
    });
    return run.violations.map((violation) => ({
      id: violation.id,
      impact: violation.impact,
      help: violation.help,
      nodes: violation.nodes.slice(0, 6).map((node) => ({
        target: node.target.join(" "),
        summary: node.failureSummary?.split("\n").slice(1, 3).join(" / "),
        html: node.html.slice(0, 160),
      })),
      count: violation.nodes.length,
    }));
  });
  const unfocused = values.focus ? await focusAudit(page) : [];
  if (values.screenshots) {
    await page.screenshot({ path: join(values.screenshots, `${target.name}.png`) });
  }
  const label = `${target.name} (${values.theme}${values.themeId ? `, ${values.themeId}` : ""})`;
  if (result.length === 0 && errors.length === 0 && unfocused.length === 0) {
    say(`ok   ${label}`);
  } else {
    failures++;
    say(`FAIL ${label}`);
    for (const error of errors) say(`  page error: ${error}`);
    for (const name of unfocused) say(`  no visible focus: ${name}`);
    for (const violation of result) {
      say(`  [${violation.impact}] ${violation.id}: ${violation.help} (${violation.count})`);
      for (const node of violation.nodes) {
        say(`    ${node.target}\n      ${node.html}\n      ${node.summary ?? ""}`);
      }
    }
  }
  await page.close();
}
await browser.close();

/**
 * Tabs through the page and returns the controls whose look does not change with focus.
 * Compares each control's style (and its parent's and grandparent's, for rings drawn by a
 * wrapper with :focus-within) while focused with its style once focus moved on.
 */
async function focusAudit(page) {
  const snapshot = () =>
    page.evaluate(() => {
      const element = document.activeElement;
      if (!element || element === document.body) return null;
      const look = (node) => {
        if (node?.nodeType !== 1) return "";
        const style = getComputedStyle(node);
        return [
          style.outlineStyle !== "none" && Number.parseFloat(style.outlineWidth) > 0
            ? `${style.outlineStyle} ${style.outlineWidth} ${style.outlineColor}`
            : "none",
          style.boxShadow,
          style.borderColor,
          style.backgroundColor,
          style.color,
          style.textDecorationLine,
        ].join("|");
      };
      // Text fields show focus with their caret.
      if (
        element.matches(
          "textarea, [contenteditable], input:not([type]), input[type=text], input[type=search]",
        )
      )
        return { id: "caret", name: "", look: "", caret: true };
      if (!element.dataset.auditId) element.dataset.auditId = String(Math.random()).slice(2);
      const parent = element.parentElement;
      const name =
        element.getAttribute("aria-label") ||
        element.textContent?.trim().slice(0, 40) ||
        element.getAttribute("placeholder") ||
        element.id ||
        element.tagName.toLowerCase();
      return {
        id: element.dataset.auditId,
        name: `${element.tagName.toLowerCase()}${element.getAttribute("role") ? `[role=${element.getAttribute("role")}]` : ""} “${name}”`,
        look: [look(element), look(parent), look(parent?.parentElement)].join("//"),
      };
    });
  const lookOf = (id) =>
    page.evaluate((id) => {
      const element = document.querySelector(`[data-audit-id="${id}"]`);
      if (!element) return null;
      const look = (node) => {
        if (node?.nodeType !== 1) return "";
        const style = getComputedStyle(node);
        return [
          style.outlineStyle !== "none" && Number.parseFloat(style.outlineWidth) > 0
            ? `${style.outlineStyle} ${style.outlineWidth} ${style.outlineColor}`
            : "none",
          style.boxShadow,
          style.borderColor,
          style.backgroundColor,
          style.color,
          style.textDecorationLine,
        ].join("|");
      };
      const parent = element.parentElement;
      return [look(element), look(parent), look(parent?.parentElement)].join("//");
    }, id);
  const problems = [];
  const seen = new Set();
  let previous = null;
  for (let step = 0; step < 120; step++) {
    await page.keyboard.press("Tab");
    await page.waitForTimeout(30);
    const current = await snapshot();
    if (current?.caret) {
      previous = null;
      continue;
    }
    if (previous && previous.id !== current?.id) {
      const after = await lookOf(previous.id);
      if (after !== null && after === previous.look) problems.push(previous.name);
    }
    if (!current || seen.has(current.id)) break;
    seen.add(current.id);
    previous = current;
  }
  if (process.env.A11Y_DEBUG) say(`  tabbed through ${seen.size} controls`);
  return [...new Set(problems)];
}

process.exit(failures > 0 ? 1 : 0);
