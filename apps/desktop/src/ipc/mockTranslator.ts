import type {
  TranslatorBackend,
  TranslatorLanguage,
  TranslatorState,
  TranslatorStream,
  TranslatorTarget,
} from "../translator/backend";

export interface MockTranslatorOptions {
  /** Delay of every call, in milliseconds. */
  latencyMs?: number;
  /** Delay between streamed words; 0 sends the whole translation at once. */
  wordMs?: number;
  /** The remembered target language. */
  target?: string;
  /** What the window shows first. */
  open?: TranslatorTarget;
  /** The clipboard's text. */
  clipboard?: string | null;
  /** Who translates. */
  model?: string | null;
  provider?: TranslatorState["provider"];
  /** Fails every translation with this. */
  failure?: string;
}

export const MOCK_LANGUAGES: TranslatorLanguage[] = [
  { name: "English", native: "English", code: "en" },
  { name: "French", native: "Français", code: "fr" },
  { name: "German", native: "Deutsch", code: "de" },
  { name: "Japanese", native: "日本語", code: "ja" },
  { name: "Spanish", native: "Español", code: "es" },
];

/** A few phrases the mock knows in each language, so that swapping reads naturally. */
const PHRASES: Record<string, string>[] = [
  {
    English: "Good morning! The meeting moves to Thursday at ten.",
    German: "Guten Morgen! Das Meeting wird auf Donnerstag um zehn verschoben.",
    French: "Bonjour ! La réunion est déplacée à jeudi à dix heures.",
    Spanish: "¡Buenos días! La reunión se traslada al jueves a las diez.",
    Japanese: "おはようございます！会議は木曜日の10時に変更になりました。",
  },
];

/** The language of `text`, by the phrases the mock knows, else English. */
export function mockDetect(text: string): string {
  for (const phrase of PHRASES) {
    for (const [language, words] of Object.entries(phrase)) {
      if (words === text.trim()) return language;
    }
  }
  if (/[äöüß]/i.test(text) || /\b(der|die|das|und|ist)\b/i.test(text)) return "German";
  if (/[éèàç]/i.test(text) || /\b(le|la|les|est)\b/i.test(text)) return "French";
  return "English";
}

function mockTranslate(text: string, target: string): string {
  for (const phrase of PHRASES) {
    if (Object.values(phrase).includes(text.trim()) && phrase[target]) return phrase[target];
  }
  return `${text.trim()} (${target})`;
}

/** The in-memory translator backend for the browser preview and tests. */
export function createMockTranslatorBackend(
  options: MockTranslatorOptions = {},
): TranslatorBackend & {
  /** The last translation asked for. */
  last(): { run: number; text: string; source: string | null; target: string } | null;
  /** What was pasted and copied, in order. */
  output(): string[];
  /** The remembered target language. */
  remembered(): string;
  /** Simulates the app opening the window again with `target`. */
  show(target: TranslatorTarget): void;
  /** Simulates a change of the AI settings: from now on translations fail with `failure`, or work. */
  changeAi(failure: string | null): void;
} {
  const latency = options.latencyMs ?? 0;
  const wordMs = options.wordMs ?? 0;
  let remembered = options.target ?? "German";
  let target: TranslatorTarget | null = options.open ?? null;
  let last: { run: number; text: string; source: string | null; target: string } | null = null;
  const output: string[] = [];
  const streamListeners = new Set<(stream: TranslatorStream) => void>();
  const showListeners = new Set<() => void>();
  const aiListeners = new Set<() => void>();
  let failure = options.failure ?? null;
  let timer: ReturnType<typeof setTimeout> | null = null;

  const wait = <T>(value: T): Promise<T> =>
    new Promise((resolve) => setTimeout(() => resolve(value), latency));
  const send = (stream: TranslatorStream) => {
    for (const listener of streamListeners) listener(stream);
  };
  const stop = () => {
    if (timer) clearTimeout(timer);
    timer = null;
  };

  return {
    state: async () =>
      wait({
        languages: structuredClone(MOCK_LANGUAGES),
        target: remembered,
        model: options.model === undefined ? "Qwen3.5 2B (Q4_K_M)" : options.model,
        provider: options.provider ?? null,
      }),
    takeTarget: async () => {
      const taken = target ?? { text: null, from: null, target: null };
      target = null;
      return wait(taken);
    },
    translate: async (run, text, source, language) => {
      stop();
      last = { run, text, source, target: language };
      if (!text.trim()) {
        send({ run, text: "", detected: null, done: true, error: null });
        return wait(undefined);
      }
      const detected = source ?? mockDetect(text);
      if (failure) {
        const error = failure;
        setTimeout(() => send({ run, text: "", detected: null, done: true, error }), 0);
        return wait(undefined);
      }
      const words = mockTranslate(text, language).split(" ");
      let index = 0;
      const step = () => {
        index = wordMs === 0 ? words.length : index + 1;
        const done = index >= words.length;
        send({ run, text: words.slice(0, index).join(" "), detected, done, error: null });
        if (!done) timer = setTimeout(step, wordMs);
      };
      timer = setTimeout(step, wordMs);
      return wait(undefined);
    },
    stop: async () => {
      stop();
      return wait(undefined);
    },
    setTarget: async (language) => {
      remembered = language;
      return wait(undefined);
    },
    copy: async (text) => {
      output.push(`copy ${text}`);
      return wait(undefined);
    },
    paste: async (text) => {
      output.push(`paste ${text}`);
      return wait(undefined);
    },
    clipboard: async () => wait(options.clipboard ?? null),
    openSettings: async () => wait(undefined),
    onStream: (listener) => {
      streamListeners.add(listener);
      return () => streamListeners.delete(listener);
    },
    onShow: (listener) => {
      showListeners.add(listener);
      return () => showListeners.delete(listener);
    },
    onAiChanged: (listener) => {
      aiListeners.add(listener);
      return () => aiListeners.delete(listener);
    },
    last: () => last,
    output: () => [...output],
    remembered: () => remembered,
    show: (next) => {
      target = next;
      for (const listener of showListeners) listener();
    },
    changeAi: (next) => {
      failure = next;
      for (const listener of aiListeners) listener();
    },
  };
}
