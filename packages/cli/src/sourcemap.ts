/**
 * Source maps for development builds: stack traces the plugin host reports name the built
 * modules (`greetings.js?2:41:13`); the terminal shows the sources (`src/greetings.tsx:18:5`).
 */

import { readFileSync } from "node:fs";
import { join, relative, resolve, sep } from "node:path";

/** A position in a source file; lines from 1, columns from 1. */
export interface SourcePosition {
  source: string;
  line: number;
  column: number;
}

const BASE64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const DIGITS = new Map([...BASE64].map((char, index) => [char, index]));

/** Decodes one segment of base64 VLQ numbers. */
export function decodeVlq(segment: string): number[] {
  const values: number[] = [];
  let value = 0;
  let shift = 0;
  for (const char of segment) {
    const digit = DIGITS.get(char);
    if (digit === undefined) throw new Error(`invalid source map character ${char}`);
    value += (digit & 31) << shift;
    if (digit & 32) {
      shift += 5;
    } else {
      values.push(value & 1 ? -(value >>> 1) : value >>> 1);
      value = 0;
      shift = 0;
    }
  }
  return values;
}

/** Positions in generated code mapped to sources. */
export class SourceMap {
  /** Per generated line (from 0): segments of [column, source, line, column], all from 0. */
  private readonly lines: number[][][];

  constructor(
    private readonly sources: string[],
    mappings: string,
  ) {
    const lines: number[][][] = [];
    let source = 0;
    let line = 0;
    let column = 0;
    for (const text of mappings.split(";")) {
      let generated = 0;
      const segments: number[][] = [];
      for (const part of text.split(",")) {
        if (!part) continue;
        const values = decodeVlq(part);
        generated += values[0] ?? 0;
        if (values.length >= 4) {
          source += values[1] ?? 0;
          line += values[2] ?? 0;
          column += values[3] ?? 0;
          segments.push([generated, source, line, column]);
        }
      }
      lines.push(segments);
    }
    this.lines = lines;
  }

  /** Parses a source map; `sources` are resolved against `folder`. */
  static parse(json: string, folder: string): SourceMap {
    const map = JSON.parse(json) as { sources: string[]; sourceRoot?: string; mappings: string };
    const root = map.sourceRoot ?? "";
    return new SourceMap(
      map.sources.map((source) => resolve(folder, root, source)),
      map.mappings,
    );
  }

  /** The source position of a generated line and column (both from 1). */
  lookup(line: number, column: number): SourcePosition | null {
    const segments = this.lines[line - 1];
    if (!segments?.length) return null;
    let best: number[] | undefined;
    for (const segment of segments) {
      if ((segment[0] ?? 0) <= column - 1) best = segment;
      else break;
    }
    best ??= segments[0];
    if (!best) return null;
    const source = this.sources[best[1] ?? 0];
    if (source === undefined) return null;
    return { source, line: (best[2] ?? 0) + 1, column: (best[3] ?? 0) + 1 };
  }
}

/** The development build's source maps, read when a stack names a module. */
export class SourceMaps {
  private readonly cache = new Map<string, SourceMap | null>();

  constructor(private readonly root: string) {}

  /** Forgets the maps after a rebuild. */
  clear(): void {
    this.cache.clear();
  }

  private map(command: string): SourceMap | null {
    if (!this.cache.has(command)) {
      const dist = join(this.root, "dist");
      try {
        this.cache.set(
          command,
          SourceMap.parse(readFileSync(join(dist, `${command}.js.map`), "utf8"), dist),
        );
      } catch {
        this.cache.set(command, null);
      }
    }
    return this.cache.get(command) ?? null;
  }

  /** Rewrites positions in built modules (`name.js?3:10:5`) to the plugin's sources. */
  rewrite(text: string): string {
    return text.replace(
      /\b([\w-]+)\.js(?:\?\d+)?:(\d+)(?::(\d+))?/g,
      (whole, command: string, line: string, column: string | undefined) => {
        const position = this.map(command)?.lookup(Number(line), Number(column ?? 1));
        if (!position) return whole;
        const file = relative(this.root, position.source).split(sep).join("/");
        return `${file}:${position.line}:${position.column}`;
      },
    );
  }
}
