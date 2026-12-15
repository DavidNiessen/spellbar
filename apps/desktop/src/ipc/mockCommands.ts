import type {
  ActionOutcome,
  ActionSpec,
  FieldError,
  FormValues,
  GridSection,
  Icon,
  Item,
  ItemKind,
  ListItem,
  ListSection,
  View,
  ViewHandle,
} from "./types";

/**
 * Commands and views of the in-memory backend. They mirror the built-in commands of the app
 * (emoji picker, clipboard history, system commands, web search, a snippet form) closely
 * enough to exercise every UI state.
 */

/** What a command does when run, given the argument values and confirmation. */
export type MockRun = (context: {
  arguments: string[];
  confirmed: boolean;
  openView(view: MockView): ViewHandle;
}) => ActionOutcome;

/**
 * The scripts of the mock: a full-mode script whose output view grows with every `advance`,
 * and an inline script whose subtitle changes with it, like the real ones as they run.
 */
export interface MockScripts {
  /** Lines the running script printed so far. */
  output: string[];
  /** Whether the script is still running. */
  running: boolean;
  /** The inline script's first line of output. */
  inline: string;
}

/** A view of the mock: renders for a query and runs actions on its rows or its form. */
export interface MockView {
  title: string;
  render(query: string): View;
  /** Runs an action; `form` holds a form view's values, `null` for other views. */
  perform(itemId: string, actionId: string, form: FormValues | null): ActionOutcome;
  setDropdown?(value: string): void;
  /** The bar selected a row (`null`: none). */
  select?(itemId: string | null): void;
  /** The bar scrolled to the end of a paginated list or grid. */
  loadMore?(): void;
  /** The search text it opens with, as Search Files run as a fallback. */
  initialQuery?: string;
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
    hotkey: null,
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
        pagination: null,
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

interface MockClip {
  id: number;
  kind: "text" | "link" | "color" | "image";
  title: string;
  text: string;
  app: string;
  ago: string;
  pinned?: boolean;
}

const CLIPS: MockClip[] = [
  {
    id: 4,
    kind: "text",
    title: "Meeting notes: ship the clipboard history on Friday",
    text: "Meeting notes: ship the clipboard history on Friday\n- screenshots for David\n- docs",
    app: "Notes",
    ago: "Now",
  },
  {
    id: 3,
    kind: "link",
    title: "https://github.com/DavidNiessen/spellbar",
    text: "https://github.com/DavidNiessen/spellbar",
    app: "Browser",
    ago: "5m",
  },
  { id: 2, kind: "color", title: "#7c5cff", text: "#7c5cff", app: "Design", ago: "1h" },
  { id: 1, kind: "image", title: "Image (1280×720)", text: "", app: "Screenshots", ago: "2d" },
  {
    id: 5,
    kind: "text",
    title: "cargo test -p spellbar-builtins",
    text: "cargo test -p spellbar-builtins",
    app: "Terminal",
    ago: "3d",
    pinned: true,
  },
];

const CLIP_GLYPHS: Record<MockClip["kind"], string> = {
  text: "text-lines",
  link: "link",
  color: "palette",
  image: "image",
};

function clipRow(clip: MockClip): ListItem {
  const icon: Icon =
    clip.kind === "color"
      ? { type: "color", color: clip.text }
      : { type: "glyph", name: CLIP_GLYPHS[clip.kind] };
  const markdown =
    clip.kind === "image"
      ? `![${clip.title}](media:clipboard/${clip.id})`
      : clip.kind === "color"
        ? `![${clip.text}](media:color/${clip.text.slice(1)})\n\n\`${clip.text}\``
        : clip.kind === "link"
          ? `[${clip.text}](${clip.text})`
          : `\`\`\`text\n${clip.text}\n\`\`\``;
  return {
    id: `clip-${clip.id}`,
    title: clip.title,
    subtitle: null,
    icon,
    keywords: [],
    accessories: [{ type: "text", text: clip.ago }],
    actions: [
      { id: "paste", title: "Paste to Active App", shortcut: "Enter", style: "regular" },
      { id: "copy", title: "Copy to Clipboard", shortcut: "mod+Enter", style: "regular" },
      clip.pinned
        ? { id: "unpin", title: "Unpin Clip", shortcut: "mod+shift+p", style: "regular" }
        : { id: "pin", title: "Pin Clip", shortcut: "mod+shift+p", style: "regular" },
      { id: "delete", title: "Delete Clip", shortcut: "ctrl+x", style: "destructive" },
    ],
    detail: {
      markdown,
      metadata: [
        { type: "label", title: "Application", text: clip.app },
        {
          type: "label",
          title: "Content Type",
          text: clip.kind.charAt(0).toUpperCase() + clip.kind.slice(1),
        },
        { type: "label", title: "Times Copied", text: "1" },
      ],
    },
    matchRanges: [],
  };
}

/** Clipboard history: a list with a preview, a type dropdown, and pinned clips on top. */
export function clipboardView(): MockView {
  let filter = "all";
  let lastQuery = "";
  let clips = CLIPS.map((clip) => ({ ...clip }));
  const view: MockView = {
    title: "Clipboard History",
    render(query) {
      lastQuery = query;
      const words = query.toLowerCase().split(/\s+/).filter(Boolean);
      const shown = clips.filter(
        (clip) =>
          (filter === "all" || clip.kind === filter.replace(/s$/, "")) &&
          words.every((word) =>
            `${clip.title}\n${clip.text}\n${clip.app}`.toLowerCase().includes(word),
          ),
      );
      const sections: ListSection[] = [
        { title: "Pinned", items: shown.filter((clip) => clip.pinned).map(clipRow) },
        { title: "Recent", items: shown.filter((clip) => !clip.pinned).map(clipRow) },
      ].filter((section) => section.items.length > 0);
      return {
        type: "list",
        search: {
          placeholder: "Search clipboard history…",
          filtering: false,
          dropdown: {
            tooltip: "Type",
            value: filter,
            options: [
              { value: "all", title: "All Types" },
              { value: "texts", title: "Text" },
              { value: "links", title: "Links" },
              { value: "colors", title: "Colors" },
              { value: "images", title: "Images" },
            ],
          },
        },
        sections,
        empty: {
          title: "No Clipboard History",
          description: "Copy something and it shows up here.",
          icon: { type: "glyph", name: "clipboard" },
        },
        showDetail: true,
        loading: false,
        selected: null,
        pagination: null,
      };
    },
    perform(itemId, actionId) {
      const clip = clips.find((c) => `clip-${c.id}` === itemId);
      if (!clip) throw { kind: "notFound", message: `No clip ${itemId}` };
      if (actionId === "pin" || actionId === "unpin") {
        clip.pinned = actionId === "pin";
        return { type: "update", view: view.render(lastQuery) };
      }
      if (actionId === "delete") {
        clips = clips.filter((c) => c !== clip);
        return { type: "update", view: view.render(lastQuery) };
      }
      if (actionId === "paste") return { type: "pasteText", text: clip.text };
      return { type: "copyText", text: clip.text };
    },
    setDropdown(value) {
      filter = value;
    },
  };
  return view;
}

/** Snippets that already exist, so the form has something to clash with. */
const SNIPPETS = [{ name: "Signature", keyword: "sig" }];

/**
 * "Create Snippet": a form with every kind of field. It rejects keywords with spaces and
 * names or keywords that are taken, with a message under the field and one for the form.
 */
export function snippetFormView(): MockView {
  return {
    title: "Create Snippet",
    render: () => ({
      type: "form",
      description: "Save text you type often and paste it with a keyword.",
      fields: [
        {
          type: "textField",
          id: "name",
          title: "Name",
          placeholder: "Meeting Link",
          info: null,
          defaultValue: "",
          required: true,
        },
        {
          type: "textArea",
          id: "text",
          title: "Snippet",
          placeholder: "Join the call at https://meet.example.com/team",
          info: "Use {clipboard}, {date} or {cursor} to fill in text when the snippet is pasted.",
          defaultValue: "",
          required: true,
          monospace: true,
        },
        {
          type: "textField",
          id: "keyword",
          title: "Keyword",
          placeholder: ";meet",
          info: "Typing the keyword in any app replaces it with the snippet.",
          defaultValue: "",
          required: false,
        },
        {
          type: "dropdown",
          id: "collection",
          title: "Collection",
          placeholder: null,
          info: null,
          defaultValue: null,
          required: false,
          sections: [
            { title: null, options: [{ value: "general", title: "General" }] },
            {
              title: "Work",
              options: [
                { value: "support", title: "Support Replies" },
                { value: "reviews", title: "Code Reviews" },
              ],
            },
          ],
        },
        { type: "separator" },
        {
          type: "checkbox",
          id: "expand",
          title: "Expansion",
          label: "Expand the keyword while typing",
          info: null,
          defaultValue: true,
        },
        { type: "description", title: null, text: "Snippets are stored on this device only." },
      ],
      actions: [
        { id: "create", title: "Create Snippet", shortcut: "mod+Enter", style: "regular" },
        { id: "copy", title: "Copy Snippet Text", shortcut: "mod+shift+c", style: "regular" },
      ],
      loading: false,
    }),
    perform(_itemId, actionId, form) {
      const text = (id: string) => {
        const value = form?.[id];
        return typeof value === "string" ? value : "";
      };
      if (actionId === "copy") return { type: "copyText", text: text("text") };
      const fields: FieldError[] = [];
      let message: string | null = null;
      const name = text("name").trim();
      const keyword = text("keyword");
      const taken = SNIPPETS.find((snippet) => snippet.name.toLowerCase() === name.toLowerCase());
      if (taken) {
        message = `A snippet named “${taken.name}” already exists`;
        fields.push({ field: "name", message: "Choose another name" });
      }
      if (/\s/.test(keyword)) {
        fields.push({ field: "keyword", message: "Keywords can't contain spaces" });
      } else {
        const clash = SNIPPETS.find((snippet) => snippet.keyword === keyword);
        if (clash)
          fields.push({ field: "keyword", message: `“${keyword}” is used by ${clash.name}` });
      }
      if (message || fields.length) return { type: "invalid", errors: { message, fields } };
      return { type: "hud", message: "Snippet Created" };
    },
  };
}

/** The output view of the mock's full-mode script. */
function scriptOutputView(scripts: MockScripts): MockView {
  return {
    title: "Build Project",
    render: (): View => ({
      type: "detail",
      markdown: scripts.output.length
        ? `\`\`\`text\n${scripts.output.join("\n")}\n\`\`\``
        : "_Waiting for output…_",
      metadata: [
        { type: "label", title: "Status", text: scripts.running ? "Running" : "Finished" },
        { type: "label", title: "Script", text: "build.sh" },
      ],
      actions: [
        { id: "copy", title: "Copy Output", shortcut: "Enter", style: "regular" },
        scripts.running
          ? { id: "stop", title: "Stop Script", shortcut: "mod+.", style: "regular" }
          : { id: "run-again", title: "Run Again", shortcut: "mod+r", style: "regular" },
      ],
      loading: scripts.running,
    }),
    perform: (_itemId, actionId) => {
      if (actionId === "copy") return { type: "copyText", text: scripts.output.join("\n") };
      if (actionId === "stop") scripts.running = false;
      if (actionId === "run-again") {
        scripts.output = [];
        scripts.running = true;
      }
      return { type: "keepOpen" };
    },
  };
}

/** Quick AI's answer to `question`, as the on-device model would stream it. */
function quickAiView(question: string): MockView {
  return {
    title: question,
    render: (): View => ({
      type: "detail",
      markdown: `**${question}**\n\nOn-device models answer here, in Markdown, without anything leaving this computer.`,
      metadata: [
        { type: "label", title: "Model", text: "Qwen3.5 2B (Q4_K_M)" },
        { type: "label", title: "Speed", text: "42 tokens/s" },
      ],
      actions: [
        { id: "chat", title: "Continue in Chat", shortcut: "mod+j", style: "regular" },
        { id: "copy", title: "Copy Answer", shortcut: "mod+Enter", style: "regular" },
        { id: "regenerate", title: "Regenerate", shortcut: "mod+r", style: "regular" },
      ],
      loading: false,
    }),
    perform: (_itemId, actionId) => {
      if (actionId === "copy") return { type: "copyText", text: question };
      if (actionId === "chat") return { type: "close" };
      return { type: "keepOpen" };
    },
  };
}

/** Built-in commands of the mock, in registration order. */
export function mockCommands(scripts?: MockScripts): MockCommand[] {
  const scriptCommands: MockCommand[] = scripts
    ? [
        {
          item: commandItem("scripts:/home/me/scripts/build.sh", "Build Project", {
            glyph: "script",
            subtitle: "Developer Tools",
            keywords: ["script"],
            actions: [{ id: "run", title: "Run Script", shortcut: "Enter", style: "regular" }],
          }),
          section: "commands",
          run: ({ openView }) => {
            scripts.output = [];
            scripts.running = true;
            return { type: "push", view: openView(scriptOutputView(scripts)) };
          },
        },
        {
          item: commandItem("scripts:/home/me/scripts/weather.sh", "Weather", {
            icon: { type: "emoji", emoji: "🌤️" },
            subtitle: scripts.inline,
            keywords: ["script"],
            actions: [{ id: "run", title: "Run Script", shortcut: "Enter", style: "regular" }],
          }),
          section: "commands",
          run: () => ({ type: "keepOpen" }),
        },
      ]
    : [];
  return [
    ...scriptCommands,
    {
      item: commandItem("ai:ask", "Ask AI", {
        glyph: "sparkles",
        subtitle: "AI · or press Tab on any search",
        keywords: ["ai", "question", "assistant"],
        actions: [{ id: "open", title: "Ask", shortcut: "Enter", style: "regular" }],
        arguments: [
          { name: "question", placeholder: "Question", kind: { type: "text" }, required: true },
        ],
      }),
      section: "commands",
      run: ({ arguments: [question], openView }) => ({
        type: "push",
        view: openView(quickAiView(question ?? "")),
      }),
    },
    {
      item: commandItem("spellbar:emoji", "Search Emoji & Symbols", {
        glyph: "smile",
        keywords: ["emoji", "symbols", "emoticons"],
        actions: [{ id: "run", title: "Open Command", shortcut: "Enter", style: "regular" }],
      }),
      section: "commands",
      run: ({ openView }) => ({ type: "push", view: openView(emojiView()) }),
    },
    {
      item: commandItem("clipboard:history", "Clipboard History", {
        glyph: "clipboard",
        keywords: ["clipboard", "copy", "paste", "history"],
        actions: [{ id: "run", title: "Open Command", shortcut: "Enter", style: "regular" }],
      }),
      section: "commands",
      run: ({ openView }) => ({ type: "push", view: openView(clipboardView()) }),
    },
    {
      item: commandItem("snippets:create", "Create Snippet", {
        glyph: "text",
        keywords: ["snippet", "text", "expand"],
        actions: [{ id: "run", title: "Open Command", shortcut: "Enter", style: "regular" }],
      }),
      section: "commands",
      run: ({ openView }) => ({ type: "push", view: openView(snippetFormView()) }),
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
      item: commandItem("system:set-volume", "Set Volume", {
        glyph: "volume",
        kind: "systemCommand",
        keywords: ["sound", "audio", "level"],
        arguments: [
          { name: "level", placeholder: "Percent", kind: { type: "text" }, required: true },
        ],
      }),
      section: "systemCommands",
      run: ({ arguments: [level] }) => {
        const percent = Number((level ?? "").replace("%", "").trim());
        return Number.isInteger(percent) && percent >= 0 && percent <= 100
          ? { type: "hud", message: `Volume ${percent}%` }
          : { type: "toast", style: "failure", message: "Enter a volume from 0 to 100" };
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
