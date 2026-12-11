import type {
  ActionOutcome,
  ActionSpec,
  GridSection,
  Item,
  ItemKind,
  View,
  ViewHandle,
} from "./types";

/**
 * Commands and views of the in-memory backend. They mirror the built-in commands of the app
 * (emoji picker, system commands, web search) closely enough to exercise every UI state.
 */

/** What a command does when run, given the argument values and confirmation. */
export type MockRun = (context: {
  arguments: string[];
  confirmed: boolean;
  openView(view: MockView): ViewHandle;
}) => ActionOutcome;

/** A view of the mock: renders for a query and runs actions on its rows. */
export interface MockView {
  title: string;
  render(query: string): View;
  perform(itemId: string, actionId: string): ActionOutcome;
  setDropdown?(value: string): void;
}

export interface MockCommand {
  item: Item;
  section: "commands" | "systemCommands";
  fallback?: boolean;
  run: MockRun;
}

const run: ActionSpec = { id: "run", title: "Run Command", shortcut: "Enter", style: "regular" };

function commandItem(
  id: string,
  title: string,
  options: Partial<Item> & { glyph?: string; kind?: ItemKind } = {},
): Item {
  const { glyph = "command", ...rest } = options;
  return {
    id,
    title,
    subtitle: null,
    icon: { type: "glyph", name: glyph },
    kind: "command",
    keywords: [],
    alias: null,
    accessories: [],
    actions: [run],
    arguments: [],
    ...rest,
  };
}

interface MockEmoji {
  glyph: string;
  name: string;
  keywords: string[];
  group: string;
}

const EMOJI: MockEmoji[] = [
  { glyph: "😀", name: "grinning face", keywords: ["happy", "smile"], group: "smileys" },
  { glyph: "😂", name: "face with tears of joy", keywords: ["laugh", "lol"], group: "smileys" },
  { glyph: "😍", name: "smiling face with heart-eyes", keywords: ["love"], group: "smileys" },
  { glyph: "🤔", name: "thinking face", keywords: ["hmm"], group: "smileys" },
  { glyph: "😎", name: "smiling face with sunglasses", keywords: ["cool"], group: "smileys" },
  { glyph: "😭", name: "loudly crying face", keywords: ["sad", "cry"], group: "smileys" },
  { glyph: "🥳", name: "partying face", keywords: ["party", "celebrate"], group: "smileys" },
  { glyph: "❤️", name: "red heart", keywords: ["love", "heart"], group: "smileys" },
  { glyph: "🔥", name: "fire", keywords: ["flame", "hot"], group: "travel" },
  { glyph: "👍", name: "thumbs up", keywords: ["yes", "ok", "+1"], group: "people" },
  { glyph: "👋", name: "waving hand", keywords: ["hello", "bye"], group: "people" },
  { glyph: "🙏", name: "folded hands", keywords: ["please", "thanks"], group: "people" },
  { glyph: "👀", name: "eyes", keywords: ["look", "see"], group: "people" },
  { glyph: "💪", name: "flexed biceps", keywords: ["strong"], group: "people" },
  { glyph: "🐶", name: "dog face", keywords: ["dog", "pet"], group: "animals" },
  { glyph: "🐱", name: "cat face", keywords: ["cat", "pet"], group: "animals" },
  { glyph: "🦊", name: "fox", keywords: ["animal"], group: "animals" },
  { glyph: "🌱", name: "seedling", keywords: ["plant", "grow"], group: "animals" },
  { glyph: "🍕", name: "pizza", keywords: ["food", "cheese"], group: "food" },
  { glyph: "☕", name: "hot beverage", keywords: ["coffee", "tea"], group: "food" },
  { glyph: "🍎", name: "red apple", keywords: ["fruit"], group: "food" },
  { glyph: "🚀", name: "rocket", keywords: ["launch", "space"], group: "travel" },
  {
    glyph: "🌍",
    name: "globe showing Europe-Africa",
    keywords: ["world", "earth"],
    group: "travel",
  },
  { glyph: "⭐", name: "star", keywords: ["favorite"], group: "travel" },
  { glyph: "🎉", name: "party popper", keywords: ["party", "tada"], group: "activities" },
  { glyph: "⚽", name: "soccer ball", keywords: ["football", "sport"], group: "activities" },
  { glyph: "💡", name: "light bulb", keywords: ["idea"], group: "objects" },
  { glyph: "📌", name: "pushpin", keywords: ["pin"], group: "objects" },
  { glyph: "✅", name: "check mark button", keywords: ["done", "yes"], group: "symbols" },
  { glyph: "→", name: "rightwards arrow", keywords: ["arrow", "right"], group: "textSymbols" },
  {
    glyph: "⌘",
    name: "place of interest sign",
    keywords: ["command", "cmd"],
    group: "textSymbols",
  },
];

const GROUPS: { value: string; title: string }[] = [
  { value: "smileys", title: "Smileys & Emotion" },
  { value: "people", title: "People & Body" },
  { value: "animals", title: "Animals & Nature" },
  { value: "food", title: "Food & Drink" },
  { value: "travel", title: "Travel & Places" },
  { value: "activities", title: "Activities" },
  { value: "objects", title: "Objects" },
  { value: "symbols", title: "Symbols" },
  { value: "textSymbols", title: "Text Symbols" },
];

function emojiActions(): ActionSpec[] {
  return [
    { id: "paste", title: "Paste Emoji", shortcut: "Enter", style: "regular" },
    { id: "copy", title: "Copy Emoji", shortcut: "mod+Enter", style: "regular" },
    { id: "copy-name", title: "Copy Name", shortcut: "mod+shift+c", style: "regular" },
  ];
}

/** The emoji picker: a grid that searches on its own, with a category dropdown. */
export function emojiView(): MockView {
  let category = "all";
  return {
    title: "Search Emoji & Symbols",
    setDropdown(value) {
      category = value;
    },
    render(query) {
      const needle = query.trim().toLowerCase();
      const visible = EMOJI.filter(
        (emoji) =>
          (category === "all" || emoji.group === category) &&
          (!needle ||
            emoji.glyph === needle ||
            emoji.name.includes(needle) ||
            emoji.keywords.some((keyword) => keyword.startsWith(needle))),
      );
      const tile = (emoji: MockEmoji) => ({
        id: emoji.glyph,
        content: { type: "text" as const, text: emoji.glyph },
        title: emoji.name,
        subtitle: null,
        keywords: [],
        actions: emojiActions(),
      });
      const sections: GridSection[] = needle
        ? [{ title: null, items: visible.map(tile) }]
        : GROUPS.map((group) => ({
            title: group.title,
            items: visible.filter((emoji) => emoji.group === group.value).map(tile),
          })).filter((section) => section.items.length > 0);
      return {
        type: "grid",
        search: {
          placeholder: "Search emoji and symbols…",
          filtering: false,
          dropdown: {
            tooltip: "Category",
            value: category,
            options: [{ value: "all", title: "All Categories" }, ...GROUPS],
          },
        },
        columns: 8,
        sections,
        empty: {
          title: "No Emoji Found",
          description: "Try another word, or paste an emoji to find its name.",
          icon: { type: "glyph", name: "smile" },
        },
        loading: false,
        selected: null,
      };
    },
    perform(itemId, actionId) {
      const emoji = EMOJI.find((e) => e.glyph === itemId);
      if (!emoji) throw { kind: "notFound", message: `No emoji ${itemId}` };
      if (actionId === "paste") return { type: "pasteText", text: emoji.glyph };
      if (actionId === "copy-name") return { type: "copyText", text: emoji.name };
      return { type: "copyText", text: emoji.glyph };
    },
  };
}

/** Built-in commands of the mock, in registration order. */
export function mockCommands(): MockCommand[] {
  return [
    {
      item: commandItem("glinto:emoji", "Search Emoji & Symbols", {
        glyph: "smile",
        keywords: ["emoji", "symbols", "emoticons"],
        actions: [{ id: "run", title: "Open Command", shortcut: "Enter", style: "regular" }],
      }),
      section: "commands",
      run: ({ openView }) => ({ type: "push", view: openView(emojiView()) }),
    },
    {
      item: commandItem("web:search", "Search the Web", {
        glyph: "globe",
        keywords: ["google", "internet"],
        arguments: [
          { name: "query", placeholder: "Query", kind: { type: "text" }, required: true },
        ],
      }),
      section: "commands",
      fallback: true,
      run: () => ({ type: "close" }),
    },
    {
      item: commandItem("system:lock-screen", "Lock Screen", {
        glyph: "lock",
        kind: "systemCommand",
      }),
      section: "systemCommands",
      run: () => ({ type: "close" }),
    },
    {
      item: commandItem("system:restart", "Restart", {
        glyph: "rotate-ccw",
        kind: "systemCommand",
        keywords: ["reboot"],
      }),
      section: "systemCommands",
      run: ({ confirmed }) =>
        confirmed
          ? { type: "close" }
          : {
              type: "confirm",
              confirmation: {
                title: "Restart your computer?",
                message: "Apps that are open may ask to save your work first.",
                confirmTitle: "Restart",
                destructive: true,
              },
            },
    },
    {
      item: commandItem("system:empty-trash", "Empty Trash", {
        glyph: "trash-2",
        kind: "systemCommand",
        keywords: ["recycle bin"],
      }),
      section: "systemCommands",
      run: ({ confirmed }) =>
        confirmed
          ? { type: "toast", style: "success", message: "Trash emptied" }
          : {
              type: "confirm",
              confirmation: {
                title: "Empty the Trash?",
                message: "The 12 items in the Trash will be deleted permanently.",
                confirmTitle: "Empty Trash",
                destructive: true,
              },
            },
    },
  ];
}
