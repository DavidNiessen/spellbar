import { deferUnlisten, type Unlisten } from "../ipc/backend";
import {
  commands,
  events,
  type TranslatorLanguage,
  type TranslatorState_Serialize,
  type TranslatorStream_Serialize,
  type TranslatorTarget_Serialize,
} from "../ipc/bindings.gen";

export type { TranslatorLanguage };
export type TranslatorStream = TranslatorStream_Serialize;
export type TranslatorState = TranslatorState_Serialize;
export type TranslatorTarget = TranslatorTarget_Serialize;

/**
 * Everything the translator window asks of the main process (AI-9). A translation streams
 * as `onStream` events tagged with the run that started it.
 */
export interface TranslatorBackend {
  /** The languages, the remembered target language and who translates. */
  state(): Promise<TranslatorState>;
  /** What the window should show, once: after it opened and after `onShow`. */
  takeTarget(): Promise<TranslatorTarget>;
  /** Translates `text` into `target`, from `source` or a detected language; stops the last. */
  translate(run: number, text: string, source: string | null, target: string): Promise<void>;
  stop(): Promise<void>;
  /** Remembers the language translations go into (`[ai] translate-to`). */
  setTarget(language: string): Promise<void>;
  copy(text: string): Promise<void>;
  /** Hides the window and pastes into the application in front. */
  paste(text: string): Promise<void>;
  /** The clipboard's text, or `null`. */
  clipboard(): Promise<string | null>;
  /** Opens Settings › AI, to download a model or pick a provider. */
  openSettings(): Promise<void>;
  onStream(listener: (stream: TranslatorStream) => void): Unlisten;
  /** The app asks the open window to show what `takeTarget` answers. */
  onShow(listener: () => void): Unlisten;
  /** The model, the providers or the settings changed. */
  onAiChanged(listener: () => void): Unlisten;
}

/** The real backend: typed commands and events from the main process. */
export function createTauriTranslatorBackend(): TranslatorBackend {
  return {
    state: () => commands.translatorState(),
    takeTarget: () => commands.translatorTakeTarget(),
    translate: async (run, text, source, target) => {
      await commands.translatorTranslate(run, text, source, target);
    },
    stop: async () => {
      await commands.translatorStop();
    },
    setTarget: async (language) => {
      await commands.translatorSetTarget(language);
    },
    copy: async (text) => {
      await commands.translatorCopy(text);
    },
    paste: async (text) => {
      await commands.translatorPaste(text);
    },
    clipboard: () => commands.translatorClipboard(),
    openSettings: async () => {
      await commands.openSettings("ai");
    },
    onStream: (listener) =>
      deferUnlisten(events.translatorStream.listen((event) => listener(event.payload))),
    onShow: (listener) => deferUnlisten(events.showTranslator.listen(() => listener())),
    onAiChanged: (listener) => deferUnlisten(events.aiChanged.listen(() => listener())),
  };
}
