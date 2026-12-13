/**
 * The mock app's side of WebSockets, sign-ins and AI answers, for `@spellbar/api/testing`.
 */

import type { ApiError } from "./bridge";
import type { OAuthTokens } from "./oauth";
import { fromBase64, toBase64 } from "./polyfills";

/** A server a test plays for the plugin's WebSocket. */
export interface MockSocketServer {
  /** Messages sent as soon as the plugin connects. */
  greeting?: (string | Uint8Array)[];
  /**
   * Called with every message the plugin sends: text as a string, binary as bytes. `reply`
   * sends a message back; `close` closes the connection from the server's side.
   */
  onMessage?(
    data: string | Uint8Array,
    reply: (data: string | Uint8Array) => void,
    close: (code?: number, reason?: string) => void,
  ): void;
}

/** What the mock app does for the plugin's WebSockets, sign-ins and AI answers. */
export interface ConnectionOptions {
  /** Plays the server for each WebSocket the plugin opens; without it, connecting fails. */
  webSocket?: (url: string, protocols: string[]) => MockSocketServer;
  /**
   * Answers `AI.ask` and `AI.stream`: the whole answer, or its pieces in order; without it,
   * asking fails as with AI turned off.
   */
  ai?: (
    prompt: string,
    options: { system?: string; creativity?: number },
  ) => string | string[] | Promise<string | string[]>;
  /** Tokens stored at the start, by provider. */
  oauthTokens?: Record<string, OAuthTokens>;
  /** What signing in gives; without it, `authorize()` fails as when the user cancelled. */
  oauthSignIn?: (provider: string) => OAuthTokens;
}

type SocketEvent =
  | { type: "message"; text: string }
  | { type: "message"; binary: string }
  | { type: "close"; code: number; reason: string; wasClean: boolean };

interface Socket {
  events: SocketEvent[];
  closed: boolean;
  wake: (() => void) | null;
  server: MockSocketServer;
}

interface Answer {
  pieces: string[];
}

function apiError(code: ApiError["code"], message: string): ApiError {
  return Object.assign(new Error(message), { code });
}

function asEvent(data: string | Uint8Array): SocketEvent {
  return typeof data === "string"
    ? { type: "message", text: data }
    : { type: "message", binary: toBase64(data) };
}

/** The app's state for the plugin's connections. */
export class MockConnections {
  /** Every message the plugin sent, by socket, in order. */
  readonly sent: (string | Uint8Array)[] = [];
  /** Every prompt the plugin asked. */
  readonly prompts: string[] = [];
  /** Stored tokens, by provider. */
  readonly tokens: Map<string, OAuthTokens>;
  private readonly sockets = new Map<number, Socket>();
  private readonly answers = new Map<number, Answer>();
  private next = 1;

  constructor(private readonly options: ConnectionOptions) {
    this.tokens = new Map(Object.entries(options.oauthTokens ?? {}));
  }

  /** Whether `method` is one of these. */
  static handles(method: string): boolean {
    return /^(websocket|ai|oauth)\./.test(method);
  }

  private push(socket: Socket, event: SocketEvent): void {
    if (socket.closed) return;
    socket.events.push(event);
    if (event.type === "close") socket.closed = true;
    socket.wake?.();
    socket.wake = null;
  }

  private socket(id: unknown): Socket {
    const socket = this.sockets.get(Number(id));
    if (!socket) throw apiError("InvalidArgument", `WebSocket ${id} is not open`);
    return socket;
  }

  async answer(method: string, params: Record<string, unknown>): Promise<unknown> {
    switch (method) {
      case "websocket.connect": {
        const url = String(params.url);
        const protocols = (params.protocols as string[]) ?? [];
        if (!this.options.webSocket) throw apiError("Failed", `no server at ${url}`);
        const server = this.options.webSocket(url, protocols);
        const id = this.next++;
        const socket: Socket = { events: [], closed: false, wake: null, server };
        this.sockets.set(id, socket);
        for (const data of server.greeting ?? []) this.push(socket, asEvent(data));
        return { id, protocol: protocols[0] ?? null };
      }
      case "websocket.send": {
        const socket = this.socket(params.id);
        const data =
          typeof params.text === "string" ? params.text : fromBase64(String(params.binary));
        this.sent.push(data);
        socket.server.onMessage?.(
          data,
          (reply) => this.push(socket, asEvent(reply)),
          (code = 1000, reason = "") =>
            this.push(socket, { type: "close", code, reason, wasClean: true }),
        );
        return null;
      }
      case "websocket.receive": {
        const socket = this.socket(params.id);
        if (!socket.events.length && !socket.closed) {
          await new Promise<void>((resolve) => {
            socket.wake = resolve;
          });
        }
        const events = socket.events.splice(0);
        if (socket.closed) this.sockets.delete(Number(params.id));
        return { events, closed: socket.closed };
      }
      case "websocket.close": {
        const socket = this.sockets.get(Number(params.id));
        if (socket) {
          this.push(socket, {
            type: "close",
            code: Number(params.code ?? 1000),
            reason: String(params.reason ?? ""),
            wasClean: true,
          });
        }
        return null;
      }
      case "ai.ask": {
        const prompt = String(params.prompt);
        this.prompts.push(prompt);
        if (!this.options.ai) throw apiError("Failed", "AI is turned off in Settings › AI");
        const answer = await this.options.ai(prompt, {
          ...(typeof params.system === "string" ? { system: params.system } : {}),
          ...(typeof params.creativity === "number" ? { creativity: params.creativity } : {}),
        });
        const id = this.next++;
        this.answers.set(id, { pieces: Array.isArray(answer) ? [...answer] : [answer] });
        return { id };
      }
      case "ai.next": {
        const answer = this.answers.get(Number(params.id));
        if (!answer) throw apiError("Failed", `answer ${params.id} is not on its way`);
        const text = answer.pieces.shift() ?? "";
        const done = answer.pieces.length === 0;
        if (done) this.answers.delete(Number(params.id));
        return { text, done };
      }
      case "ai.cancel":
        this.answers.delete(Number(params.id));
        return null;
      default:
        return this.oauth(method, params.client as Record<string, unknown>);
    }
  }

  private oauth(method: string, client: Record<string, unknown>): unknown {
    const provider = String(client?.provider);
    switch (method) {
      case "oauth.tokens":
        return this.tokens.get(provider) ?? null;
      case "oauth.authorize": {
        if (!this.options.oauthSignIn) throw apiError("Failed", "not signed in: cancelled");
        const tokens = this.options.oauthSignIn(provider);
        this.tokens.set(provider, tokens);
        return tokens;
      }
      case "oauth.refresh": {
        const stored = this.tokens.get(provider);
        if (!stored) throw apiError("Failed", "the plugin is not signed in");
        return stored;
      }
      case "oauth.signOut":
        this.tokens.delete(provider);
        return null;
      default:
        throw apiError("Unsupported", `${method} is not a host API`);
    }
  }
}
