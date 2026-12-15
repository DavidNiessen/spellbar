import {
  createStreamAnnouncer,
  Glyph,
  Kbd,
  matchesShortcut,
  type Platform,
  parseShortcut,
  shortcutKeys,
} from "@spellbar/ui";
import { ChevronDown, Search } from "lucide-react";
import {
  type KeyboardEvent as ReactKeyboardEvent,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { Markdown } from "../bar/views/Markdown";
import { errorMessage } from "../ipc/backend";
import type {
  Attachment,
  Chat,
  ChatBackend,
  ChatMessage,
  ChatPreset,
  ChatProvider,
  ChatStream,
  ChatSummary,
  ToolCard,
  ToolChoice,
} from "./backend";
import styles from "./ChatApp.module.css";
import { ToolApprovalCard, ToolRunCard } from "./ToolCards";

/** The window's keyboard shortcuts, as the footer and the buttons show them. */
export const SHORTCUTS = {
  newChat: "mod+n",
  search: "mod+f",
  stop: "mod+.",
  regenerate: "mod+r",
  copy: "mod+shift+c",
  rename: "mod+e",
  remove: "mod+backspace",
  attachClipboard: "mod+shift+v",
  instructions: "mod+i",
  previous: "mod+arrowup",
  next: "mod+arrowdown",
} as const;

type ShortcutName = keyof typeof SHORTCUTS;

const PARSED = Object.fromEntries(
  Object.entries(SHORTCUTS).map(([name, text]) => [name, parseShortcut(text)]),
) as Record<ShortcutName, ReturnType<typeof parseShortcut>>;

function shortcutOf(event: KeyboardEvent, platform: Platform): ShortcutName | null {
  for (const name of Object.keys(PARSED) as ShortcutName[]) {
    const shortcut = PARSED[name];
    if (shortcut && matchesShortcut(event, shortcut, platform)) return name;
  }
  return null;
}

/** "Today 09:30", "Yesterday", "12 Dec", for the sidebar. */
export function updatedText(updated: number, now = Date.now()): string {
  const date = new Date(updated);
  const today = new Date(now);
  const sameDay = date.toDateString() === today.toDateString();
  if (sameDay) return date.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  const yesterday = new Date(now - 86_400_000);
  if (date.toDateString() === yesterday.toDateString()) return "Yesterday";
  return date.toLocaleDateString(undefined, { day: "numeric", month: "short" });
}

/** An attachment of the message being written, with a key for the list. */
type Pending = Attachment & { key: number };

/** The answer streaming into the open conversation. */
interface Streaming {
  conversation: number;
  text: string;
  /** A tool call waiting for the user. */
  card?: ToolCard | null;
  /** The title of a tool that runs now. */
  running?: string | null;
}

export interface ChatAppProps {
  backend: ChatBackend;
  platform: Platform;
}

/** What the empty chat says about where messages go. */
export function emptyNote(provider: ChatProvider | null): string {
  if (!provider)
    return "Ask anything. The model runs on this computer, and nothing you write leaves it.";
  return provider.leavesDevice
    ? `Ask anything. ${provider.name} answers, so what you write is sent to it.`
    : `Ask anything. ${provider.name} answers on this computer, and nothing you write leaves it.`;
}

/** What the composer asks for, naming who answers. */
export function composerPlaceholder(replying: boolean, provider: ChatProvider | null): string {
  if (replying) return provider?.leavesDevice ? `Reply (sent to ${provider.name})…` : "Reply…";
  if (!provider) return "Ask the on-device model…";
  return provider.leavesDevice
    ? `Ask ${provider.name} (leaves this computer)…`
    : `Ask ${provider.name}…`;
}

/**
 * The chat window (AI-3): conversations with the on-device model in a sidebar with search,
 * the open one with Markdown answers, and a composer with attachments. Everything works from
 * the keyboard: Enter sends, Shift+Enter starts a new line, and the shortcuts in
 * [`SHORTCUTS`] cover the rest.
 */
export function ChatApp({ backend, platform }: ChatAppProps) {
  const [summaries, setSummaries] = useState<ChatSummary[]>([]);
  const [query, setQuery] = useState("");
  const [chat, setChat] = useState<Chat | null>(null);
  const [provider, setProvider] = useState<ChatProvider | null>(null);
  const [presets, setPresets] = useState<ChatPreset[]>([]);
  /** The preset of the next new chat. */
  const [newPreset, setNewPreset] = useState<string | null>(null);
  const [streaming, setStreaming] = useState<Streaming | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [needsModel, setNeedsModel] = useState(false);
  /** Why nothing can answer, known before anything is typed. */
  const [unavailable, setUnavailable] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  const [attachments, setAttachments] = useState<Pending[]>([]);
  const nextKey = useRef(0);
  const pending = useCallback(
    (attachment: Attachment): Pending => ({ ...attachment, key: nextKey.current++ }),
    [],
  );
  const [renaming, setRenaming] = useState<string | null>(null);
  const [instructions, setInstructions] = useState<string | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const composerRef = useRef<HTMLTextAreaElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const transcriptRef = useRef<HTMLElement>(null);
  const chatId = chat?.id ?? null;
  const chatIdRef = useRef<number | null>(null);
  chatIdRef.current = chatId;

  const refreshList = useCallback(() => {
    backend
      .list(query)
      .then(setSummaries)
      .catch(() => {});
  }, [backend, query]);
  useEffect(refreshList, [refreshList]);
  useEffect(() => backend.onChatsChanged(refreshList), [backend, refreshList]);

  const show = useCallback(
    async (id: number | null) => {
      setProblem(null);
      setNeedsModel(false);
      setRenaming(null);
      setInstructions(null);
      setConfirmDelete(false);
      if (id === null) {
        setChat(null);
        setStreaming(null);
      } else {
        try {
          const view = await backend.get(id);
          setChat(view.chat);
          setStreaming(
            view.answering ? { conversation: id, text: "", card: view.card ?? null } : null,
          );
        } catch (error) {
          setProblem(errorMessage(error));
        }
      }
      composerRef.current?.focus();
    },
    [backend],
  );

  // What the app asked the window to show: at start, and each time it is opened again.
  useEffect(() => {
    const take = () => {
      backend
        .presets()
        .then(setPresets)
        .catch(() => {});
      backend
        .takeTarget()
        .then((target) => {
          void show(target.conversation);
          setAttachments(target.attachment ? [pending(target.attachment)] : []);
        })
        .catch(() => {});
    };
    take();
    return backend.onShow(take);
  }, [backend, pending, show]);

  // Presets and providers follow Settings and their files while the window is open.
  const [aiRevision, setAiRevision] = useState(0);
  useEffect(
    () =>
      backend.onAiChanged(() => {
        backend
          .presets()
          .then(setPresets)
          .catch(() => {});
        setAiRevision((revision) => revision + 1);
      }),
    [backend],
  );

  // An answer that ends before `send` returns (it failed at once) ends a conversation the
  // window does not know yet: `send` finishes it.
  const earlyEnds = useRef(new Map<number, ChatStream>());
  // Screen readers hear the answer by sentences as it streams, not token by token.
  const [speaker] = useState(() => createStreamAnnouncer());
  useEffect(() => () => speaker.reset(), [speaker]);
  const ended = useCallback(
    (stream: ChatStream) => {
      setStreaming(null);
      if (!stream.error) speaker.finish(stream.text);
      else speaker.reset();
      if (stream.error) {
        setProblem(stream.error);
        setNeedsModel(/Settings › AI/.test(stream.error));
      }
      backend
        .get(stream.conversation)
        .then((view) => setChat(view.chat))
        .catch(() => {});
    },
    [backend, speaker],
  );

  useEffect(
    () =>
      backend.onStream((stream) => {
        if (stream.conversation !== chatIdRef.current) {
          if (stream.done) earlyEnds.current.set(stream.conversation, stream);
          return;
        }
        if (!stream.done) {
          speaker.update(stream.text);
          setStreaming({
            conversation: stream.conversation,
            text: stream.text,
            card: stream.card,
            running: stream.running,
          });
          if (stream.saved) {
            backend
              .get(stream.conversation)
              .then((view) => setChat(view.chat))
              .catch(() => {});
          }
          return;
        }
        ended(stream);
      }),
    [backend, ended, speaker],
  );

  // Keep the newest text in view while it streams.
  const streamedText = streaming?.text;
  const messageCount = chat?.messages.length;
  useEffect(() => {
    const transcript = transcriptRef.current;
    if (transcript && (streamedText !== undefined || messageCount !== undefined)) {
      transcript.scrollTop = transcript.scrollHeight;
    }
  }, [streamedText, messageCount]);

  const flash = useCallback((message: string) => {
    setNotice(message);
    setTimeout(() => setNotice((current) => (current === message ? null : current)), 1800);
  }, []);

  const activePreset = chat ? (chat.preset ?? null) : newPreset;
  // Who answers: the composer names an external provider.
  // biome-ignore lint/correctness/useExhaustiveDependencies: a change of the providers asks again
  useEffect(() => {
    backend
      .provider(activePreset)
      .then(setProvider)
      .catch(() => {});
    backend
      .unavailable(activePreset)
      .then(setUnavailable)
      .catch(() => setUnavailable(null));
  }, [backend, activePreset, aiRevision]);

  const choosePreset = useCallback(
    (preset: string | null) => {
      if (!chat) {
        setNewPreset(preset);
        return;
      }
      backend
        .setPreset(chat.id, preset)
        .then(() => setChat((current) => (current ? { ...current, preset } : current)))
        .catch((error: unknown) => setProblem(errorMessage(error)));
    },
    [backend, chat],
  );

  const send = useCallback(async () => {
    const text = draft.trim();
    if ((!text && attachments.length === 0) || streaming) return;
    setProblem(null);
    setNeedsModel(false);
    try {
      const sent = await backend.send(
        chatId,
        text,
        attachments.map(({ title, text: body }) => ({ title, text: body })),
        chatId === null ? newPreset : null,
      );
      setDraft("");
      setAttachments([]);
      // Take this conversation's events from now on, before the next render.
      chatIdRef.current = sent.id;
      setChat(sent);
      const early = earlyEnds.current.get(sent.id);
      earlyEnds.current.clear();
      if (early) {
        ended(early);
        return;
      }
      setStreaming((current) =>
        current?.conversation === sent.id ? current : { conversation: sent.id, text: "" },
      );
      // A tool card may have come before the window knew the conversation.
      const view = await backend.get(sent.id);
      if (view.card) {
        const card = view.card;
        setStreaming((current) =>
          current?.conversation === sent.id && !current.card ? { ...current, card } : current,
        );
      }
    } catch (error) {
      setProblem(errorMessage(error));
    }
  }, [attachments, backend, chatId, draft, ended, newPreset, streaming]);

  const decideTool = useCallback(
    (choice: ToolChoice) => {
      const card = streaming?.card;
      if (chatId === null || !card) return;
      setStreaming((current) => (current ? { ...current, card: null } : current));
      backend
        .decideTool(chatId, card.callId, choice)
        .catch((error: unknown) => setProblem(errorMessage(error)));
    },
    [backend, chatId, streaming],
  );

  const stop = useCallback(() => {
    if (chatId !== null && streaming) void backend.stop(chatId).catch(() => {});
  }, [backend, chatId, streaming]);

  const regenerate = useCallback(async () => {
    if (chatId === null || streaming) return;
    setProblem(null);
    setNeedsModel(false);
    try {
      const updated = await backend.regenerate(chatId);
      setChat(updated);
      setStreaming({ conversation: chatId, text: "" });
    } catch (error) {
      setProblem(errorMessage(error));
    }
  }, [backend, chatId, streaming]);

  const copy = useCallback(
    (text: string) => {
      backend
        .copy(text)
        .then(() => flash("Copied to Clipboard"))
        .catch((error: unknown) => setProblem(errorMessage(error)));
    },
    [backend, flash],
  );

  const lastMessage = chat?.messages[chat.messages.length - 1];
  const lastAnswer = useMemo(
    () => [...(chat?.messages ?? [])].reverse().find((message) => message.role === "assistant"),
    [chat],
  );

  const attachClipboard = useCallback(async () => {
    try {
      const attachment = await backend.clipboard();
      if (attachment) setAttachments((current) => [...current, pending(attachment)]);
      else flash("The clipboard holds no text");
    } catch (error) {
      setProblem(errorMessage(error));
    }
    composerRef.current?.focus();
  }, [backend, flash, pending]);

  const saveTitle = useCallback(async () => {
    if (chatId === null || renaming === null) return;
    const title = renaming.trim();
    setRenaming(null);
    if (!title || title === chat?.title) return;
    try {
      await backend.rename(chatId, title);
      setChat((current) => (current ? { ...current, title } : current));
    } catch (error) {
      setProblem(errorMessage(error));
    }
    composerRef.current?.focus();
  }, [backend, chat?.title, chatId, renaming]);

  const saveInstructions = useCallback(async () => {
    if (chatId === null || instructions === null) return;
    const prompt = instructions.trim();
    setInstructions(null);
    try {
      await backend.setSystemPrompt(chatId, prompt);
      setChat((current) => (current ? { ...current, systemPrompt: prompt } : current));
    } catch (error) {
      setProblem(errorMessage(error));
    }
    composerRef.current?.focus();
  }, [backend, chatId, instructions]);

  const remove = useCallback(async () => {
    if (chatId === null) return;
    setConfirmDelete(false);
    try {
      await backend.remove(chatId);
      await show(null);
    } catch (error) {
      setProblem(errorMessage(error));
    }
  }, [backend, chatId, show]);

  const step = useCallback(
    (by: number) => {
      if (!summaries.length) return;
      const at = summaries.findIndex((summary) => summary.id === chatId);
      const next =
        at === -1
          ? by > 0
            ? 0
            : summaries.length - 1
          : Math.max(0, Math.min(summaries.length - 1, at + by));
      const target = summaries[next];
      if (target) void show(target.id);
    },
    [chatId, show, summaries],
  );

  // Window-wide shortcuts.
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        if (confirmDelete) setConfirmDelete(false);
        else if (renaming !== null) setRenaming(null);
        else if (instructions !== null) setInstructions(null);
        else if (streaming) stop();
        else return;
        event.preventDefault();
        return;
      }
      const name = shortcutOf(event, platform);
      if (!name) return;
      event.preventDefault();
      switch (name) {
        case "newChat":
          void show(null);
          break;
        case "search":
          searchRef.current?.focus();
          searchRef.current?.select();
          break;
        case "stop":
          stop();
          break;
        case "regenerate":
          void regenerate();
          break;
        case "copy":
          if (lastAnswer) copy(lastAnswer.content);
          break;
        case "rename":
          if (chat) setRenaming(chat.title);
          break;
        case "remove":
          if (chat) setConfirmDelete(true);
          break;
        case "attachClipboard":
          void attachClipboard();
          break;
        case "instructions":
          if (chat) setInstructions(chat.systemPrompt);
          break;
        case "previous":
          step(-1);
          break;
        case "next":
          step(1);
          break;
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    attachClipboard,
    chat,
    confirmDelete,
    copy,
    instructions,
    lastAnswer,
    platform,
    regenerate,
    renaming,
    show,
    step,
    stop,
    streaming,
  ]);

  const onComposerKeyDown = (event: ReactKeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
      event.preventDefault();
      void send();
    } else if (event.key === "Backspace" && !draft && attachments.length) {
      event.preventDefault();
      setAttachments((current) => current.slice(0, -1));
    }
  };

  const onSearchKeyDown = (event: ReactKeyboardEvent<HTMLInputElement>) => {
    if (event.key === "ArrowDown" || event.key === "Enter") {
      event.preventDefault();
      const first = summaries[0];
      if (first) void show(first.id);
    } else if (event.key === "Escape" && query) {
      event.preventDefault();
      event.stopPropagation();
      setQuery("");
    }
  };

  const openUrl = useCallback(
    (url: string) => void backend.openUrl(url).catch(() => {}),
    [backend],
  );
  const noMedia = useCallback(() => null, []);

  return (
    <div className={styles.window}>
      <nav className={styles.sidebar} aria-label="Conversations">
        <button type="button" className={styles.newChat} onClick={() => void show(null)}>
          <Glyph name="chat-plus" size={15} />
          <span>New Chat</span>
          <Kbd shortcut={SHORTCUTS.newChat} platform={platform} className={styles.kbd ?? ""} />
        </button>
        <label className={styles.search}>
          <Search size={14} aria-hidden="true" />
          <input
            ref={searchRef}
            type="search"
            placeholder="Search chats"
            aria-label="Search chats"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={onSearchKeyDown}
            spellCheck={false}
          />
        </label>
        <ul className={styles.list}>
          {summaries.map((summary) => (
            <li key={summary.id}>
              <button
                type="button"
                className={styles.listItem}
                aria-current={summary.id === chatId ? "page" : undefined}
                onClick={() => void show(summary.id)}
              >
                <span className={styles.listTitle}>{summary.title}</span>
                <span className={styles.listMeta}>
                  <span className={styles.listPreview}>{summary.preview}</span>
                  <span className={styles.listTime}>{updatedText(summary.updated ?? 0)}</span>
                </span>
              </button>
            </li>
          ))}
          {!summaries.length && (
            <li className={styles.listEmpty}>{query ? "No chats match" : "No chats yet"}</li>
          )}
        </ul>
      </nav>

      <main className={styles.main}>
        <header className={styles.header}>
          {renaming !== null ? (
            <input
              className={styles.titleInput}
              aria-label="Chat title"
              value={renaming}
              // biome-ignore lint/a11y/noAutofocus: renaming starts by typing the new title.
              autoFocus
              onChange={(event) => setRenaming(event.target.value)}
              onBlur={() => void saveTitle()}
              onKeyDown={(event) => {
                if (event.key === "Enter") {
                  event.preventDefault();
                  void saveTitle();
                }
              }}
            />
          ) : (
            <h1 className={styles.title}>{chat?.title ?? "New Chat"}</h1>
          )}
          {presets.length > 0 && (
            <span className={styles.presetWrap}>
              <select
                className={styles.presetSelect}
                aria-label="Preset"
                value={activePreset ?? ""}
                onChange={(event) => choosePreset(event.target.value || null)}
              >
                <option value="">Default assistant</option>
                {presets.map((preset) => (
                  <option key={preset.id} value={preset.id}>
                    {preset.name}
                  </option>
                ))}
              </select>
              <ChevronDown size={14} aria-hidden="true" />
            </span>
          )}
          {chat && (
            <div className={styles.headerActions}>
              <IconButton
                glyph="square-pen"
                label="Rename"
                shortcut={SHORTCUTS.rename}
                platform={platform}
                onClick={() => setRenaming(chat.title)}
              />
              <IconButton
                glyph="lightbulb"
                label="Instructions"
                shortcut={SHORTCUTS.instructions}
                platform={platform}
                pressed={instructions !== null || Boolean(chat.systemPrompt)}
                onClick={() => setInstructions(instructions === null ? chat.systemPrompt : null)}
              />
              <IconButton
                glyph="trash"
                label="Delete"
                shortcut={SHORTCUTS.remove}
                platform={platform}
                onClick={() => setConfirmDelete(true)}
              />
            </div>
          )}
        </header>

        {instructions !== null && (
          <div className={styles.instructions}>
            <label htmlFor="chat-instructions" className={styles.instructionsLabel}>
              Instructions for this chat
            </label>
            <textarea
              id="chat-instructions"
              className={styles.instructionsInput}
              value={instructions}
              placeholder="Such as: Answer in German, in short sentences."
              rows={3}
              // biome-ignore lint/a11y/noAutofocus: the field opened because the user asked to edit it.
              autoFocus
              onChange={(event) => setInstructions(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
                  event.preventDefault();
                  void saveInstructions();
                }
              }}
            />
            <div className={styles.instructionsButtons}>
              <button type="button" className={styles.button} onClick={() => setInstructions(null)}>
                Cancel
              </button>
              <button
                type="button"
                className={styles.button}
                data-variant="primary"
                onClick={() => void saveInstructions()}
              >
                Save
              </button>
            </div>
          </div>
        )}

        {confirmDelete && chat && (
          <div className={styles.confirm} role="alertdialog" aria-label="Delete this chat?">
            <span>Delete “{chat.title}”? This cannot be undone.</span>
            <button type="button" className={styles.button} onClick={() => setConfirmDelete(false)}>
              Cancel
            </button>
            <button
              type="button"
              className={styles.button}
              data-variant="danger"
              // biome-ignore lint/a11y/noAutofocus: the dialog asks for this one answer.
              autoFocus
              onClick={() => void remove()}
            >
              Delete
            </button>
          </div>
        )}

        {/* Not a live region: a new answer is read through the stream announcer, sentence by
            sentence, and switching conversations would otherwise read the whole transcript. */}
        <section className={styles.transcript} ref={transcriptRef} aria-label="Conversation">
          {!chat?.messages.length && !streaming && (
            <div className={styles.empty}>
              <Glyph name="sparkles" size={28} />
              <p>{emptyNote(provider)}</p>
            </div>
          )}
          {unavailable && !problem && !streaming && (
            <div className={styles.problem} role="status">
              <Glyph name="warning" size={14} />
              <span>{unavailable}</span>
              <button
                type="button"
                className={styles.linkButton}
                onClick={() => void backend.openSettings().catch(() => {})}
              >
                Open AI Settings
              </button>
            </div>
          )}
          {chat?.messages.map((message) =>
            message.role === "tool" && message.tool ? (
              <ToolRunCard key={message.id} run={message.tool} result={message.content} />
            ) : message.role === "assistant" && !message.content.trim() ? null : (
              <MessageRow key={message.id} message={message} onOpenUrl={openUrl} noMedia={noMedia}>
                {message.role === "assistant" && (
                  <button
                    type="button"
                    className={styles.linkButton}
                    onClick={() => copy(message.content)}
                  >
                    Copy
                  </button>
                )}
              </MessageRow>
            ),
          )}
          {streaming?.card && <ToolApprovalCard card={streaming.card} onDecide={decideTool} />}
          {streaming && !streaming.card && (
            <div className={styles.message} data-role="assistant">
              {streaming.text ? (
                <Markdown markdown={streaming.text} onOpenUrl={openUrl} mediaUrl={noMedia} />
              ) : (
                <span className={styles.thinking}>
                  {streaming.running ? `Running ${streaming.running}…` : "Thinking…"}
                </span>
              )}
            </div>
          )}
          {problem && (
            <div className={styles.problem} role="alert">
              <Glyph name="warning" size={14} />
              <span>{problem}</span>
              {needsModel && (
                <button
                  type="button"
                  className={styles.linkButton}
                  onClick={() => void backend.openSettings().catch(() => {})}
                >
                  Open AI Settings
                </button>
              )}
            </div>
          )}
          {chat && !streaming && lastMessage && (
            <div className={styles.answerActions}>
              {lastMessage.role === "assistant" && (
                <button
                  type="button"
                  className={styles.button}
                  onClick={() => copy(lastMessage.content)}
                >
                  Copy{" "}
                  <Kbd shortcut={SHORTCUTS.copy} platform={platform} className={styles.kbd ?? ""} />
                </button>
              )}
              <button type="button" className={styles.button} onClick={() => void regenerate()}>
                Regenerate{" "}
                <Kbd
                  shortcut={SHORTCUTS.regenerate}
                  platform={platform}
                  className={styles.kbd ?? ""}
                />
              </button>
            </div>
          )}
        </section>

        <div className={styles.composer}>
          {attachments.length > 0 && (
            <ul className={styles.attachments} aria-label="Attachments">
              {attachments.map((attachment) => (
                <li key={attachment.key} className={styles.attachment}>
                  <Glyph name="paperclip" size={12} />
                  <span title={attachment.text}>{attachment.title}</span>
                  <button
                    type="button"
                    aria-label={`Remove ${attachment.title}`}
                    onClick={() =>
                      setAttachments((current) =>
                        current.filter((other) => other.key !== attachment.key),
                      )
                    }
                  >
                    ×
                  </button>
                </li>
              ))}
            </ul>
          )}
          <div className={styles.composerRow}>
            <textarea
              ref={composerRef}
              className={styles.input}
              aria-label="Message"
              placeholder={composerPlaceholder(chat !== null, provider)}
              rows={Math.min(8, Math.max(1, draft.split("\n").length))}
              value={draft}
              // biome-ignore lint/a11y/noAutofocus: the window opens to write a message.
              autoFocus
              onChange={(event) => setDraft(event.target.value)}
              onKeyDown={onComposerKeyDown}
            />
            <IconButton
              glyph="paperclip"
              label="Attach Clipboard"
              shortcut={SHORTCUTS.attachClipboard}
              platform={platform}
              onClick={() => void attachClipboard()}
            />
            {streaming ? (
              <IconButton
                glyph="stop"
                label="Stop"
                shortcut={SHORTCUTS.stop}
                platform={platform}
                onClick={stop}
              />
            ) : (
              <IconButton
                glyph="arrow-up"
                label="Send"
                shortcut="enter"
                platform={platform}
                disabled={!draft.trim() && !attachments.length}
                onClick={() => void send()}
              />
            )}
          </div>
          <p className={styles.footer}>
            {notice ?? (
              <>
                <Kbd shortcut="enter" platform={platform} className={styles.kbd ?? ""} /> send ·{" "}
                <Kbd shortcut="shift+enter" platform={platform} className={styles.kbd ?? ""} /> new
                line ·{" "}
                <Kbd shortcut={SHORTCUTS.search} platform={platform} className={styles.kbd ?? ""} />{" "}
                search ·{" "}
                <Kbd
                  shortcut={SHORTCUTS.previous}
                  platform={platform}
                  className={styles.kbd ?? ""}
                />
                <Kbd shortcut={SHORTCUTS.next} platform={platform} className={styles.kbd ?? ""} />{" "}
                switch
              </>
            )}
          </p>
        </div>
      </main>
    </div>
  );
}

function MessageRow({
  message,
  onOpenUrl,
  noMedia,
  children,
}: {
  message: ChatMessage;
  onOpenUrl(url: string): void;
  noMedia(path: string): string | null;
  children?: React.ReactNode;
}) {
  return (
    <div className={styles.message} data-role={message.role}>
      {message.attachments.length > 0 && (
        <ul className={styles.attachments} aria-label="Attachments">
          {message.attachments.map((attachment, index) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: a sent message's attachments never change.
            <li key={index} className={styles.attachment}>
              <Glyph name="paperclip" size={12} />
              <span title={attachment.text}>{attachment.title}</span>
            </li>
          ))}
        </ul>
      )}
      {message.role === "assistant" ? (
        <Markdown markdown={message.content} onOpenUrl={onOpenUrl} mediaUrl={noMedia} />
      ) : (
        <p className={styles.question}>{message.content}</p>
      )}
      {children && <div className={styles.messageActions}>{children}</div>}
    </div>
  );
}

function IconButton({
  glyph,
  label,
  shortcut,
  platform,
  pressed,
  disabled,
  onClick,
}: {
  glyph: string;
  label: string;
  shortcut: string;
  platform: Platform;
  pressed?: boolean;
  disabled?: boolean;
  onClick(): void;
}) {
  const keys = parseShortcut(shortcut);
  return (
    <button
      type="button"
      className={styles.iconButton}
      aria-label={label}
      aria-pressed={pressed}
      aria-keyshortcuts={keys ? shortcut : undefined}
      title={keys ? `${label} (${shortcutKeys(keys, platform).join("")})` : label}
      disabled={disabled}
      onClick={onClick}
    >
      <Glyph name={glyph} size={15} />
    </button>
  );
}
