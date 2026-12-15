import { deferUnlisten, type Unlisten } from "../ipc/backend";
import {
  type Attachment,
  type Chat,
  type ChatPreset,
  type ChatProvider,
  type ChatStream_Serialize,
  type ChatSummary,
  type ChatTarget_Serialize,
  type ChatView,
  type Choice,
  commands,
  events,
  type ToolCard,
} from "../ipc/bindings.gen";

export type { Attachment, Chat, ChatPreset, ChatProvider, ChatSummary, ChatView, ToolCard };
export type ToolChoice = Choice;
export type ChatStream = ChatStream_Serialize;
export type ChatTarget = ChatTarget_Serialize;
export type { ChatMessage, Role, ToolRun, ToolStatus } from "../ipc/bindings.gen";

/**
 * Everything the chat window asks of the main process (AI-3). Answers stream as `onStream`
 * events; a finished answer is in the conversation `get` returns.
 */
export interface ChatBackend {
  /** Conversations, newest first; with a query, those whose title or messages contain it. */
  list(query: string): Promise<ChatSummary[]>;
  get(id: number): Promise<ChatView>;
  /** Sends a message, in a new conversation for `null`, and starts the answer. */
  send(
    id: number | null,
    text: string,
    attachments: Attachment[],
    preset: string | null,
  ): Promise<Chat>;
  /** The presets a chat can answer with. */
  presets(): Promise<ChatPreset[]>;
  /** Makes a preset answer in a conversation from now on; `null` for the default. */
  setPreset(id: number, preset: string | null): Promise<void>;
  /** Answers the last question again, replacing the last answer. */
  regenerate(id: number): Promise<Chat>;
  /** Answers a tool card: run the call once, always for this tool, or not at all. */
  decideTool(id: number, call: string, choice: ToolChoice): Promise<void>;
  /** Stops the answer; what was written so far is kept. */
  stop(id: number): Promise<void>;
  rename(id: number, title: string): Promise<void>;
  /** Instructions for the model in this conversation; blank for the default ones. */
  setSystemPrompt(id: number, prompt: string): Promise<void>;
  remove(id: number): Promise<void>;
  /** The clipboard's text as an attachment; `null` without text. */
  clipboard(): Promise<Attachment | null>;
  copy(text: string): Promise<void>;
  /** What the window should show, once: after it opened and after `onShow`. */
  takeTarget(): Promise<ChatTarget>;
  /** The external provider the chat answers with (with `preset`); `null` on the device. */
  provider(preset: string | null): Promise<ChatProvider | null>;
  /** Why nothing can answer with `preset` (no provider, no model); `null` when something can. */
  unavailable(preset: string | null): Promise<string | null>;
  openUrl(url: string): Promise<void>;
  /** Opens Settings › AI, to download a model. */
  openSettings(): Promise<void>;
  onStream(listener: (stream: ChatStream) => void): Unlisten;
  onChatsChanged(listener: () => void): Unlisten;
  /** The app asks the open window to show what `takeTarget` answers. */
  onShow(listener: () => void): Unlisten;
  /** The presets or the providers changed, in Settings or in their files. */
  onAiChanged(listener: () => void): Unlisten;
}

/** The real backend: typed commands and events from the main process. */
export function createTauriChatBackend(): ChatBackend {
  return {
    list: (query) => commands.chatList(query),
    get: (id) => commands.chatGet(id),
    send: (id, text, attachments, preset) => commands.chatSend(id, text, attachments, preset),
    presets: () => commands.chatPresets(),
    setPreset: async (id, preset) => {
      await commands.chatSetPreset(id, preset);
    },
    regenerate: (id) => commands.chatRegenerate(id),
    decideTool: async (id, call, choice) => {
      await commands.chatToolDecide(id, call, choice);
    },
    stop: async (id) => {
      await commands.chatStop(id);
    },
    rename: async (id, title) => {
      await commands.chatRename(id, title);
    },
    setSystemPrompt: async (id, prompt) => {
      await commands.chatSetSystemPrompt(id, prompt);
    },
    remove: async (id) => {
      await commands.chatDelete(id);
    },
    clipboard: () => commands.chatClipboard(),
    copy: async (text) => {
      await commands.chatCopy(text);
    },
    takeTarget: () => commands.chatTakeTarget(),
    provider: (preset) => commands.chatProvider(preset),
    unavailable: (preset) => commands.chatUnavailable(preset),
    openUrl: async (url) => {
      await commands.openUrl(url);
    },
    openSettings: async () => {
      await commands.openSettings("ai");
    },
    onStream: (listener) =>
      deferUnlisten(events.chatStream.listen((event) => listener(event.payload))),
    onChatsChanged: (listener) => deferUnlisten(events.chatsChanged.listen(() => listener())),
    onShow: (listener) => deferUnlisten(events.showChat.listen(() => listener())),
    onAiChanged: (listener) => deferUnlisten(events.aiChanged.listen(() => listener())),
  };
}
