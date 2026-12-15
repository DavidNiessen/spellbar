import type { Platform } from "@spellbar/ui";
import { barPreferences } from "../env";
import { type Backend, deferUnlisten } from "./backend";
import { commands, events } from "./bindings.gen";
import { isMediaPath } from "./media";

/** The real backend: typed commands and events from the main process. */
export function createTauriBackend(platform: Platform): Backend {
  // Windows' webview serves custom schemes as http://<scheme>.localhost.
  const iconBase = platform === "windows" ? "http://icon.localhost" : "icon://localhost";
  const mediaBase = platform === "windows" ? "http://media.localhost" : "media://localhost";
  const canvasBase =
    platform === "windows" ? "http://widget-canvas.localhost" : "widget-canvas://localhost";
  const density = Math.max(1, Math.round(window.devicePixelRatio || 1));
  // Asked once: the harness sets it when it starts the app.
  let perfEnabled: Promise<boolean> | null = null;

  return {
    search: (query, scope) => commands.search(query, scope),
    scopes: () => commands.scopes(),
    completeScope: (text) => commands.completeScope(text),
    openScope: (scope, query) => commands.openScope(scope, query),
    emptyState: () => commands.emptyState(),
    searchHistory: () => commands.searchHistory(),
    runAction: (request) => commands.runAction(request),
    rememberedArguments: (itemId) => commands.rememberedArguments(itemId),
    viewSearch: (viewId, query) => commands.viewSearch(viewId, query),
    viewAction: (request) => commands.viewAction(request),
    viewDropdown: (viewId, value) => commands.viewDropdown(viewId, value),
    viewSelect: async (viewId, itemId) => {
      await commands.viewSelect(viewId, itemId);
    },
    viewLoadMore: (viewId) => commands.viewLoadMore(viewId),
    pickFiles: (title, multiple, directories) => commands.pickFiles(title, multiple, directories),
    closeView: (viewId) => commands.closeView(viewId),
    closeAllViews: () => commands.closeAllViews(),
    emojiProbes: () => commands.emojiProbes(),
    setEmojiSupport: async (version) => {
      await commands.setEmojiSupport(version);
    },
    openUrl: async (url) => {
      await commands.openUrl(url);
    },
    resetRanking: async (itemId) => {
      await commands.resetRanking(itemId);
    },
    openSettings: async (page) => {
      await commands.openSettings(page);
    },
    hideBar: () => commands.hideBar(),
    perfMark: (mark) => {
      perfEnabled ??= commands.perfEnabled().catch(() => false);
      void perfEnabled.then(async (enabled) => {
        if (enabled) await commands.perfMark(mark);
      });
    },
    setBarExpanded: (expanded, animate) => commands.setBarExpanded(expanded, animate),
    onBarPreferencesChanged: (listener) =>
      deferUnlisten(
        events.settingsChanged.listen((event) =>
          listener(barPreferences(event.payload.settings.bar)),
        ),
      ),
    hudDone: () => commands.hudDone(),
    onPickerStarted: (listener) => {
      let active = true;
      const registration = events.pickerStarted
        .listen((event) => listener(event.payload.frame))
        .then(async (unlisten) => {
          // Ask only once listening, so a start can't slip between the answer and the listener.
          const frame = await commands.pickerState();
          if (frame && active) listener(frame);
          return unlisten;
        });
      const unlisten = deferUnlisten(registration);
      return () => {
        active = false;
        unlisten();
      };
    },
    pickerPixels: async (frame) => {
      const response = await fetch(`${mediaBase}/picker/${frame.generation}`);
      if (!response.ok) throw new Error(`the capture is gone (${response.status})`);
      return new Uint8ClampedArray(await response.arrayBuffer());
    },
    pickerDone: (generation, point) => commands.pickerDone(generation, point),
    onAlertsChanged: (listener) => {
      let active = true;
      const registration = events.alertsChanged
        .listen((event) => listener(event.payload.alerts))
        .then(async (unlisten) => {
          // Ask only once listening, so a change can't slip between the answer and the listener.
          const alerts = await commands.alertState();
          if (active) listener(alerts);
          return unlisten;
        });
      const unlisten = deferUnlisten(registration);
      return () => {
        active = false;
        unlisten();
      };
    },
    alertDismiss: (id) => commands.alertDismiss(id),
    alertPerform: (id) => commands.alertPerform(id),
    onBarShown: (listener) => {
      let active = true;
      const registration = events.barShown
        .listen((event) => listener(event.payload))
        .then(async (unlisten) => {
          // Ask only once listening, so a show can't slip between the answer and the listener.
          const shown = await commands.barState();
          if (shown && active) listener(shown);
          return unlisten;
        });
      const unlisten = deferUnlisten(registration);
      return () => {
        active = false;
        unlisten();
      };
    },
    onBarHidden: (listener) => deferUnlisten(events.barHidden.listen(() => listener())),
    onHudMessage: (listener) =>
      deferUnlisten(
        events.hudMessage.listen((event) => listener(event.payload.message, event.payload.failed)),
      ),
    onViewChanged: (listener) =>
      deferUnlisten(events.viewChanged.listen((event) => listener(event.payload.viewId))),
    onViewToast: (listener) =>
      deferUnlisten(
        events.viewToast.listen((event) => listener(event.payload.viewId, event.payload.toast)),
      ),
    onViewsClosed: (listener) =>
      deferUnlisten(events.viewsClosed.listen((event) => listener(event.payload))),
    onResultsChanged: (listener) => deferUnlisten(events.resultsChanged.listen(() => listener())),
    widgetRow: () => commands.widgetRow(),
    widgetContents: (instances) => commands.widgetContents(instances),
    setWidgetRow: async (row) => {
      await commands.setWidgetRow(row);
    },
    refreshWidget: async (instance) => {
      await commands.refreshWidget(instance);
    },
    widgetAction: (instance, row, action) => commands.widgetAction(instance, row, action),
    onWidgetsChanged: (listener) =>
      deferUnlisten(events.widgetsChanged.listen((event) => listener(event.payload))),
    canvasUrl: (path) => `${canvasBase}/${path.split("/").map(encodeURIComponent).join("/")}`,
    canvasCall: async (instance, method, params) =>
      JSON.parse(await commands.canvasCall(instance, method, JSON.stringify(params ?? {}))),
    desktopWidget: (instance) => commands.desktopWidget(instance),
    updateDesktopWidget: async (instance, change) => {
      await commands.updateDesktopWidget(instance, change);
    },
    dragDesktopWidget: async (instance) => {
      await commands.dragDesktopWidget(instance);
    },
    copyWidgetTo: (instance, surface) => commands.copyWidgetTo(instance, surface),
    removeWidget: async (instance) => {
      await commands.removeWidget(instance);
    },
    dockState: () => commands.dockState(),
    updateDock: async (change) => {
      await commands.updateDock(change);
    },
    dockReveal: async (revealed) => {
      await commands.dockReveal(revealed);
    },
    onCustomizeWidgets: (listener) =>
      deferUnlisten(events.customizeWidgets.listen(() => listener())),
    onPluginQuestion: (listener) =>
      deferUnlisten(events.pluginQuestion.listen((event) => listener(event.payload))),
    answerPluginQuestion: (id, choice) => commands.answerPluginQuestion(id, choice),
    onAppearanceChanged: (listener) =>
      deferUnlisten(
        events.settingsChanged.listen((event) => listener(event.payload.settings.appearance)),
      ),
    themeSource: (id) => commands.themesSource(id),
    onThemesChanged: (listener) => deferUnlisten(events.themesChanged.listen(() => listener())),
    onThemePreview: (listener) =>
      deferUnlisten(events.themePreview.listen((event) => listener(event.payload.themeId ?? null))),
    iconUrl: (icon, size) => {
      const query = `?size=${size * density}`;
      if (icon.type === "app") return `${iconBase}/app/${encodeURIComponent(icon.appId)}${query}`;
      if (icon.type === "file") return `${iconBase}/file/${encodeURIComponent(icon.path)}${query}`;
      if (icon.type === "image")
        return `${iconBase}/image/${encodeURIComponent(icon.path)}${query}`;
      return null;
    },
    mediaUrl: (path) => (isMediaPath(path) ? `${mediaBase}/${path}` : null),
  };
}
