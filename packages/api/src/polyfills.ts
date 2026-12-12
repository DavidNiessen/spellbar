/**
 * Web APIs the plugin runtime lacks: `TextEncoder`, `TextDecoder` (UTF-8), `URL`,
 * `URLSearchParams`, `atob` and `btoa`. Installed only where missing, so Node (tests) keeps
 * its own.
 */

class Utf8Encoder {
  readonly encoding = "utf-8";

  encode(input = ""): Uint8Array {
    const bytes: number[] = [];
    for (const char of String(input)) {
      const code = char.codePointAt(0) ?? 0;
      if (code < 0x80) bytes.push(code);
      else if (code < 0x800) bytes.push(0xc0 | (code >> 6), 0x80 | (code & 63));
      else if (code < 0x10000) {
        bytes.push(0xe0 | (code >> 12), 0x80 | ((code >> 6) & 63), 0x80 | (code & 63));
      } else {
        bytes.push(
          0xf0 | (code >> 18),
          0x80 | ((code >> 12) & 63),
          0x80 | ((code >> 6) & 63),
          0x80 | (code & 63),
        );
      }
    }
    return Uint8Array.from(bytes);
  }
}

class Utf8Decoder {
  readonly encoding = "utf-8";

  decode(input?: ArrayBuffer | ArrayBufferView): string {
    if (!input) return "";
    const bytes =
      input instanceof ArrayBuffer
        ? new Uint8Array(input)
        : new Uint8Array(input.buffer, input.byteOffset, input.byteLength);
    let out = "";
    let i = 0;
    while (i < bytes.length) {
      const byte = bytes[i++] ?? 0;
      let code = 0xfffd;
      const next = () => (bytes[i++] ?? 0) & 63;
      if (byte < 0x80) code = byte;
      else if (byte >= 0xc0 && byte < 0xe0 && i < bytes.length) code = ((byte & 31) << 6) | next();
      else if (byte >= 0xe0 && byte < 0xf0 && i + 1 < bytes.length) {
        code = ((byte & 15) << 12) | (next() << 6);
        code |= next();
      } else if (byte >= 0xf0 && i + 2 < bytes.length) {
        code = ((byte & 7) << 18) | (next() << 12);
        code |= next() << 6;
        code |= next();
      }
      out += String.fromCodePoint(code > 0x10ffff ? 0xfffd : code);
    }
    return out;
  }
}

const BASE64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/** Bytes as base64. */
export function toBase64(bytes: Uint8Array): string {
  let out = "";
  for (let i = 0; i < bytes.length; i += 3) {
    const [a = 0, b = 0, c = 0] = [bytes[i], bytes[i + 1], bytes[i + 2]];
    const triple = (a << 16) | (b << 8) | c;
    out += BASE64[(triple >> 18) & 63];
    out += BASE64[(triple >> 12) & 63];
    out += i + 1 < bytes.length ? BASE64[(triple >> 6) & 63] : "=";
    out += i + 2 < bytes.length ? BASE64[triple & 63] : "=";
  }
  return out;
}

/** Base64 as bytes. */
export function fromBase64(text: string): Uint8Array {
  const clean = text.replace(/[^A-Za-z0-9+/]/g, "");
  const bytes: number[] = [];
  for (let i = 0; i < clean.length; i += 4) {
    const values = [0, 1, 2, 3].map((k) => BASE64.indexOf(clean[i + k] ?? "A"));
    const triple =
      ((values[0] ?? 0) << 18) |
      ((values[1] ?? 0) << 12) |
      ((values[2] ?? 0) << 6) |
      (values[3] ?? 0);
    bytes.push((triple >> 16) & 255);
    if (i + 2 < clean.length) bytes.push((triple >> 8) & 255);
    if (i + 3 < clean.length) bytes.push(triple & 255);
  }
  return Uint8Array.from(bytes);
}

const encodeComponent = (text: string) =>
  encodeURIComponent(text)
    .replace(/%20/g, "+")
    .replace(/[!'()~]/g, (c) => `%${c.charCodeAt(0).toString(16).toUpperCase()}`);
const decodeComponent = (text: string) => decodeURIComponent(text.replace(/\+/g, " "));

class SearchParams {
  #pairs: [string, string][] = [];
  #onChange: (() => void) | undefined;

  constructor(
    init?: string | Record<string, string> | Iterable<[string, string]>,
    onChange?: () => void,
  ) {
    if (typeof init === "string") this.#parse(init);
    else if (init && Symbol.iterator in Object(init)) {
      for (const [key, value] of init as Iterable<[string, string]>) {
        this.#pairs.push([String(key), String(value)]);
      }
    } else if (init) {
      for (const [key, value] of Object.entries(init)) this.#pairs.push([key, String(value)]);
    }
    this.#onChange = onChange;
  }

  #parse(text: string) {
    this.#pairs = [];
    for (const part of text.replace(/^\?/, "").split("&")) {
      if (!part) continue;
      const index = part.indexOf("=");
      const key = index < 0 ? part : part.slice(0, index);
      const value = index < 0 ? "" : part.slice(index + 1);
      this.#pairs.push([decodeComponent(key), decodeComponent(value)]);
    }
  }

  /** @internal */
  _reset(text: string) {
    this.#parse(text);
  }

  get size() {
    return this.#pairs.length;
  }
  append(key: string, value: string) {
    this.#pairs.push([String(key), String(value)]);
    this.#onChange?.();
  }
  delete(key: string) {
    this.#pairs = this.#pairs.filter(([k]) => k !== key);
    this.#onChange?.();
  }
  get(key: string): string | null {
    return this.#pairs.find(([k]) => k === key)?.[1] ?? null;
  }
  getAll(key: string): string[] {
    return this.#pairs.filter(([k]) => k === key).map(([, v]) => v);
  }
  has(key: string) {
    return this.#pairs.some(([k]) => k === key);
  }
  set(key: string, value: string) {
    const index = this.#pairs.findIndex(([k]) => k === key);
    this.#pairs = this.#pairs.filter(([k], i) => k !== key || i === index);
    if (index < 0) this.#pairs.push([key, String(value)]);
    else this.#pairs[index] = [key, String(value)];
    this.#onChange?.();
  }
  sort() {
    this.#pairs.sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
    this.#onChange?.();
  }
  forEach(callback: (value: string, key: string, params: SearchParams) => void) {
    for (const [key, value] of this.#pairs) callback(value, key, this);
  }
  keys() {
    return this.#pairs.map(([k]) => k)[Symbol.iterator]();
  }
  values() {
    return this.#pairs.map(([, v]) => v)[Symbol.iterator]();
  }
  entries() {
    return this.#pairs.map(([k, v]) => [k, v] as [string, string])[Symbol.iterator]();
  }
  [Symbol.iterator]() {
    return this.entries();
  }
  toString() {
    return this.#pairs.map(([k, v]) => `${encodeComponent(k)}=${encodeComponent(v)}`).join("&");
  }
}

const URL_PATTERN =
  /^([a-zA-Z][a-zA-Z0-9+.-]*:)(?:\/\/(?:([^:@/]*)(?::([^@/]*))?@)?([^:/?#]*)(?::(\d+))?)?([^?#]*)(\?[^#]*)?(#.*)?$/;
const DEFAULT_PORTS: Record<string, string> = {
  "http:": "80",
  "https:": "443",
  "ws:": "80",
  "wss:": "443",
};

class SimpleUrl {
  protocol = "";
  username = "";
  password = "";
  hostname = "";
  port = "";
  pathname = "/";
  hash = "";
  readonly searchParams: SearchParams;
  #search = "";

  constructor(input: string | SimpleUrl, base?: string | SimpleUrl) {
    let text = String(input).trim();
    if (base !== undefined && !/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(text)) {
      const parent = new SimpleUrl(base);
      if (text.startsWith("//")) text = `${parent.protocol}${text}`;
      else if (text.startsWith("/")) text = `${parent.origin}${text}`;
      else if (text.startsWith("?")) text = `${parent.origin}${parent.pathname}${text}`;
      else if (text.startsWith("#"))
        text = `${parent.origin}${parent.pathname}${parent.search}${text}`;
      else text = `${parent.origin}${parent.pathname.replace(/[^/]*$/, "")}${text}`;
    }
    const match = URL_PATTERN.exec(text);
    if (!match) throw new TypeError(`Invalid URL: ${text}`);
    const [
      ,
      protocol = "",
      username = "",
      password = "",
      hostname = "",
      port = "",
      path = "",
      search = "",
      hash = "",
    ] = match;
    this.protocol = protocol.toLowerCase();
    this.username = username;
    this.password = password;
    this.hostname = hostname.toLowerCase();
    this.port = port === DEFAULT_PORTS[this.protocol] ? "" : port;
    this.pathname = normalizePath(path || (hostname ? "/" : ""));
    this.#search = search === "?" ? "" : search;
    this.hash = hash === "#" ? "" : hash;
    this.searchParams = new SearchParams(this.#search, () => {
      const query = this.searchParams.toString();
      this.#search = query ? `?${query}` : "";
    });
  }

  get search() {
    return this.#search;
  }
  set search(value: string) {
    const text = String(value);
    this.#search = text && !text.startsWith("?") ? `?${text}` : text === "?" ? "" : text;
    this.searchParams._reset(this.#search);
  }
  get host() {
    return this.port ? `${this.hostname}:${this.port}` : this.hostname;
  }
  get origin() {
    return `${this.protocol}//${this.host}`;
  }
  get href() {
    const auth = this.username
      ? `${this.username}${this.password ? `:${this.password}` : ""}@`
      : "";
    const slashes = this.hostname || this.protocol.startsWith("http") ? "//" : "";
    return `${this.protocol}${slashes}${auth}${this.host}${this.pathname}${this.#search}${this.hash}`;
  }
  toString() {
    return this.href;
  }
  toJSON() {
    return this.href;
  }
}

function normalizePath(path: string): string {
  if (!path.startsWith("/")) return path;
  const out: string[] = [];
  for (const segment of path.split("/").slice(1)) {
    if (segment === "..") out.pop();
    else if (segment !== ".") out.push(segment);
  }
  return `/${out.join("/")}`;
}

/** Installs what is missing. */
export function installPolyfills(target: Record<string, unknown> = globalThis as never): void {
  target.TextEncoder ??= Utf8Encoder;
  target.TextDecoder ??= Utf8Decoder;
  target.URLSearchParams ??= SearchParams;
  target.URL ??= SimpleUrl;
  target.btoa ??= (text: string) =>
    toBase64(Uint8Array.from(String(text), (char) => char.charCodeAt(0) & 255));
  target.atob ??= (text: string) => String.fromCharCode(...fromBase64(String(text)));
}

export {
  SearchParams as URLSearchParamsPolyfill,
  SimpleUrl as URLPolyfill,
  Utf8Decoder,
  Utf8Encoder,
};
