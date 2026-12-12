import type { Platform } from "@glinto/ui";
import { type Backend, type BarShownState, deferUnlisten } from "./backend";
import { type BarShown_Serialize, commands, events } from "./bindings.gen";
import { isMediaPath } from "./media";

/** The real backend: typed commands and events from the main process. */
export function createTauriBackend(platform: Platform): Backend {
  // Windows' webview serves custom schemes as http://<scheme>.localhost.
  const iconBase = platform === "windows" ? "http://icon.localhost" : "icon://localhost";
  const mediaBase = platform === "windows" ? "http://media.localhost" : "media://localhost";
  const density = Math.max(1, Math.round(window.devicePixelRatio || 1));

  return {
    search: (query) => commands.search(query),
    emptyState: () => commands.emptyState(),
    runAction: (request) => commands.runAction(request),
    rememberedArguments: (itemId) => commands.rememberedArguments(itemId),
    viewSearch: (viewId, query) => commands.viewSearch(viewId, query),
    viewAction: (request) => commands.viewAction(request),
    viewDropdown: (viewId, value) => commands.viewDropdown(viewId, value),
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
    hideBar: () => commands.hideBar(),
    hudDone: () => commands.hudDone(),
    onBarShown: (listener) => {
      let active = true;
      const registration = events.barShown
        .listen((event) => listener(shownState(event.payload)))
        .then(async (unlisten) => {
          // Ask only once listening, so a show can't slip between the answer and the listener.
          const shown = await commands.barState();
          if (shown && active) listener(shownState(shown));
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
    onResultsChanged: (listener) => deferUnlisten(events.resultsChanged.listen(() => listener())),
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

/** The show event as the UI uses it, with absent fields filled in. */
function shownState(shown: BarShown_Serialize): BarShownState {
  return { view: shown.view ?? null, results: shown.results ?? null, reset: shown.reset };
}
