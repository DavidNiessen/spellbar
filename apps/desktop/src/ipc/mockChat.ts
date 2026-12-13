import type {
  Attachment,
  Chat,
  ChatBackend,
  ChatMessage,
  ChatStream,
  ChatTarget,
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
  /** Answers every question with this; by default a short Markdown answer. */
  answer?: (question: string) => string;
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
    messages: [
      {
        id: 3,
        role: "user",
        content: "Write a regex that matches ISO dates like 2026-12-13",
        attachments: [],
        created: Date.UTC(2026, 11, 13, 9, 30),
      },
      {
        id: 4,
        role: "assistant",
        content:
          "Use this pattern:\n\n```regex\n^\\d{4}-(0[1-9]|1[0-2])-(0[1-9]|[12]\\d|3[01])$\n```\n\nIt checks the month and day ranges, but not whether February has a 30th.",
        attachments: [],
        created: Date.UTC(2026, 11, 13, 9, 30, 4),
      },
    ],
  },
  {
    id: 1,
    title: "Polish the release notes",
    systemPrompt: "You are a careful technical editor.",
    messages: [
      {
        id: 1,
        role: "user",
        content: "Make this read better",
        attachments: [{ title: "Selected text", text: "we fixed alot of bugs and its faster now" }],
        created: Date.UTC(2026, 11, 12, 16, 2),
      },
      {
        id: 2,
        role: "assistant",
        content: "We fixed a lot of bugs, and it's faster now.",
        attachments: [],
        created: Date.UTC(2026, 11, 12, 16, 2, 3),
      },
    ],
  },
];

/** An in-memory chat backend for the browser preview and tests. */
export function createMockChatBackend(options: MockChatOptions = {}): ChatBackend {
  const latency = options.latencyMs ?? 0;
  const wordMs = options.wordMs ?? 0;
  const answer = options.answer ?? defaultAnswer;
  let chats: Chat[] = structuredClone(options.chats ?? []);
  let target: ChatTarget | null = options.target ?? null;
  let nextId = 100;
  const streamListeners = new Set<(stream: ChatStream) => void>();
  const changeListeners = new Set<() => void>();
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
    created: Date.now(),
  });

  const startAnswer = (chat: Chat) => {
    const question = chat.messages[chat.messages.length - 1]?.content ?? "";
    const words = answer(question).split(/(?<= )/);
    let text = "";
    let index = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const finish = () => {
      answering.delete(chat.id);
      if (text.trim()) chat.messages.push(message("assistant", text.trim()));
      emit({ conversation: chat.id, text, done: true, error: null });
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
        emit({ conversation: chat.id, text, done: false, error: null });
        timer = setTimeout(step, wordMs);
      }
    };
    answering.set(chat.id, () => {
      clearTimeout(timer);
      finish();
    });
    emit({ conversation: chat.id, text: "", done: false, error: null });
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
    get: async (id) => wait({ chat: structuredClone(find(id)), answering: answering.has(id) }),
    send: async (id, text, attachments) => {
      let chat: Chat;
      if (id === null) {
        chat = {
          id: nextId++,
          title: (text.trim() || attachments[0]?.text || "New Chat").slice(0, 60),
          systemPrompt: "",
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
      if (chat.messages[chat.messages.length - 1]?.role === "assistant") chat.messages.pop();
      const copy = structuredClone(chat);
      setTimeout(() => startAnswer(chat), latency);
      return wait(copy);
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
    onStream: (listener) => {
      streamListeners.add(listener);
      return () => streamListeners.delete(listener);
    },
    onChatsChanged: (listener) => {
      changeListeners.add(listener);
      return () => changeListeners.delete(listener);
    },
    onShow: () => () => {},
  };
}
