// "Echo Chat": a WebSocket kept open while the view shows. What you type in the search field
// is sent with ↵; the echo server sends it back.
import { Action, ActionPanel, List, WebSocket } from "@spellbar/api";
import { useEffect, useRef, useState } from "react";

export const SERVER = "wss://echo.websocket.org";

interface Line {
  id: number;
  from: "you" | "server" | "status";
  text: string;
}

export default function EchoChat() {
  const [lines, setLines] = useState<Line[]>([]);
  const [text, setText] = useState("");
  const [open, setOpen] = useState(false);
  const socket = useRef<WebSocket | null>(null);
  const next = useRef(0);

  useEffect(() => {
    const add = (from: Line["from"], line: string) =>
      setLines((current) => [{ id: next.current++, from, text: line }, ...current]);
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

  const sendAction = <Action title="Send" onAction={send} />;

  return (
    <List
      isLoading={!open && lines.length === 0}
      onSearchTextChange={setText}
      searchBarPlaceholder={open ? "Type a message and press ↵" : "Connecting…"}
      filtering={false}
      actions={<ActionPanel>{sendAction}</ActionPanel>}
    >
      {lines.map((line) => (
        <List.Item
          key={line.id}
          id={String(line.id)}
          title={line.text}
          {...(line.from === "status" ? {} : { subtitle: line.from === "you" ? "You" : "Server" })}
          actions={
            <ActionPanel>
              {sendAction}
              <Action.Copy title="Copy Message" content={line.text} />
            </ActionPanel>
          }
        />
      ))}
    </List>
  );
}
