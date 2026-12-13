import { cleanup, render, settle } from "@spellbar/api/testing";
import { afterEach, expect, test } from "vitest";
import EchoChat, { SERVER } from "./echo-chat";

afterEach(cleanup);

test("sends what was typed and lists the echo", async () => {
  const { view, host } = await render(EchoChat, {
    webSocket: (url) => {
      expect(url).toBe(SERVER);
      return { onMessage: (data, reply) => reply(data) };
    },
  });
  await settle(5);
  await view.search("hello there");
  await view.action("Send");
  await settle(10);
  expect(view.findAll("list-item").map((row) => [row.props.title, row.props.subtitle])).toEqual([
    ["hello there", "Server"],
    ["hello there", "You"],
    ["Connected", undefined],
  ]);
  expect(host.connections.sent).toEqual(["hello there"]);
});
