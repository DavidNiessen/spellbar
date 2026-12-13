/**
 * `fetch` for plugins. The request is made by the app, not the plugin host, and only to
 * hosts the plugin's `network` capability lists; any other host rejects with
 * `PermissionDenied`. Bodies travel as base64.
 */

import { callAsync } from "./bridge";
import { fromBase64, toBase64, Utf8Decoder, Utf8Encoder } from "./polyfills";

export type HeadersInit = Headers | Record<string, string> | Iterable<[string, string]>;

/** HTTP headers; names are compared without case. */
export class Headers {
  #map = new Map<string, [string, string]>();

  constructor(init?: HeadersInit) {
    if (init instanceof Headers) {
      for (const [key, value] of init) this.append(key, value);
    } else if (init && Symbol.iterator in Object(init)) {
      for (const [key, value] of init as Iterable<[string, string]>) this.append(key, value);
    } else if (init) {
      for (const [key, value] of Object.entries(init)) this.append(key, value);
    }
  }

  append(name: string, value: string): void {
    const key = name.toLowerCase();
    const existing = this.#map.get(key);
    this.#map.set(key, [
      existing?.[0] ?? name,
      existing ? `${existing[1]}, ${value}` : String(value),
    ]);
  }
  set(name: string, value: string): void {
    this.#map.set(name.toLowerCase(), [name, String(value)]);
  }
  get(name: string): string | null {
    return this.#map.get(name.toLowerCase())?.[1] ?? null;
  }
  has(name: string): boolean {
    return this.#map.has(name.toLowerCase());
  }
  delete(name: string): void {
    this.#map.delete(name.toLowerCase());
  }
  forEach(callback: (value: string, name: string) => void): void {
    for (const [name, [, value]] of this.#map) callback(value, name);
  }
  *entries(): IterableIterator<[string, string]> {
    for (const [name, [, value]] of this.#map) yield [name, value];
  }
  [Symbol.iterator](): IterableIterator<[string, string]> {
    return this.entries();
  }
}

/** Options of {@link fetch}. */
export interface RequestInit {
  method?: string;
  headers?: HeadersInit;
  body?: string | Uint8Array | ArrayBuffer | URLSearchParams | null;
}

/** A response of {@link fetch}; its body is read in full before it resolves. */
export class Response {
  readonly ok: boolean;
  readonly headers: Headers;
  #body: Uint8Array;
  #used = false;

  constructor(
    body: Uint8Array,
    readonly status: number,
    readonly statusText: string,
    headers: Headers,
    readonly url: string,
  ) {
    this.#body = body;
    this.ok = status >= 200 && status < 300;
    this.headers = headers;
  }

  get bodyUsed(): boolean {
    return this.#used;
  }

  #take(): Uint8Array {
    if (this.#used) throw new TypeError("the body was read already");
    this.#used = true;
    return this.#body;
  }

  async arrayBuffer(): Promise<ArrayBuffer> {
    const bytes = this.#take();
    return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
  }
  async text(): Promise<string> {
    return new Utf8Decoder().decode(this.#take());
  }
  async json(): Promise<unknown> {
    return JSON.parse(await this.text());
  }
}

interface Reply {
  url: string;
  status: number;
  statusText: string;
  headers: [string, string][];
  body: string;
}

function bodyBytes(body: RequestInit["body"]): Uint8Array | null {
  if (body === undefined || body === null) return null;
  if (typeof body === "string") return new Utf8Encoder().encode(body);
  if (body instanceof Uint8Array) return body;
  if (body instanceof ArrayBuffer) return new Uint8Array(body);
  return new Utf8Encoder().encode(String(body));
}

/** Makes an HTTP(S) request through the app; needs the `network` capability for the host. */
export async function fetch(
  input: string | { toString(): string },
  init: RequestInit = {},
): Promise<Response> {
  const headers = new Headers(init.headers);
  if (
    init.body !== undefined &&
    init.body !== null &&
    typeof init.body === "object" &&
    !(init.body instanceof Uint8Array) &&
    !(init.body instanceof ArrayBuffer) &&
    !headers.has("content-type")
  ) {
    headers.set("content-type", "application/x-www-form-urlencoded;charset=UTF-8");
  }
  const bytes = bodyBytes(init.body);
  const reply = (await callAsync("fetch", {
    url: String(input),
    method: (init.method ?? "GET").toUpperCase(),
    headers: [...headers],
    ...(bytes ? { body: toBase64(bytes) } : {}),
  })) as Reply;
  return new Response(
    fromBase64(reply.body),
    reply.status,
    reply.statusText,
    new Headers(reply.headers),
    reply.url,
  );
}
