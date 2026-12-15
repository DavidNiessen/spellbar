import {
  createStreamAnnouncer,
  Glyph,
  Kbd,
  matchesShortcut,
  type Platform,
  parseShortcut,
  shortcutKeys,
} from "@spellbar/ui";
import { ChevronDown } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { errorMessage } from "../ipc/backend";
import type {
  TranslatorBackend,
  TranslatorLanguage,
  TranslatorState,
  TranslatorStream,
} from "./backend";
import styles from "./TranslatorApp.module.css";

/** The window's keyboard shortcuts, as the buttons and the footer show them. */
export const SHORTCUTS = {
  paste: "mod+enter",
  copy: "mod+shift+c",
  swap: "mod+shift+s",
  stop: "mod+.",
} as const;

type ShortcutName = keyof typeof SHORTCUTS;

const PARSED = Object.fromEntries(
  Object.entries(SHORTCUTS).map(([name, text]) => [name, parseShortcut(text)]),
) as Record<ShortcutName, ReturnType<typeof parseShortcut>>;

/** How long typing must pause before the text is translated. */
export const TYPING_PAUSE_MS = 450;

export interface TranslatorAppProps {
  backend: TranslatorBackend;
  platform: Platform;
}

/** "German (Deutsch)", or "English" when both names are the same. */
export function languageLabel(language: TranslatorLanguage): string {
  return language.native === language.name
    ? language.name
    : `${language.name} (${language.native})`;
}

/** The footer's line about who translates and where the text goes. */
export function whoTranslates(state: TranslatorState | null): string {
  if (!state) return "";
  if (state.provider?.leavesDevice) {
    return `${state.provider.name} translates, so the text is sent to it`;
  }
  if (state.provider) return `${state.provider.name} translates on this computer`;
  return state.model
    ? `Translated on this computer by ${state.model}`
    : "Translated on this computer";
}

/** Where the text came from, for the source pane. */
function fromLabel(from: string | null): string | null {
  if (from === "selection") return "From the selected text";
  if (from === "bar") return "From the bar";
  return null;
}

/**
 * The translator window (AI-9): the text on the left, its translation on the right. The source
 * language is detected (or picked), the target language is remembered as `[ai] translate-to`,
 * and the translation streams in a moment after typing stops.
 */
export function TranslatorApp({ backend, platform }: TranslatorAppProps) {
  const [state, setState] = useState<TranslatorState | null>(null);
  const [text, setText] = useState("");
  /** The source language picked; `null` detects it. */
  const [source, setSource] = useState<string | null>(null);
  const [target, setTarget] = useState<string | null>(null);
  const [result, setResult] = useState<TranslatorStream | null>(null);
  const [from, setFrom] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const run = useRef(0);
  /** The next translation starts at once (a swap, a language change, a text handed over). */
  const immediate = useRef(false);
  const sourceRef = useRef<HTMLTextAreaElement>(null);

  /** Counts changes of the AI settings, so the text is translated again by whoever now translates. */
  const [aiRevision, setAiRevision] = useState(0);

  // The languages and who translates; again when the AI settings change.
  useEffect(() => {
    const load = () => {
      backend
        .state()
        .then((next) => {
          setState(next);
          setTarget((current) => current ?? next.target);
        })
        .catch((error: unknown) => setProblem(errorMessage(error)));
    };
    load();
    return backend.onAiChanged(() => {
      load();
      immediate.current = true;
      setAiRevision((revision) => revision + 1);
    });
  }, [backend]);

  // What the app asked the window to show: at start, and each time it is opened again.
  useEffect(() => {
    const take = () => {
      backend
        .takeTarget()
        .then((next) => {
          if (next.text !== null && next.text !== undefined) {
            immediate.current = true;
            setText(next.text);
            setSource(null);
            setFrom(next.from ?? null);
          }
          if (next.target) {
            immediate.current = true;
            setTarget(next.target);
          }
          sourceRef.current?.focus();
        })
        .catch(() => {});
    };
    take();
    return backend.onShow(take);
  }, [backend]);

  useEffect(
    () =>
      backend.onStream((stream) => {
        if (stream.run !== run.current) return;
        setResult(stream);
      }),
    [backend],
  );

  // Translate a moment after the text or a language changed, and again when the AI settings did.
  // biome-ignore lint/correctness/useExhaustiveDependencies: aiRevision only triggers a new run.
  useEffect(() => {
    if (!target) return;
    const delay = immediate.current ? 0 : TYPING_PAUSE_MS;
    immediate.current = false;
    const timer = setTimeout(() => {
      run.current += 1;
      setProblem(null);
      if (!text.trim()) {
        setResult(null);
        void backend.stop().catch(() => {});
        return;
      }
      setResult({ run: run.current, text: "", detected: null, done: false, error: null });
      backend
        .translate(run.current, text, source, target)
        .catch((error: unknown) => setProblem(errorMessage(error)));
    }, delay);
    return () => clearTimeout(timer);
  }, [backend, text, source, target, aiRevision]);

  const flash = useCallback((message: string) => {
    setNotice(message);
    setTimeout(() => setNotice((current) => (current === message ? null : current)), 1800);
  }, []);

  const translation = result?.text ?? "";
  const failure = problem ?? result?.error ?? null;
  const streaming = Boolean(result && !result.done) && failure === null;
  const detected = source === null ? (result?.detected ?? null) : null;
  const sourceLanguage = source ?? detected;
  const needsModel = failure !== null && /Settings › AI/.test(failure);

  // Screen readers hear the translation by sentences as it streams, not token by token.
  const [speaker] = useState(() => createStreamAnnouncer());
  const resultDone = result?.done ?? false;
  useEffect(() => {
    if (!translation) speaker.reset();
    else if (resultDone) speaker.finish(translation);
    else speaker.update(translation);
  }, [speaker, translation, resultDone]);
  useEffect(() => () => speaker.reset(), [speaker]);

  const chooseTarget = useCallback(
    (language: string) => {
      immediate.current = true;
      setTarget(language);
      backend.setTarget(language).catch((error: unknown) => setProblem(errorMessage(error)));
    },
    [backend],
  );

  const swap = useCallback(() => {
    if (!sourceLanguage || !target || sourceLanguage === target) return;
    const nextText = result?.done && translation.trim() ? translation : text;
    immediate.current = true;
    setSource(target);
    chooseTarget(sourceLanguage);
    setText(nextText);
    setFrom(null);
  }, [sourceLanguage, target, result, translation, text, chooseTarget]);

  const copy = useCallback(() => {
    if (!translation.trim()) return;
    backend
      .copy(translation)
      .then(() => flash("Copied the translation"))
      .catch((error: unknown) => setProblem(errorMessage(error)));
  }, [backend, translation, flash]);

  const paste = useCallback(() => {
    if (!translation.trim() || streaming) return;
    backend.paste(translation).catch((error: unknown) => setProblem(errorMessage(error)));
  }, [backend, translation, streaming]);

  const stop = useCallback(() => {
    run.current += 1;
    void backend.stop().catch(() => {});
    setResult((current) => (current ? { ...current, done: true } : current));
  }, [backend]);

  const pasteClipboard = useCallback(() => {
    backend
      .clipboard()
      .then((clipboard) => {
        if (clipboard === null) {
          flash("The clipboard holds no text");
          return;
        }
        immediate.current = true;
        setText(clipboard);
        setFrom(null);
        sourceRef.current?.focus();
      })
      .catch((error: unknown) => setProblem(errorMessage(error)));
  }, [backend, flash]);

  // The window's shortcuts work wherever the focus is.
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const name = (Object.keys(PARSED) as ShortcutName[]).find((candidate) => {
        const shortcut = PARSED[candidate];
        return shortcut && matchesShortcut(event, shortcut, platform);
      });
      if (!name) return;
      event.preventDefault();
      if (name === "paste") paste();
      else if (name === "copy") copy();
      else if (name === "swap") swap();
      else if (name === "stop") stop();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [platform, paste, copy, swap, stop]);

  const languages = state?.languages ?? [];
  const canSwap = Boolean(sourceLanguage && target && sourceLanguage !== target);
  const alreadyInTarget =
    result?.done && detected !== null && detected === target && !failure && text.trim() !== "";

  return (
    <div className={styles.window}>
      <header className={styles.toolbar}>
        <span className={`${styles.languageWrap} ${styles.from}`}>
          <select
            className={styles.language}
            aria-label="Translate from"
            value={source ?? ""}
            onChange={(event) => {
              immediate.current = true;
              setSource(event.target.value || null);
            }}
          >
            <option value="">{detected ? `Detected: ${detected}` : "Detect Language"}</option>
            {languages.map((language) => (
              <option key={language.code} value={language.name}>
                {languageLabel(language)}
              </option>
            ))}
          </select>
          <ChevronDown size={14} aria-hidden="true" />
        </span>
        <button
          type="button"
          className={styles.iconButton}
          aria-label="Swap Languages"
          aria-keyshortcuts={SHORTCUTS.swap}
          title={`Swap Languages (${shortcutText(SHORTCUTS.swap, platform)})`}
          disabled={!canSwap}
          onClick={swap}
        >
          <Glyph name="convert" size={15} />
        </button>
        <span className={`${styles.languageWrap} ${styles.to}`}>
          <select
            className={styles.language}
            aria-label="Translate to"
            value={target ?? ""}
            onChange={(event) => chooseTarget(event.target.value)}
          >
            {languages.map((language) => (
              <option key={language.code} value={language.name}>
                {languageLabel(language)}
              </option>
            ))}
          </select>
          <ChevronDown size={14} aria-hidden="true" />
        </span>
      </header>

      <main className={styles.panes}>
        <h1 className="visually-hidden">Translator</h1>
        <section className={styles.pane} aria-label="Text">
          <textarea
            ref={sourceRef}
            className={styles.source}
            aria-label="Text to translate"
            placeholder="Type or paste text to translate"
            value={text}
            // biome-ignore lint/a11y/noAutofocus: the window opens to type or paste the text.
            autoFocus
            spellCheck={false}
            onChange={(event) => {
              setText(event.target.value);
              setFrom(null);
            }}
          />
          <div className={styles.paneBar}>
            <span className={styles.paneNote}>
              {fromLabel(from) ??
                (text ? `${text.length} ${text.length === 1 ? "character" : "characters"}` : "")}
            </span>
            {text ? (
              <button
                type="button"
                className={styles.button}
                onClick={() => {
                  setText("");
                  setFrom(null);
                  sourceRef.current?.focus();
                }}
              >
                Clear
              </button>
            ) : (
              <button type="button" className={styles.button} onClick={pasteClipboard}>
                <Glyph name="clipboard" size={13} /> Paste from Clipboard
              </button>
            )}
          </div>
        </section>

        <section className={styles.pane} data-kind="result" aria-label="Translation">
          <div className={styles.result} aria-busy={streaming}>
            {translation ? (
              <p className={styles.translation}>{translation}</p>
            ) : streaming ? (
              <p className={styles.placeholder}>Translating…</p>
            ) : !failure ? (
              <p className={styles.placeholder}>The translation appears here.</p>
            ) : null}
            {failure && (
              <div className={styles.problem} role="alert">
                <Glyph name="warning" size={14} />
                <span>{failure}</span>
                {needsModel && (
                  <button
                    type="button"
                    className={styles.linkButton}
                    onClick={() => void backend.openSettings().catch(() => {})}
                  >
                    Open AI Settings
                  </button>
                )}
              </div>
            )}
            {alreadyInTarget && (
              <p className={styles.note} role="note">
                The text is already in {target}. Pick another language to translate it into.
              </p>
            )}
          </div>
          <div className={styles.paneBar}>
            <span className={styles.paneNote} aria-live="polite">
              {notice ?? ""}
            </span>
            <button
              type="button"
              className={styles.button}
              disabled={!translation.trim()}
              onClick={copy}
            >
              <Glyph name="copy" size={13} /> Copy{" "}
              <Kbd shortcut={SHORTCUTS.copy} platform={platform} className={styles.kbd ?? ""} />
            </button>
            {streaming ? (
              <button type="button" className={styles.button} onClick={stop}>
                <Glyph name="stop" size={13} /> Stop{" "}
                <Kbd shortcut={SHORTCUTS.stop} platform={platform} className={styles.kbd ?? ""} />
              </button>
            ) : (
              <button
                type="button"
                className={styles.button}
                data-variant="primary"
                disabled={!translation.trim()}
                onClick={paste}
              >
                Paste{" "}
                <Kbd shortcut={SHORTCUTS.paste} platform={platform} className={styles.kbd ?? ""} />
              </button>
            )}
          </div>
        </section>
      </main>

      <footer className={styles.footer}>
        <Glyph name={state?.provider?.leavesDevice ? "cloud" : "cpu"} size={12} />
        <span>{whoTranslates(state)}</span>
        <span className={styles.footerKeys}>
          <Kbd shortcut={SHORTCUTS.swap} platform={platform} className={styles.kbd ?? ""} /> swap
        </span>
      </footer>
    </div>
  );
}

function shortcutText(shortcut: string, platform: Platform): string {
  const keys = parseShortcut(shortcut);
  return keys ? shortcutKeys(keys, platform).join("") : shortcut;
}
