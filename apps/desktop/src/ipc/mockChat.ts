import type {
  Attachment,
  Chat,
  ChatBackend,
  ChatMessage,
  ChatPreset,
  ChatProvider,
  ChatStream,
  ChatTarget,
  ToolCard,
  ToolChoice,
} from "../chat/backend";

export interface MockChatOptions {
  /** Delay of every call, in milliseconds. */
  latencyMs?: number;
  /** Delay between streamed words; 0 sends the whole answer at once. */
  wordMs?: number;
  /** Conversations to start with. */
  chats?: Chat[];
  /** What the window shows first. */
  target?: ChatTarget;
  /** The clipboard's text. */
  clipboard?: string | null;
  /** The external provider the chat answers with. */
  provider?: ChatProvider | null;
  /** Why nothing can answer, before anything is typed (no model installed). */
  unavailable?: string | null;
  /** The presets a chat can answer with. */
  presets?: ChatPreset[];
  /** Answers every question with this; by default a short Markdown answer. */
  answer?: (question: string) => string;
  /**
   * A tool the model calls before answering `question`, or `null`. By default questions
   * about files call Search Files, which asks first.
   */
  tool?: (question: string) => MockToolCall | null;
}

/** A tool call the mock model makes. */
export interface MockToolCall {
  name: string;
  title: string;
  source: string;
  arguments: Record<string, unknown>;
  capabilities: string[];
  result: string;
  /** Show a card and wait for the answer; otherwise it runs at once. */
  ask: boolean;
}

function defaultTool(question: string): MockToolCall | null {
  if (!/\bfiles?\b/i.test(question)) return null;
  return {
    name: "search_files",
    title: "Search Files",
    source: "Spellbar",
    arguments: { query: "budget", kind: "document" },
    capabilities: ["Search the file index"],
    result: "~/Documents/Budget 2027.xlsx\n~/Documents/budget-notes.md",
    ask: true,
  };
}

function defaultAnswer(question: string): string {
  return `Here is what I know about **${question.slice(0, 40)}**:\n\n- It runs on this computer\n- Nothing leaves it\n\n\`\`\`ts\nconst onDevice = true;\n\`\`\``;
}

/** Sample conversations for the browser preview. */
export const SAMPLE_CHATS: Chat[] = [
  {
    id: 2,
    title: "Regex for ISO dates",
    systemPrompt: "",
    preset: null,
    messages: [
      {
        id: 3,
        role: "user",
        content: "Write a regex that matches ISO dates like 2026-12-13",
        attachments: [],
        toolCalls: [],
        tool: null,
        created: Date.UTC(2026, 11, 13, 9, 30),
      },
      {
        id: 4,
        role: "assistant",
        content:
          "Use this pattern:\n\n```regex\n^\\d{4}-(0[1-9]|1[0-2])-(0[1-9]|[12]\\d|3[01])$\n```\n\nIt checks the month and day ranges, but not whether February has a 30th.",
        attachments: [],
        toolCalls: [],
        tool: null,
        created: Date.UTC(2026, 11, 13, 9, 30, 4),
      },
    ],
  },
  {
    id: 1,
    title: "Polish the release notes",
    systemPrompt: "You are a careful technical editor.",
    preset: null,
    messages: [
      {
        id: 1,
        role: "user",
        content: "Make this read better",
        attachments: [{ title: "Selected text", text: "we fixed alot of bugs and its faster now" }],
        toolCalls: [],
        tool: null,
        created: Date.UTC(2026, 11, 12, 16, 2),
      },
      {
        id: 2,
        role: "assistant",
        content: "We fixed a lot of bugs, and it's faster now.",
        attachments: [],
        toolCalls: [],
        tool: null,
        created: Date.UTC(2026, 11, 12, 16, 2, 3),
      },
    ],
  },
];

/** An in-memory chat backend for the browser preview and tests. */
export function createMockChatBackend(options: MockChatOptions = {}): ChatBackend & {
  /** Simulates a change of the presets, such as a hand edit of `ai-presets.json`. */
  changePresets(presets: ChatPreset[]): void;
} {
  const latency = options.latencyMs ?? 0;
  const wordMs = options.wordMs ?? 0;
  const answer = options.answer ?? defaultAnswer;
  let chats: Chat[] = structuredClone(options.chats ?? []);
  let target: ChatTarget | null = options.target ?? null;
  let nextId = 100;
  const streamListeners = new Set<(stream: ChatStream) => void>();
  const changeListeners = new Set<() => void>();
  const aiListeners = new Set<() => void>();
  let presets: ChatPreset[] = structuredClone(options.presets ?? []);
  const answering = new Map<number, () => void>();

  const wait = <T>(value: T): Promise<T> =>
    new Promise((resolve) => setTimeout(() => resolve(value), latency));
  const find = (id: number) => {
    const chat = chats.find((candidate) => candidate.id === id);
    if (!chat) throw { kind: "notFound", message: `No conversation ${id}` };
    return chat;
  };
  const emit = (stream: ChatStream) => {
    for (const listener of streamListeners) listener(stream);
  };
  const changed = () => {
    for (const listener of changeListeners) listener();
  };
  const message = (role: ChatMessage["role"], content: string, attachments: Attachment[] = []) => ({
    id: nextId++,
    role,
    content,
    attachments,
    toolCalls: [],
    tool: null,
    created: Date.now(),
  });
  const pendingCards = new Map<string, (choice: ToolChoice) => void>();
  const waitingCards = new Map<number, ToolCard>();
  const toolFor = options.tool ?? defaultTool;

  const stream = (conversation: number, more: Partial<ChatStream> = {}): ChatStream => ({
    conversation,
    text: "",
    done: false,
    error: null,
    saved: false,
    card: null,
    running: null,
    ...more,
  });

  const startAnswer = (chat: Chat) => {
    const question = chat.messages[chat.messages.length - 1]?.content ?? "";
    const tool = toolFor(question);
    if (!tool) {
      streamAnswer(chat, question);
      return;
    }
    const callId = `call_${nextId}`;
    const args = JSON.stringify(tool.arguments);
    const conclude = (choice: ToolChoice) => {
      pendingCards.delete(callId);
      waitingCards.delete(chat.id);
      const allowed = choice !== "deny";
      chat.messages.push({
        ...message("assistant", ""),
        toolCalls: [{ id: callId, name: tool.name, arguments: args }],
      });
      chat.messages.push({
        ...message("tool", allowed ? tool.result : "Error: The user denied this call."),
        tool: {
          callId,
          name: tool.name,
          title: tool.title,
          source: tool.source,
          arguments: args,
          status: allowed ? "done" : "denied",
        },
      });
      emit(stream(chat.id, { saved: true }));
      streamAnswer(chat, question);
    };
    answering.set(chat.id, () => conclude("deny"));
    if (!tool.ask) {
      setTimeout(() => conclude("allow"), wordMs);
      return;
    }
    pendingCards.set(callId, conclude);
    const card: ToolCard = {
      callId,
      key: `spellbar:${tool.name}`,
      name: tool.name,
      title: tool.title,
      source: tool.source,
      arguments: JSON.stringify(tool.arguments, null, 2),
      capabilities: tool.capabilities,
    };
    waitingCards.set(chat.id, card);
    emit(stream(chat.id, { card }));
  };

  const streamAnswer = (chat: Chat, question: string) => {
    const words = answer(question).split(/(?<= )/);
    let text = "";
    let index = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const finish = () => {
      answering.delete(chat.id);
      if (text.trim()) chat.messages.push(message("assistant", text.trim()));
      emit(stream(chat.id, { text, done: true, saved: true }));
      changed();
    };
    const step = () => {
      if (wordMs === 0) {
        text = words.join("");
        finish();
        return;
      }
      text += words[index++] ?? "";
      if (index >= words.length) finish();
      else {
        emit(stream(chat.id, { text }));
        timer = setTimeout(step, wordMs);
      }
    };
    answering.set(chat.id, () => {
      clearTimeout(timer);
      finish();
    });
    emit(stream(chat.id));
    timer = setTimeout(step, wordMs);
  };

  return {
    list: async (query) => {
      const needle = query.trim().toLowerCase();
      const found = chats
        .filter(
          (chat) =>
            !needle ||
            chat.title.toLowerCase().includes(needle) ||
            chat.messages.some((entry) => entry.content.toLowerCase().includes(needle)),
        )
        .map((chat) => ({
          id: chat.id,
          title: chat.title,
          preview: chat.messages[chat.messages.length - 1]?.content.slice(0, 80) ?? "",
          updated: chat.messages[chat.messages.length - 1]?.created ?? 0,
        }))
        .sort((a, b) => b.updated - a.updated);
      return wait(found);
    },
    get: async (id) =>
      wait({
        chat: structuredClone(find(id)),
        answering: answering.has(id),
        card: waitingCards.get(id) ?? null,
      }),
    send: async (id, text, attachments, preset) => {
      let chat: Chat;
      if (id === null) {
        chat = {
          id: nextId++,
          title: (text.trim() || attachments[0]?.text || "New Chat").slice(0, 60),
          systemPrompt: "",
          preset,
          messages: [],
        };
        chats.push(chat);
      } else {
        chat = find(id);
        if (answering.has(id)) throw { kind: "invalidArgument", message: "Wait for the answer" };
      }
      chat.messages.push(message("user", text.trim(), attachments));
      changed();
      const copy = structuredClone(chat);
      setTimeout(() => startAnswer(chat), latency);
      return wait(copy);
    },
    regenerate: async (id) => {
      const chat = find(id);
      while (chat.messages.length && chat.messages[chat.messages.length - 1]?.role !== "user") {
        chat.messages.pop();
      }
      const copy = structuredClone(chat);
      setTimeout(() => startAnswer(chat), latency);
      return wait(copy);
    },
    decideTool: async (_id, call, choice) => {
      const pending = pendingCards.get(call);
      if (!pending) throw { kind: "notFound", message: "This call is no longer waiting" };
      pending(choice);
      return wait(undefined);
    },
    stop: async (id) => {
      answering.get(id)?.();
      return wait(undefined);
    },
    rename: async (id, title) => {
      find(id).title = title;
      changed();
      return wait(undefined);
    },
    setSystemPrompt: async (id, prompt) => {
      find(id).systemPrompt = prompt;
      return wait(undefined);
    },
    remove: async (id) => {
      chats = chats.filter((chat) => chat.id !== id);
      changed();
      return wait(undefined);
    },
    clipboard: async () =>
      wait(options.clipboard ? { title: "Clipboard", text: options.clipboard } : null),
    copy: async () => wait(undefined),
    takeTarget: async () => {
      const taken = target ?? { conversation: null, attachment: null };
      target = null;
      return wait(taken);
    },
    openUrl: async (url) => {
      window.open(url, "_blank", "noopener");
    },
    openSettings: async () => wait(undefined),
    provider: async () => wait(options.provider ?? null),
    unavailable: async () => wait(options.unavailable ?? null),
    presets: async () => wait(structuredClone(presets)),
    setPreset: async (id, preset) => {
      find(id).preset = preset;
      changed();
      return wait(undefined);
    },
    onStream: (listener) => {
      streamListeners.add(listener);
      return () => streamListeners.delete(listener);
    },
    onChatsChanged: (listener) => {
      changeListeners.add(listener);
      return () => changeListeners.delete(listener);
    },
    onShow: () => () => {},
    onAiChanged: (listener) => {
      aiListeners.add(listener);
      return () => aiListeners.delete(listener);
    },
    changePresets: (next) => {
      presets = structuredClone(next);
      for (const listener of aiListeners) listener();
    },
  };
}
