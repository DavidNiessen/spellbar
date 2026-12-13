import type { LookSource } from "../look";
import { deferUnlisten } from "./backend";
import { commands, events } from "./bindings.gen";

/**
 * The look of a window that has no backend of its own for it (chat, translator): theme files
 * and the appearance settings straight from the main process, so these windows follow the
 * theme, high contrast and reduced motion like the others (SET-9).
 */
export function createTauriLookSource(): LookSource {
  return {
    themeSource: (id) => commands.themesSource(id),
    onLookChanged: (listener) =>
      deferUnlisten(
        events.settingsChanged.listen((event) => listener(event.payload.settings.appearance)),
      ),
    onThemesChanged: (listener) => deferUnlisten(events.themesChanged.listen(() => listener())),
  };
}

/** Outside the app: the built-in themes only, and nothing ever changes. */
export const STATIC_LOOK_SOURCE: LookSource = {
  themeSource: async () => null,
  onLookChanged: () => () => {},
  onThemesChanged: () => () => {},
};
