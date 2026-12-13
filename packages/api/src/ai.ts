/**
 * Asking the model. The app answers with the model the user chose for extensions in
 * Settings › AI (the on-device model unless they picked a provider). Needs the `ai`
 * capability.
 */

import { useCallback, useEffect, useRef, useState } from "react";
import { callAsync } from "./bridge";

/** How to ask. */
export interface AskOptions {
  /** Instructions that come before the prompt. */
  system?: string;
  /** From 0 (the same answer every time) to 2 (more varied); the model's default if left out. */
  creativity?: number;
}

/** An answer arriving piece by piece. */
export interface AnswerStream extends AsyncIterable<string> {
  /** The whole answer, once it is complete. */
  text(): Promise<string>;
  /** Stops the answer; the iteration ends. */
  cancel(): void;
}

interface Next {
  text: string;
  done: boolean;
}

function stream(prompt: string, options: AskOptions): AnswerStream {
  let started: Promise<number> | null = null;
  let cancelled = false;
  let consumed = false;
  const start = () => {
    started ??= (callAsync("ai.ask", { prompt, ...options }) as Promise<{ id: number }>).then(
      ({ id }) => id,
    );
    return started;
  };
  async function* pieces(): AsyncGenerator<string> {
    if (consumed) throw new Error("an answer can be read once");
    consumed = true;
    const id = await start();
    try {
      while (!cancelled) {
        const next = (await callAsync("ai.next", { id })) as Next;
        if (next.text && !cancelled) yield next.text;
        if (next.done) return;
      }
    } finally {
      // Left early (break, an error): the model stops.
      if (!cancelled) {
        cancelled = true;
        void callAsync("ai.cancel", { id }).catch(() => {});
      }
    }
  }
  return {
    [Symbol.asyncIterator]: pieces,
    async text() {
      let answer = "";
      for await (const piece of pieces()) answer += piece;
      return answer;
    },
    cancel() {
      if (cancelled) return;
      cancelled = true;
      if (started) void started.then((id) => callAsync("ai.cancel", { id })).catch(() => {});
    },
  };
}

/** The model, for plugins that declare the `ai` capability. */
export const AI = {
  /** Asks `prompt` and resolves with the whole answer. */
  ask(prompt: string, options: AskOptions = {}): Promise<string> {
    return stream(prompt, options).text();
  },
  /**
   * Asks `prompt` and yields the answer as it arrives:
   *
   * ```ts
   * for await (const piece of AI.stream("Summarise: …")) setText((text) => text + piece);
   * ```
   */
  stream(prompt: string, options: AskOptions = {}): AnswerStream {
    return stream(prompt, options);
  },
};

/** The state of {@link useAI}. */
export interface AIState {
  /** The answer so far. */
  data: string;
  /** Whether the answer is still arriving. */
  isLoading: boolean;
  error: Error | undefined;
  /** Asks again. */
  revalidate(): void;
}

/**
 * Asks `prompt` when the component mounts and whenever it changes, and renders the answer
 * as it arrives. `execute: false` waits, for prompts that need input first.
 */
export function useAI(prompt: string, options: AskOptions & { execute?: boolean } = {}): AIState {
  const { execute = true, system, creativity } = options;
  const [state, setState] = useState<Omit<AIState, "revalidate">>({
    data: "",
    isLoading: execute,
    error: undefined,
  });
  const [revision, setRevision] = useState(0);
  const latest = useRef(0);

  useEffect(() => {
    if (!execute || !prompt.trim()) {
      setState((current) => ({ ...current, isLoading: false }));
      return;
    }
    const run = ++latest.current;
    const answer = stream(prompt, {
      ...(system === undefined ? {} : { system }),
      ...(creativity === undefined ? {} : { creativity }),
    });
    setState({ data: "", isLoading: true, error: undefined });
    void (async () => {
      try {
        for await (const piece of answer) {
          if (run !== latest.current) return;
          setState((current) => ({ ...current, data: current.data + piece }));
        }
        if (run === latest.current) setState((current) => ({ ...current, isLoading: false }));
      } catch (error) {
        if (run !== latest.current) return;
        const failure = error instanceof Error ? error : new Error(String(error));
        setState((current) => ({ ...current, isLoading: false, error: failure }));
      }
    })();
    void revision;
    return () => answer.cancel();
  }, [prompt, system, creativity, execute, revision]);

  const revalidate = useCallback(() => setRevision((value) => value + 1), []);
  return { ...state, revalidate };
}
