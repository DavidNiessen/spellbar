// Built from src/ by @spellbar/cli; do not edit.

// src/echo-chat.tsx
import { Action, ActionPanel, List, WebSocket } from "@spellbar/api";
import { useEffect, useRef, useState } from "react";
import { jsx, jsxs } from "react/jsx-runtime";
var SERVER = "wss://echo.websocket.org";
function EchoChat() {
  const [lines, setLines] = useState([]);
  const [text, setText] = useState("");
  const [open, setOpen] = useState(false);
  const socket = useRef(null);
  const next = useRef(0);
  useEffect(() => {
    const add = (from, line) => setLines((current) => [{ id: next.current++, from, text: line }, ...current]);
    const connection = new WebSocket(SERVER);
    socket.current = connection;
    connection.onopen = () => {
      setOpen(true);
      add("status", "Connected");
    };
    connection.onmessage = (event) => {
      if (typeof event.data === "string") add("server", event.data);
    };
    connection.onerror = (event) => add("status", `Error: ${event.message}`);
    connection.onclose = () => {
      setOpen(false);
      add("status", "Disconnected");
    };
    return () => connection.close();
  }, []);
  function send() {
    const message = text.trim();
    if (!message || !socket.current || !open) return;
    socket.current.send(message);
    setLines((current) => [{ id: next.current++, from: "you", text: message }, ...current]);
  }
  const sendAction = /* @__PURE__ */ jsx(Action, { title: "Send", onAction: send });
  return /* @__PURE__ */ jsx(
    List,
    {
      isLoading: !open && lines.length === 0,
      onSearchTextChange: setText,
      searchBarPlaceholder: open ? "Type a message and press ↵" : "Connecting…",
      filtering: false,
      actions: /* @__PURE__ */ jsx(ActionPanel, { children: sendAction }),
      children: lines.map((line) => /* @__PURE__ */ jsx(
        List.Item,
        {
          id: String(line.id),
          title: line.text,
          ...line.from === "status" ? {} : { subtitle: line.from === "you" ? "You" : "Server" },
          actions: /* @__PURE__ */ jsxs(ActionPanel, { children: [
            sendAction,
            /* @__PURE__ */ jsx(Action.Copy, { title: "Copy Message", content: line.text })
          ] })
        },
        line.id
      ))
    }
  );
}
export {
  SERVER,
  EchoChat as default
};
