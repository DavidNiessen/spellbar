/**
 * `WebSocket` for plugins. Like `fetch`, the connection is made by the app, not the plugin
 * host, and only to hosts the plugin's `network` capability lists; any other host fails the
 * connection with an `error` event, then `close`. Messages are read through the app as they
 * arrive. Binary messages arrive as `ArrayBuffer`s.
 */

import { callAsync } from "./bridge";
import { fromBase64, toBase64, Utf8Encoder } from "./polyfills";

/** What a socket's listeners receive. */
export interface WebSocketEvent {
  type: "open" | "message" | "error" | "close";
  target: WebSocket;
}

/** A message: text, or an `ArrayBuffer` for binary messages. */
export interface MessageEvent extends WebSocketEvent {
  type: "message";
  data: string | ArrayBuffer;
}

/** The connection closed. */
export interface CloseEvent extends WebSocketEvent {
  type: "close";
  code: number;
  reason: string;
  wasClean: boolean;
}

/** The connection failed; a `close` event follows. */
export interface ErrorEvent extends WebSocketEvent {
  type: "error";
  message: string;
}

/** The events a {@link WebSocket} sends, by type. */
export interface WebSocketEventMap {
  open: WebSocketEvent;
  message: MessageEvent;
  error: ErrorEvent;
  close: CloseEvent;
}

/** A function that receives one kind of {@link WebSocket} event. */
export type WebSocketListener<K extends keyof WebSocketEventMap> = (
  event: WebSocketEventMap[K],
) => void;

interface Received {
  events: (
    | { type: "message"; text: string }
    | { type: "message"; binary: string }
    | { type: "error"; message: string }
    | { type: "close"; code: number; reason: string; wasClean: boolean }
  )[];
  closed: boolean;
}

/** A WebSocket connection through the app; needs the `network` capability for its host. */
export class WebSocket {
  static readonly CONNECTING = 0;
  static readonly OPEN = 1;
  static readonly CLOSING = 2;
  static readonly CLOSED = 3;
  readonly CONNECTING = 0;
  readonly OPEN = 1;
  readonly CLOSING = 2;
  readonly CLOSED = 3;

  readonly url: string;
  /** The subprotocol the server chose, once open. */
  protocol = "";
  /** Only `"arraybuffer"`: binary messages arrive as `ArrayBuffer`s. */
  binaryType: "arraybuffer" = "arraybuffer";
  readyState: 0 | 1 | 2 | 3 = WebSocket.CONNECTING;
  /** Bytes given to `send` that the app has not taken yet. */
  bufferedAmount = 0;

  onopen: WebSocketListener<"open"> | null = null;
  onmessage: WebSocketListener<"message"> | null = null;
  onerror: WebSocketListener<"error"> | null = null;
  onclose: WebSocketListener<"close"> | null = null;

  #id: number | null = null;
  #listeners: { [K in keyof WebSocketEventMap]: Set<WebSocketListener<K>> } = {
    open: new Set(),
    message: new Set(),
    error: new Set(),
    close: new Set(),
  };
  /** Sends go one after the other, so they arrive in order. */
  #queue: Promise<unknown> = Promise.resolve();
  #closeAsked: { code?: number; reason?: string } | null = null;

  constructor(url: string | { toString(): string }, protocols?: string | string[]) {
    this.url = String(url);
    const list = protocols === undefined ? [] : Array.isArray(protocols) ? protocols : [protocols];
    void this.#connect(list);
  }

  addEventListener<K extends keyof WebSocketEventMap>(
    type: K,
    listener: WebSocketListener<K>,
  ): void {
    this.#listeners[type].add(listener);
  }

  removeEventListener<K extends keyof WebSocketEventMap>(
    type: K,
    listener: WebSocketListener<K>,
  ): void {
    this.#listeners[type].delete(listener);
  }

  #emit<K extends keyof WebSocketEventMap>(type: K, event: WebSocketEventMap[K]): void {
    const handler = this[`on${type}`] as WebSocketListener<K> | null;
    for (const listener of [...(handler ? [handler] : []), ...this.#listeners[type]]) {
      try {
        listener(event);
      } catch (error) {
        console.error(error instanceof Error ? (error.stack ?? error.message) : String(error));
      }
    }
  }

  #fail(message: string): void {
    this.readyState = WebSocket.CLOSED;
    this.#emit("error", { type: "error", target: this, message });
    this.#emit("close", { type: "close", target: this, code: 1006, reason: "", wasClean: false });
  }

  async #connect(protocols: string[]): Promise<void> {
    let opened: { id: number; protocol: string | null };
    try {
      opened = (await callAsync("websocket.connect", { url: this.url, protocols })) as {
        id: number;
        protocol: string | null;
      };
    } catch (error) {
      this.#fail(error instanceof Error ? error.message : String(error));
      return;
    }
    this.#id = opened.id;
    this.protocol = opened.protocol ?? "";
    if (this.#closeAsked) {
      // Closed while connecting.
      this.readyState = WebSocket.CLOSING;
      this.#enqueue(0, () => callAsync("websocket.close", { id: opened.id, ...this.#closeAsked }));
    } else {
      this.readyState = WebSocket.OPEN;
      this.#emit("open", { type: "open", target: this });
    }
    await this.#read(opened.id);
  }

  async #read(id: number): Promise<void> {
    for (;;) {
      let received: Received;
      try {
        received = (await callAsync("websocket.receive", { id })) as Received;
      } catch (error) {
        if (this.readyState !== WebSocket.CLOSED) {
          this.#fail(error instanceof Error ? error.message : String(error));
        }
        return;
      }
      for (const event of received.events) {
        if (event.type === "message") {
          const data =
            "text" in event
              ? event.text
              : (() => {
                  const bytes = fromBase64(event.binary);
                  return bytes.buffer.slice(
                    bytes.byteOffset,
                    bytes.byteOffset + bytes.byteLength,
                  ) as ArrayBuffer;
                })();
          this.#emit("message", { type: "message", target: this, data });
        } else if (event.type === "error") {
          this.#emit("error", { type: "error", target: this, message: event.message });
        } else {
          this.readyState = WebSocket.CLOSED;
          this.#emit("close", {
            type: "close",
            target: this,
            code: event.code,
            reason: event.reason,
            wasClean: event.wasClean,
          });
        }
      }
      if (received.closed) {
        this.readyState = WebSocket.CLOSED;
        return;
      }
    }
  }

  #enqueue(bytes: number, send: () => Promise<unknown>): void {
    this.bufferedAmount += bytes;
    this.#queue = this.#queue
      .then(send)
      .catch((error: unknown) => {
        if (this.readyState === WebSocket.OPEN) {
          this.#emit("error", {
            type: "error",
            target: this,
            message: error instanceof Error ? error.message : String(error),
          });
        }
      })
      .finally(() => {
        this.bufferedAmount -= bytes;
      });
  }

  /** Sends text, or bytes as a binary message. Throws before the connection is open. */
  send(data: string | ArrayBuffer | ArrayBufferView): void {
    if (this.readyState === WebSocket.CONNECTING) {
      throw Object.assign(new Error("the WebSocket is not open yet"), {
        name: "InvalidStateError",
      });
    }
    // A closing or closed socket drops what is sent, as on the web.
    if (this.readyState !== WebSocket.OPEN || this.#id === null) return;
    const id = this.#id;
    if (typeof data === "string") {
      const size = new Utf8Encoder().encode(data).length;
      this.#enqueue(size, () => callAsync("websocket.send", { id, text: data }));
      return;
    }
    const bytes =
      data instanceof ArrayBuffer
        ? new Uint8Array(data)
        : new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
    const binary = toBase64(bytes);
    this.#enqueue(bytes.length, () => callAsync("websocket.send", { id, binary }));
  }

  /**
   * Closes the connection with `code` (1000, or from 3000 to 4999) and a `reason` of up to
   * 123 bytes; the `close` event follows when the server agreed.
   */
  close(code?: number, reason?: string): void {
    if (code !== undefined && code !== 1000 && (code < 3000 || code > 4999)) {
      throw Object.assign(new Error("code must be 1000 or from 3000 to 4999"), {
        name: "InvalidAccessError",
      });
    }
    if (this.readyState === WebSocket.CLOSING || this.readyState === WebSocket.CLOSED) return;
    const asked = { ...(code === undefined ? {} : { code }), ...(reason ? { reason } : {}) };
    if (this.#id === null) {
      this.#closeAsked = asked;
      this.readyState = WebSocket.CLOSING;
      return;
    }
    this.readyState = WebSocket.CLOSING;
    const id = this.#id;
    this.#enqueue(0, () => callAsync("websocket.close", { id, ...asked }));
  }
}
