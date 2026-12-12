import type { MockView } from "./mockCommands";
import type { ActionOutcome, ActionSpec, FormValues, Item } from "./types";

/**
 * Favorites, aliases and hotkeys of the in-memory backend, with the actions the engine adds
 * to every item and the two forms behind them, close enough to the main process to exercise
 * the UI.
 */
export interface MockCustomizations {
  favorites: string[];
  aliases: Map<string, string>;
  hotkeys: Map<string, string>;
}

/** The bar's own hotkey in the mock. */
const BAR_HOTKEY = "Alt+Space";

function action(id: string, title: string, shortcut: string | null = null): ActionSpec {
  return { id: `user.${id}`, title, shortcut, style: "regular" };
}

/** The item as root search shows it: with the user's alias, hotkey and actions. */
export function customized(item: Item, settings: MockCustomizations): Item {
  if (item.kind === "answer") return item;
  const actions = [...item.actions];
  const position = settings.favorites.indexOf(item.id);
  if (position === -1) actions.push(action("add-favorite", "Add to Favorites", "mod+shift+a"));
  else {
    actions.push(action("remove-favorite", "Remove from Favorites", "mod+shift+a"));
    if (position > 0)
      actions.push(action("move-favorite-up", "Move Up in Favorites", "mod+alt+arrowup"));
    if (position < settings.favorites.length - 1)
      actions.push(action("move-favorite-down", "Move Down in Favorites", "mod+alt+arrowdown"));
  }
  const alias = settings.aliases.get(item.id) ?? null;
  if (alias)
    actions.push(action("set-alias", "Edit Alias…"), action("remove-alias", "Remove Alias"));
  else actions.push(action("set-alias", "Set Alias…"));
  const hotkey = settings.hotkeys.get(item.id) ?? null;
  if (hotkey)
    actions.push(action("set-hotkey", "Change Hotkey…"), action("remove-hotkey", "Remove Hotkey"));
  else actions.push(action("set-hotkey", "Set Hotkey…"));
  return { ...item, alias: alias ?? item.alias, hotkey, actions };
}

export interface CustomizeContext {
  settings: MockCustomizations;
  /** The title of an item, for messages that name it. */
  titleOf(id: string): string;
  /** Root search results changed. */
  changed(): void;
  /** Opens a view, answering with the push outcome. */
  push(view: MockView): ActionOutcome;
}

/** Runs a `user.` action; `null` for any other action. */
export function customizeAction(
  actionId: string,
  item: Item,
  context: CustomizeContext,
): ActionOutcome | null {
  const { settings, changed } = context;
  const toast = (message: string): ActionOutcome => {
    changed();
    return { type: "toast", style: "success", message };
  };
  const favorites = settings.favorites;
  const index = favorites.indexOf(item.id);
  switch (actionId) {
    case "user.add-favorite":
      if (index === -1) favorites.push(item.id);
      return toast("Added to Favorites");
    case "user.remove-favorite":
      if (index !== -1) favorites.splice(index, 1);
      return toast("Removed from Favorites");
    case "user.move-favorite-up":
    case "user.move-favorite-down": {
      const to = index + (actionId === "user.move-favorite-up" ? -1 : 1);
      if (index !== -1 && to >= 0 && to < favorites.length) {
        favorites.splice(index, 1);
        favorites.splice(to, 0, item.id);
      }
      changed();
      return { type: "keepOpen" };
    }
    case "user.remove-alias":
      settings.aliases.delete(item.id);
      return toast("Alias Removed");
    case "user.remove-hotkey":
      settings.hotkeys.delete(item.id);
      return toast("Hotkey Removed");
    case "user.set-alias":
      return context.push(aliasForm(item, context));
    case "user.set-hotkey":
      return context.push(hotkeyForm(item, context));
    default:
      return null;
  }
}

function invalid(field: string, message: string): ActionOutcome {
  return { type: "invalid", errors: { message: null, fields: [{ field, message }] } };
}

function aliasForm(item: Item, { settings, titleOf }: CustomizeContext): MockView {
  const current = settings.aliases.get(item.id) ?? "";
  return {
    title: current ? "Edit Alias" : "Set Alias",
    render: () => ({
      type: "form",
      description: `An alias for ${item.title}.`,
      fields: [
        {
          type: "textField",
          id: "alias",
          title: "Alias",
          placeholder: "A short word, such as ff",
          info: `Typing the alias in the bar puts ${item.title} first.`,
          defaultValue: current,
          required: true,
        },
      ],
      actions: [{ id: "save", title: "Save Alias", shortcut: "mod+Enter", style: "regular" }],
      loading: false,
    }),
    perform(_itemId: string, _actionId: string, form: FormValues | null) {
      const alias = String(form?.alias ?? "").trim();
      if (!alias) return invalid("alias", "Enter an alias");
      if (/\s/.test(alias)) return invalid("alias", "An alias can't contain spaces");
      for (const [owner, other] of settings.aliases) {
        if (owner !== item.id && other.toLowerCase() === alias.toLowerCase())
          return invalid("alias", `“${alias}” is already the alias of ${titleOf(owner)}`);
      }
      settings.aliases.set(item.id, alias);
      return { type: "pop" };
    },
  };
}

function hotkeyForm(item: Item, { settings, titleOf }: CustomizeContext): MockView {
  const current = settings.hotkeys.get(item.id) ?? "";
  return {
    title: current ? "Change Hotkey" : "Set Hotkey",
    render: () => ({
      type: "form",
      description: `A global hotkey for ${item.title}.`,
      fields: [
        {
          type: "hotkeyField",
          id: "hotkey",
          title: "Hotkey",
          placeholder: "Press a key combination",
          info: "Works in every app. Backspace clears it.",
          defaultValue: current,
          required: true,
        },
      ],
      actions: [{ id: "save", title: "Save Hotkey", shortcut: "mod+Enter", style: "regular" }],
      loading: false,
    }),
    perform(_itemId: string, _actionId: string, form: FormValues | null) {
      const hotkey = String(form?.hotkey ?? "");
      const modifiers = hotkey.split("+").slice(0, -1);
      const commandModifier = modifiers.some((modifier) => modifier !== "Shift");
      if (!commandModifier && !/(^|\+)F\d+$/.test(hotkey))
        return invalid("hotkey", "Add Ctrl, Alt or Super, or the hotkey would fire while typing");
      if (hotkey === BAR_HOTKEY) return invalid("hotkey", `${hotkey} opens Spellbar`);
      for (const [owner, other] of settings.hotkeys) {
        if (owner !== item.id && other === hotkey)
          return invalid("hotkey", `${hotkey} already runs ${titleOf(owner)}`);
      }
      settings.hotkeys.set(item.id, hotkey);
      return { type: "pop" };
    },
  };
}
