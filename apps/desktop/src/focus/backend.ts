import { deferUnlisten, type Unlisten } from "../ipc/backend";
import {
  commands,
  events,
  type FocusBarState_Serialize,
  type Nudge_Serialize,
} from "../ipc/bindings.gen";

export type FocusBarState = FocusBarState_Serialize;
export type Nudge = Nudge_Serialize;

/** Everything the focus bar asks of the main process (FOCUS-1). */
export interface FocusBackend {
  /** The running session, or `null` when none runs. */
  state(): Promise<FocusBarState | null>;
  togglePause(): Promise<void>;
  extend(minutes: number): Promise<void>;
  end(): Promise<void>;
  /** Lets a blocked app through for the rest of the session. */
  allowApp(key: string): Promise<void>;
  /** Asks the app that owns `window` to quit. */
  quitApp(window: string): Promise<void>;
  /** Moves the bar with the pointer, while the button is held. */
  drag(): Promise<void>;
  /** Makes the bar this many logical pixels tall. */
  resize(height: number): Promise<void>;
  onChanged(listener: (state: FocusBarState | null) => void): Unlisten;
  onNudge(listener: (nudge: Nudge) => void): Unlisten;
}

/** The real backend: typed commands and events from the main process. */
export function createTauriFocusBackend(): FocusBackend {
  return {
    state: () => commands.focusState(),
    togglePause: async () => {
      await commands.focusTogglePause();
    },
    extend: async (minutes) => {
      await commands.focusExtend(minutes);
    },
    end: async () => {
      await commands.focusEnd();
    },
    allowApp: async (key) => {
      await commands.focusAllowApp(key);
    },
    quitApp: async (window) => {
      await commands.focusQuitApp(window);
    },
    drag: async () => {
      await commands.focusBarDrag();
    },
    resize: async (height) => {
      await commands.focusBarResize(height);
    },
    onChanged: (listener) =>
      deferUnlisten(events.focusChanged.listen((event) => listener(event.payload.state))),
    onNudge: (listener) =>
      deferUnlisten(events.focusNudge.listen((event) => listener(event.payload.nudge))),
  };
}
