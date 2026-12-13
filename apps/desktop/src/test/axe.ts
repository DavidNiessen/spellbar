import axe from "axe-core";

/** A failed axe rule, short enough to read in a test failure. */
export interface Violation {
  rule: string;
  impact: string | null | undefined;
  help: string;
  nodes: string[];
}

/**
 * Runs axe-core (SET-9) over what is rendered and returns its violations. jsdom has no layout,
 * so the rules that need it are left to the browser audit (`scripts/a11y-audit.mjs`): color
 * contrast and target size. So are the page's `<html>` facts (language, title), which the
 * HTML files set and jsdom does not load, and label-content-name-mismatch (see the audit).
 */
export async function axeViolations(root: Element = document.body): Promise<Violation[]> {
  const result = await axe.run(root, {
    resultTypes: ["violations"],
    rules: {
      "color-contrast": { enabled: false },
      "target-size": { enabled: false },
      "html-has-lang": { enabled: false },
      "document-title": { enabled: false },
      "label-content-name-mismatch": { enabled: false },
    },
  });
  return result.violations.map((violation) => ({
    rule: violation.id,
    impact: violation.impact,
    help: violation.help,
    nodes: violation.nodes.map((node) => `${node.target.join(" ")}: ${node.html.slice(0, 120)}`),
  }));
}
