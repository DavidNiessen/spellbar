import type { Appearance, BarPreferences } from "../env";
import type {
  ActionOutcome,
  Alert,
  BarShown,
  DesktopWidgetChange,
  DesktopWidgetState,
  DockChange,
  DockState,
  EmojiProbe,
  Icon,
  PerfMark,
  PickerFrame,
  PickerPoint,
  PluginQuestion,
  RunAction,
  ScopeInfo,
  SearchResponse,
  ToastMessage,
  View,
  ViewAction,
  ViewId,
  ViewsClosed,
  WidgetCard,
  WidgetPlacement,
  WidgetRow,
  WidgetsChanged,
} from "./types";

/** Stops listening. */
export type Unlisten = () => void;

/**
 * Everything the UI asks of the main process. The app uses the Tauri implementation; the
 * browser development server, tests and screenshots use the in-memory mock.
 */
export interface Backend {
  /**
   * Root search, or search within a scope (BAR-17). Without a scope, a query that starts with
   * a scope keyword is searched in that scope and the response says so.
   */
  search(query: string, scope: string | null): Promise<SearchResponse>;
  /** The scopes root search can be narrowed to, in the order Tab goes through them. */
  scopes(): Promise<ScopeInfo[]>;
  /** The scope Tab enters after `text`, if any. */
  completeScope(text: string): Promise<ScopeInfo | null>;
  /** Opens a scope that searches a command's view, with `query` as its search text. */
  openScope(scope: string, query: string): Promise<ActionOutcome>;
  emptyState(): Promise<SearchResponse>;
  /** Searches the user ran, newest first, for ↑ on an empty search; empty when off (BAR-12). */
  searchHistory(): Promise<string[]>;
  /** Runs an action of a root search result. */
  runAction(request: RunAction): Promise<ActionOutcome>;
  /** The values an item's arguments last ran with, by position. */
  rememberedArguments(itemId: string): Promise<string[]>;
  /** Renders an open view for its search text. */
  viewSearch(viewId: ViewId, query: string): Promise<View>;
  /** Runs an action of a row of an open view. */
  viewAction(request: ViewAction): Promise<ActionOutcome>;
  /** Picks a value in a view's search bar dropdown. */
  viewDropdown(viewId: ViewId, value: string): Promise<View>;
  /**
   * Tells a view which row is selected (`null` when none), for a plugin's
   * `onSelectionChange`. The bar throttles these.
   */
  viewSelect(viewId: ViewId, itemId: string | null): Promise<void>;
  /** Loads the next page of a paginated list or grid and renders it again. */
  viewLoadMore(viewId: ViewId): Promise<View>;
  /**
   * Asks for files (or folders) with the system's dialog, for a form's file picker. Empty when
   * the user cancelled.
   */
  pickFiles(title: string, multiple: boolean, directories: boolean): Promise<string[]>;
  /** Closes a view the user navigated away from. */
  closeView(viewId: ViewId): Promise<void>;
  /** Closes every view, when the bar returns to root search. */
  closeAllViews(): Promise<void>;
  /** One emoji per emoji version, oldest first, to test the emoji font with. */
  emojiProbes(): Promise<EmojiProbe[]>;
  /** The newest emoji version the font draws; `null` shows every emoji. */
  setEmojiSupport(version: string | null): Promise<void>;
  /** Opens a link from a view (Markdown or metadata) in the default browser. */
  openUrl(url: string): Promise<void>;
  resetRanking(itemId: string): Promise<void>;
  /** Opens the settings window at a page (its last page when `null`); the bar hides. */
  openSettings(page: string | null): Promise<void>;
  hideBar(): Promise<void>;
  /**
   * Tells the performance harness (`pnpm perf`) that the bar's page painted `mark`: its
   * first frame, or the bar after a show. Does nothing unless the harness asked for a report.
   */
  perfMark(mark: PerfMark): void;
  /**
   * In compact mode (BAR-11), shows the whole bar or only its search field; `animate` lets the
   * main process move the window's edge with a spring, where the page cannot animate the
   * window's material itself.
   */
  setBarExpanded(expanded: boolean, animate: boolean): Promise<void>;
  /** Calls `listener` with the bar's preferences whenever the settings file changes. */
  onBarPreferencesChanged(listener: (preferences: BarPreferences) => void): Unlisten;
  hudDone(): Promise<void>;
  /**
   * Calls `listener` with every screen capture the color picker window is to show, and once
   * as soon as listening starts if one is already waiting: it can start before the page has
   * loaded.
   */
  onPickerStarted(listener: (frame: PickerFrame) => void): Unlisten;
  /** The pixels of a capture as RGBA, four bytes per pixel, row by row from the top. */
  pickerPixels(frame: PickerFrame): Promise<Uint8ClampedArray>;
  /** Ends the pick of capture `generation` with the pixel at `point`, or cancels it (`null`). */
  pickerDone(generation: number, point: PickerPoint | null): Promise<void>;
  /**
   * Calls `listener` with every alert the alert window is to show, newest first, whenever
   * they change, and once as soon as listening starts: they can be shown before the page has
   * loaded. Alerts stand in for notifications the system cannot show.
   */
  onAlertsChanged(listener: (alerts: Alert[]) => void): Unlisten;
  /** Dismisses alert `id`. */
  alertDismiss(id: number): Promise<void>;
  /** Runs the action of alert `id`, such as restarting the timer, and dismisses it. */
  alertPerform(id: number): Promise<void>;
  /**
   * Calls `listener` whenever the bar is shown, and once as soon as listening starts if the
   * bar is already showing: it can be shown before the page has loaded. `shown.view` is a
   * view the main process opened for the bar to show instead of root search, and
   * `shown.search` a root search it opened, from a link, the command line or an item hotkey;
   * `shown.reset` asks to start over at root search after the pop-to-root delay.
   */
  onBarShown(listener: (shown: BarShown) => void): Unlisten;
  onBarHidden(listener: () => void): Unlisten;
  /** Calls `listener` with a HUD message, and whether it reports a failure. */
  onHudMessage(listener: (message: string, failed: boolean) => void): Unlisten;
  /** Calls `listener` when an open view changed on its own, such as a running script's output. */
  onViewChanged(listener: (viewId: ViewId) => void): Unlisten;
  /**
   * Calls `listener` when an open view shows a toast, or hides it (`null`), after the action
   * that started it returned, such as a plugin's toast at the end of a slow request.
   */
  onViewToast(listener: (viewId: ViewId, toast: ToastMessage | null) => void): Unlisten;
  /**
   * Calls `listener` when open views cannot be shown any more (their plugin was reloaded
   * during development): the bar goes back below the first of them and shows the toast.
   */
  onViewsClosed(listener: (closed: ViewsClosed) => void): Unlisten;
  /** Calls `listener` when a plugin asks the user something, such as whether it may use a capability. */
  onPluginQuestion(listener: (question: PluginQuestion) => void): Unlisten;
  /** Answers a plugin's question with the ID of the picked choice; `null` dismisses it. */
  answerPluginQuestion(id: number, choice: string | null): Promise<void>;
  /** Calls `listener` when root search results changed on their own (inline scripts). */
  onResultsChanged(listener: () => void): Unlisten;
  /** Calls `listener` with the appearance whenever the settings file changes. */
  onAppearanceChanged(listener: (appearance: Appearance) => void): Unlisten;
  /** The file of theme `id` when it is not built in (EXT-10); `null` for built-in themes. */
  themeSource(id: string): Promise<string | null>;
  /** Calls `listener` when theme files changed on disk, were saved, installed or removed. */
  onThemesChanged(listener: () => void): Unlisten;
  /** Calls `listener` with a theme to preview in the bar, or `null` to end the preview. */
  onThemePreview(listener: (themeId: string | null) => void): Unlisten;
  /** The widgets that can be placed and the bar's widget row (EXT-5). */
  widgetRow(): Promise<WidgetRow>;
  /**
   * What placements show now; one that has not rendered yet comes without content and
   * `onWidgetsChanged` says when it has.
   */
  widgetContents(instances: string[]): Promise<WidgetCard[]>;
  /** Replaces the bar's widget row, as customize mode leaves it. */
  setWidgetRow(row: WidgetPlacement[]): Promise<void>;
  /** Renders a placement again with fresh data. */
  refreshWidget(instance: string): Promise<void>;
  /** Runs an action of a widget (`row` `""` for the card itself). */
  widgetAction(instance: string, row: string, action: string): Promise<ActionOutcome>;
  /** Calls `listener` when the widget layout or the content of placements changed. */
  onWidgetsChanged(listener: (changed: WidgetsChanged) => void): Unlisten;
  /** URL of a canvas widget's frame, from its content's `path`. */
  canvasUrl(path: string): string;
  /**
   * A call of a canvas widget's frame through its bridge (storage, preferences, environment,
   * fetch, open), answered by the main process for placement `instance`.
   */
  canvasCall(instance: string, method: string, params: unknown): Promise<unknown>;
  /** A desktop widget, for its window; `null` once it is gone. */
  desktopWidget(instance: string): Promise<DesktopWidgetState | null>;
  /** Changes a desktop widget: its level, lock or size. */
  updateDesktopWidget(instance: string, change: DesktopWidgetChange): Promise<void>;
  /** Starts moving a desktop widget's window with the pointer. */
  dragDesktopWidget(instance: string): Promise<void>;
  /** Places a copy of a placement on the desktop or in the dock; resolves to the new one. */
  copyWidgetTo(instance: string, surface: "desktop" | "dock"): Promise<string>;
  /** Removes a placement from wherever it is. */
  removeWidget(instance: string): Promise<void>;
  /** The dock, for its window. */
  dockState(): Promise<DockState>;
  /** Changes the dock: its edge, auto-hide, or whether it shows. */
  updateDock(change: DockChange): Promise<void>;
  /** Slides an auto-hiding dock out, or back. */
  dockReveal(revealed: boolean): Promise<void>;
  /** Calls `listener` when the bar should enter customize mode for its widget row. */
  onCustomizeWidgets(listener: () => void): Unlisten;
  /**
   * URL of an application or file icon at `size` CSS pixels (the backend picks the pixel
   * density); `null` for other icons and icons the backend cannot serve.
   */
  iconUrl(icon: Icon, size: number): string | null;
  /**
   * URL of a `media:` image a view shows, such as `clipboard/42` for `media:clipboard/42`;
   * `null` for a path the backend does not serve.
   */
  mediaUrl(path: string): string | null;
}

/** Turns an async unlisten registration into a synchronous `Unlisten`. */
export function deferUnlisten(registration: Promise<() => void>): Unlisten {
  let unlisten: (() => void) | undefined;
  let cancelled = false;
  registration.then((fn) => {
    if (cancelled) fn();
    else unlisten = fn;
  });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** A readable message for anything a command rejects with. */
export function errorMessage(error: unknown): string {
  if (typeof error === "object" && error !== null && "message" in error) {
    const message = (error as { message: unknown }).message;
    if (typeof message === "string" && message) return sentenceCase(message);
  }
  if (typeof error === "string" && error) return sentenceCase(error);
  return "Something went wrong";
}

/**
 * Starts a message with a capital letter, as every other message in the app does. Errors
 * from libraries and the system often start in lower case ("failed to …"); a first word that
 * is a name rather than an ordinary word (`xdg-open`, a path, `iCloud`) is left alone.
 */
export function sentenceCase(message: string): string {
  return /^[a-z]+(?=[\s,:]|$)/.test(message)
    ? message.charAt(0).toUpperCase() + message.slice(1)
    : message;
}
