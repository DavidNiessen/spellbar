import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { Cache, getSystemStats, LocalStorage, showToast } from "./api";
import { type Bridge, installBridge } from "./bridge";
import { fetch } from "./fetch";
import {
  fromBase64,
  toBase64,
  URLPolyfill,
  URLSearchParamsPolyfill,
  Utf8Decoder,
  Utf8Encoder,
} from "./polyfills";

let calls: { method: string; params: Record<string, unknown> }[];
let answer: (method: string, params: Record<string, unknown>) => unknown;

beforeEach(() => {
  calls = [];
  answer = () => null;
  const bridge: Bridge = {
    callSync(method, params) {
      calls.push({ method, params: params as Record<string, unknown> });
      return answer(method, params as Record<string, unknown>);
    },
    async callAsync(method, params) {
      return bridge.callSync(method, params);
    },
    update() {},
    setRenderer() {},
  };
  installBridge(bridge);
});

afterEach(() => installBridge(undefined));

describe("host APIs", () => {
  it("reads the system's load through the host", async () => {
    const reading = {
      timestamp: 1,
      cpu: { usage: 12.5 },
      memory: { used: 4, total: 16 },
      network: null,
    };
    answer = (method) => (method === "system.stats" ? reading : null);
    expect(await getSystemStats()).toEqual(reading);
    expect(calls.at(-1)).toEqual({ method: "system.stats", params: {} });
  });

  it("toasts update in place, once for changes made together", async () => {
    const toast = await showToast({ style: "animated", title: "Loading" });
    toast.style = "success";
    toast.title = "Done";
    await Promise.resolve();
    expect(calls.map((call) => [call.params.id, call.params.style, call.params.title])).toEqual([
      [toast.id, "animated", "Loading"],
      [toast.id, "success", "Done"],
    ]);
  });

  it("local storage and the cache go to the app", async () => {
    answer = (method) => (method === "storage.get" ? 3 : method === "cache.get" ? null : null);
    await LocalStorage.setItem("count", 3);
    expect(await LocalStorage.getItem("count")).toBe(3);
    const cache = new Cache({ namespace: "repos" });
    expect(cache.get("list")).toBeUndefined();
    cache.set("list", "[]");
    expect(calls.map((call) => [call.method, call.params.key])).toEqual([
      ["storage.set", "count"],
      ["storage.get", "count"],
      ["cache.get", "repos/list"],
      ["cache.set", "repos/list"],
    ]);
  });

  it("fetch goes through the app with base64 bodies", async () => {
    answer = () => ({
      url: "https://api.example.com/items",
      status: 200,
      statusText: "OK",
      headers: [["Content-Type", "application/json"]],
      body: toBase64(new Utf8Encoder().encode('{"items":["ä"]}')),
    });
    const response = await fetch("https://api.example.com/items", {
      method: "post",
      headers: { Authorization: "Bearer x" },
      body: "hello",
    });
    expect(calls[0]?.params).toEqual({
      url: "https://api.example.com/items",
      method: "POST",
      headers: [["authorization", "Bearer x"]],
      body: toBase64(new Utf8Encoder().encode("hello")),
    });
    expect(response.ok).toBe(true);
    expect(response.headers.get("content-type")).toBe("application/json");
    expect(await response.json()).toEqual({ items: ["ä"] });
  });
});

describe("polyfills", () => {
  it("encode and decode UTF-8 and base64", () => {
    const text = "Grüße 👋 こんにちは";
    const bytes = new Utf8Encoder().encode(text);
    expect(bytes).toHaveLength(28);
    expect(new Utf8Decoder().decode(bytes)).toBe(text);
    expect(toBase64(new Utf8Encoder().encode("Grüße"))).toBe("R3LDvMOfZQ==");
    expect([...fromBase64(toBase64(bytes))]).toEqual([...bytes]);
  });

  it("parse URLs and query strings", () => {
    const url = new URLPolyfill("https://User@API.example.com:443/a/./b/../c?q=a+b&x=1#top");
    expect(url.hostname).toBe("api.example.com");
    expect(url.port).toBe("");
    expect(url.pathname).toBe("/a/c");
    expect(url.searchParams.get("q")).toBe("a b");
    url.searchParams.set("x", "2");
    expect(url.href).toBe("https://User@api.example.com/a/c?q=a+b&x=2#top");
    expect(new URLPolyfill("../d", "https://example.com/a/b/c").href).toBe(
      "https://example.com/a/d",
    );
    const params = new URLSearchParamsPolyfill({ q: "fish & chips", page: "2" });
    expect(params.toString()).toBe("q=fish+%26+chips&page=2");
    expect(() => new URLPolyfill("not a url")).toThrow(TypeError);
  });
});
