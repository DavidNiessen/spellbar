/**
 * Line edits on Markdown that note windows bind to keys: ticking tasks, turning lines into
 * tasks, and wrapping a selection in emphasis. Pure functions over strings, so the editor
 * and the tests share them.
 */

/** A task line: indentation, bullet, box and text. */
const TASK = /^(\s*)([-*+]|\d{1,9}[.)]) \[([ xX])\](?= |$)/;
/** A list line without a box. */
const BULLET = /^(\s*)([-*+]|\d{1,9}[.)]) (?!\[[ xX]\](?: |$))/;

/** Whether `line` is a task. */
export function isTask(line: string): boolean {
  return TASK.test(line);
}

/** Whether `line` is a ticked task. */
export function isDoneTask(line: string): boolean {
  const match = TASK.exec(line);
  return match !== null && match[3] !== " ";
}

/** `line` with its task ticked or unticked; `null` when it holds no task. */
export function toggleTask(line: string): string | null {
  const match = TASK.exec(line);
  if (!match) return null;
  const at = (match[1] ?? "").length + (match[2] ?? "").length + 2;
  const done = match[3] !== " ";
  return `${line.slice(0, at)}${done ? " " : "x"}${line.slice(at + 1)}`;
}

/**
 * `line` as a task: a list item gets a box, a plain line becomes `- [ ] line`; a task loses
 * its box and stays a list item.
 */
export function toggleTaskList(line: string): string {
  const task = TASK.exec(line);
  if (task) {
    const indent = task[1] ?? "";
    const bullet = task[2] ?? "-";
    const rest = line.slice(task[0].length).replace(/^ /, "");
    return `${indent}${bullet} ${rest}`;
  }
  const bullet = BULLET.exec(line);
  if (bullet) {
    const head = bullet[0];
    return `${head}[ ] ${line.slice(head.length)}`;
  }
  const indent = /^\s*/.exec(line)?.[0] ?? "";
  return `${indent}- [ ] ${line.slice(indent.length)}`;
}

/** Done and total tasks outside fenced code blocks. */
export function countTasks(text: string): { done: number; total: number } {
  let done = 0;
  let total = 0;
  let fence: string | null = null;
  for (const line of text.split("\n")) {
    const marker = /^\s*(```|~~~)/.exec(line)?.[1] ?? null;
    if (marker) {
      fence = fence === null ? marker : fence === marker ? null : fence;
      continue;
    }
    if (fence) continue;
    if (isTask(line)) {
      total += 1;
      if (isDoneTask(line)) done += 1;
    }
  }
  return { done, total };
}

/**
 * Words in the note as a reader counts them: the text without Markdown marks, list numbers,
 * task boxes, link addresses or the info strings of code fences; a word holds a letter or a
 * digit. Counts the same as the main process does for Search Notes (`word_count` in
 * `spellbar-builtins`), so the window's footer and the search agree.
 */
export function countWords(text: string): number {
  let count = 0;
  let fence: string | null = null;
  for (const raw of text.split("\n")) {
    const marker = /^\s*(```|~~~)/.exec(raw)?.[1] ?? null;
    if (marker && (fence === null || fence === marker)) {
      fence = fence === null ? marker : null;
      continue;
    }
    const line =
      fence !== null
        ? raw
        : raw
            .replace(/^\s*(?:>\s*)*/, "")
            .replace(/^(?:[-*+]|\d{1,9}[.)])(?:\s+\[[ xX]\](?=\s|$))?(?=\s|$)/, "")
            .replace(/<([a-z][a-z0-9+.-]*:[^\s>]*)>/gi, " $1 ")
            .replace(/<\/?[a-z][^>]*>/gi, " ")
            .replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1");
    for (const word of line.split(/\s+/)) {
      if (/[\p{L}\p{N}]/u.test(word)) count += 1;
    }
  }
  return count;
}

/** The note's title as lists show it: its first line of text without marks. */
export function titleOf(text: string): string | null {
  for (const raw of text.split("\n")) {
    const line = raw
      .trim()
      .replace(/^#+\s*/, "")
      .replace(/^>\s*/, "")
      .replace(/^([-*+]|\d{1,9}[.)]) (\[[ xX]\] )?/, "")
      .replace(/[*_`~]/g, "")
      .trim();
    if (line && !/^[-=*_ ]+$/.test(line)) return line;
  }
  return null;
}
