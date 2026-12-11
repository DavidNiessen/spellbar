import type { Platform } from "@glinto/ui";
import { type Backend, deferUnlisten } from "./backend";
import { commands, events } from "./bindings.gen";

/** The real backend: typed commands and events from the main process. */
export function createTauriBackend(platform: Platform): Backend {
  // Windows' webview serves custom schemes as http://<scheme>.localhost.
  const iconBase = platform === "windows" ? "http://icon.localhost" : "icon://localhost";
  const density = Math.max(1, Math.round(window.devicePixelRatio || 1));

  return {
    search: (query) => commands.search(query),
    emptyState: () => commands.emptyState(),
    runAction: (query, itemId, actionId) => commands.runAction(query, itemId, actionId),
    resetRanking: async (itemId) => {
      await commands.resetRanking(itemId);
    },
    hideBar: () => commands.hideBar(),
    hudDone: () => commands.hudDone(),
    onBarShown: (listener) => deferUnlisten(events.barShown.listen(() => listener())),
    onBarHidden: (listener) => deferUnlisten(events.barHidden.listen(() => listener())),
    onHudMessage: (listener) =>
      deferUnlisten(events.hudMessage.listen((event) => listener(event.payload.message))),
    appIconUrl: (appId, size) =>
      `${iconBase}/app/${encodeURIComponent(appId)}?size=${size * density}`,
  };
}
