import { afterEach, describe, expect, it } from "vitest";
import { AI, useAI } from "./ai";
import { Detail } from "./components";
import { OAuthClient, type OAuthTokens } from "./oauth";
import { cleanup, render, run, settle } from "./testing";
import { type CloseEvent, type MessageEvent, WebSocket } from "./websocket";

afterEach(cleanup);

function Summary() {
  const { data, isLoading } = useAI("Summarise", { system: "Be brief." });
  return <Detail markdown={data} isLoading={isLoading} />;
}

const github = () =>
  new OAuthClient({
    provider: "github.com",
    authorizeUrl: "https://github.com/login/oauth/authorize",
    tokenUrl: "https://github.com/login/oauth/access_token",
    clientId: "client",
    scope: ["repo", "read:user"],
  });

const tokens = (accessToken: string): OAuthTokens => ({
  accessToken,
  refreshToken: null,
  expiresAt: null,
  scope: "repo",
  tokenType: "bearer",
  idToken: null,
});

describe("WebSocket", () => {
  it("opens, sends in order, receives text and bytes, and closes", async () => {
    const heard: (string | ArrayBuffer)[] = [];
    let closed: CloseEvent | undefined;
    const host = await run(
      async () => {
        const socket = new WebSocket("wss://chat.example.com/live", "chat");
        expect(socket.readyState).toBe(WebSocket.CONNECTING);
        expect(() => socket.send("too early")).toThrow("not open");
        await new Promise<void>((resolve) => {
          socket.onopen = () => resolve();
        });
        expect(socket.protocol).toBe("chat");
        socket.addEventListener("message", (event: MessageEvent) => heard.push(event.data));
        socket.onclose = (event) => {
          closed = event;
        };
        socket.send("one");
        socket.send("two");
        socket.send(new Uint8Array([104, 105]));
        await settle(10);
        socket.send("bye");
        await settle(10);
      },
      {
        webSocket: (url, protocols) => {
          expect(url).toBe("wss://chat.example.com/live");
          expect(protocols).toEqual(["chat"]);
          return {
            greeting: ["welcome"],
            onMessage(data, reply, close) {
              if (data === "bye") close(1000, "see you");
              else reply(typeof data === "string" ? data.toUpperCase() : data);
            },
          };
        },
      },
    );
    expect(heard.slice(0, 3)).toEqual(["welcome", "ONE", "TWO"]);
    expect(new Uint8Array(heard[3] as ArrayBuffer)).toEqual(new Uint8Array([104, 105]));
    expect(host.connections.sent.slice(0, 2)).toEqual(["one", "two"]);
    expect(closed).toMatchObject({ code: 1000, reason: "see you", wasClean: true });
  });

  it("fails with an error and a close event when the app refuses", async () => {
    const events: string[] = [];
    await run(async () => {
      const socket = new WebSocket("wss://elsewhere.example.org");
      socket.onerror = (event) => events.push(`error: ${event.message}`);
      socket.onclose = (event) => events.push(`close ${event.code}`);
      await settle();
      expect(socket.readyState).toBe(WebSocket.CLOSED);
    });
    expect(events).toEqual(["error: no server at wss://elsewhere.example.org", "close 1006"]);
  });

  it("refuses close codes the protocol reserves", async () => {
    await run(
      async () => {
        const socket = new WebSocket("wss://chat.example.com");
        expect(() => socket.close(1006)).toThrow("1000 or from 3000");
        socket.close(4000, "done");
        expect(socket.readyState).toBe(WebSocket.CLOSING);
        await settle();
      },
      { webSocket: () => ({}) },
    );
  });
});

describe("OAuthClient", () => {
  it("signs in once, then uses the stored tokens until signed out", async () => {
    const signIns: string[] = [];
    const host = await run(
      async () => {
        const client = github();
        expect(await client.tokens()).toBeNull();
        expect(await client.accessToken()).toBe("first");
        expect(await client.accessToken()).toBe("first");
        await client.signOut();
        expect(await client.tokens()).toBeNull();
      },
      {
        oauthSignIn: (provider) => {
          signIns.push(provider);
          return tokens("first");
        },
      },
    );
    expect(signIns).toEqual(["github.com"]);
    const asked = host.calls.find((call) => call.method === "oauth.authorize");
    expect(asked?.params.client).toMatchObject({
      provider: "github.com",
      clientId: "client",
      scope: "repo read:user",
    });
  });

  it("reports a cancelled sign-in", async () => {
    await expect(
      run(async () => {
        await github().authorize();
      }),
    ).rejects.toThrow("cancelled");
  });
});

describe("AI", () => {
  it("asks for a whole answer or streams it", async () => {
    const pieces: string[] = [];
    const host = await run(
      async () => {
        expect(await AI.ask("Say hello", { creativity: 0 })).toBe("Hello there");
        for await (const piece of AI.stream("Count")) pieces.push(piece);
      },
      { ai: (prompt) => (prompt === "Count" ? ["one ", "two ", "three"] : ["Hello", " there"]) },
    );
    expect(pieces).toEqual(["one ", "two ", "three"]);
    expect(host.connections.prompts).toEqual(["Say hello", "Count"]);
    expect(host.calls.find((call) => call.method === "ai.ask")?.params).toEqual({
      prompt: "Say hello",
      creativity: 0,
    });
  });

  it("stops an answer the plugin stopped reading", async () => {
    const host = await run(
      async () => {
        for await (const piece of AI.stream("Long")) {
          expect(piece).toBe("a");
          break;
        }
      },
      { ai: () => ["a", "b", "c"] },
    );
    expect(host.calls.map((call) => call.method)).toContain("ai.cancel");
  });

  it("fails when AI is off", async () => {
    await expect(run(() => AI.ask("Hi"))).rejects.toThrow("AI is turned off");
  });

  it("useAI renders the answer as it arrives", async () => {
    const { view } = await render(Summary, { ai: () => ["Short", " and", " sweet."] });
    await settle(10);
    expect(view.find("detail")?.props).toMatchObject({
      markdown: "Short and sweet.",
      isLoading: false,
    });
  });
});
