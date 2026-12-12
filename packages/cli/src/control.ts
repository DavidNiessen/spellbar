/**
 * The running app's control socket, which the app's own `spellbar` command line uses too: a
 * Unix domain socket of the current user (a named pipe on Windows) carrying newline-delimited
 * JSON. `dev` opens a `develop` session on it: the app loads the plugin folder until the
 * connection closes, reloads it on request and sends what the plugin logs.
 */

import { createConnection, type Socket } from "node:net";
import { tmpdir, userInfo } from "node:os";
import { isAbsolute, join } from "node:path";
import { SLUG } from "./brand";

/** The version of the control messages this tool speaks. */
export const CONTROL_VERSION = 1;

/** Where the app listens for the current user, as the app computes it. */
export function controlEndpoint(
  env: NodeJS.ProcessEnv = process.env,
  platform: NodeJS.Platform = process.platform,
): string {
  if (platform === "win32") {
    const user = [...(env.USERNAME ?? "")]
      .map((char) => (/[\p{L}\p{N}]/u.test(char) ? char : "_"))
      .join("");
    return `\\\\.\\pipe\\${SLUG}-control-${user}`;
  }
  const runtime = env.XDG_RUNTIME_DIR;
  const folder =
    runtime && isAbsolute(runtime)
      ? join(runtime, SLUG)
      : join(env.TMPDIR || tmpdir(), `${SLUG}-${userInfo().uid}`);
  return join(folder, "control.sock");
}

/** A command of a development plugin. */
export interface DevCommand {
  name: string;
  title: string;
  mode: string;
}

/** What the app reports about a development folder. */
export interface DevStatus {
  plugin: { id: string; name: string; version: string; commands: DevCommand[] } | null;
  problems: string[];
  /** Open views that rendered again after a reload. */
  rendered: number;
  /** Open views that could not and were closed. */
  closed: number;
}

/** A line the plugin logged, or a failure of a command. */
export interface PluginLog {
  plugin: string;
  level: string;
  message: string;
}

type ServerMessage =
  | { type: "status"; status: DevStatus }
  | { type: "log"; log: PluginLog }
  | { type: "failed"; message: string };

/** Why the app could not be reached. */
export class NotRunningError extends Error {}

/** A `develop` session with the running app. */
export class DevSession {
  /** Called with each status: the first, then one per reload. */
  onStatus: (status: DevStatus) => void = () => {};
  /** Called with each line the plugin logs. */
  onLog: (log: PluginLog) => void = () => {};
  /** Called once when the app ends the session (it quit) or the connection fails. */
  onClose: (error: Error | null) => void = () => {};

  private buffer = "";
  private closed = false;

  private constructor(private readonly socket: Socket) {}

  /**
   * Connects to the app at `endpoint` and loads the plugin in `folder` (absolute). Resolves
   * with the session and the first status; rejects with {@link NotRunningError} when nothing
   * listens, or with the app's reason.
   */
  static open(
    endpoint: string,
    folder: string,
  ): Promise<{ session: DevSession; status: DevStatus }> {
    return new Promise((resolve, reject) => {
      const socket = createConnection(endpoint);
      const session = new DevSession(socket);
      let settled = false;
      const fail = (error: Error): void => {
        if (settled) return;
        settled = true;
        socket.destroy();
        reject(error);
      };
      socket.setEncoding("utf8");
      socket.once("connect", () => {
        socket.write(
          `${JSON.stringify({ version: CONTROL_VERSION, message: { type: "develop", folder } })}\n`,
        );
      });
      socket.on("error", (error: NodeJS.ErrnoException) => {
        if (!settled) {
          fail(
            ["ENOENT", "ECONNREFUSED", "EPIPE"].includes(error.code ?? "")
              ? new NotRunningError("the app is not running")
              : error,
          );
        } else session.finish(error);
      });
      socket.on("close", () => {
        if (!settled) fail(new NotRunningError("the app closed the connection"));
        else session.finish(null);
      });
      let paused = false;
      const drain = (): void => {
        let newline = session.buffer.indexOf("\n");
        while (newline >= 0 && !paused) {
          const line = session.buffer.slice(0, newline);
          session.buffer = session.buffer.slice(newline + 1);
          newline = session.buffer.indexOf("\n");
          let message: ServerMessage;
          try {
            message = JSON.parse(line) as ServerMessage;
          } catch {
            continue;
          }
          if (settled) {
            if (message.type === "status") session.onStatus(message.status);
            else if (message.type === "log") session.onLog(message.log);
            continue;
          }
          settled = true;
          if (message.type === "status") {
            resolve({ session, status: message.status });
            // Lines that came with the first status wait until the caller set its handlers.
            paused = true;
            setImmediate(() => {
              paused = false;
              drain();
            });
          } else {
            socket.destroy();
            reject(
              new Error(
                message.type === "failed"
                  ? message.message.startsWith("unreadable request")
                    ? "this version of the app cannot load development plugins; update it"
                    : message.message
                  : "unexpected answer from the app",
              ),
            );
          }
        }
      };
      socket.on("data", (chunk: string) => {
        session.buffer += chunk;
        drain();
      });
    });
  }

  /** Asks the app to load the plugin again; the answer arrives at {@link onStatus}. */
  reload(): void {
    if (!this.closed) this.socket.write(`${JSON.stringify({ type: "reload" })}\n`);
  }

  /** Ends the session: the app unloads the plugin. */
  close(): void {
    this.closed = true;
    this.socket.end();
  }

  private finish(error: Error | null): void {
    if (this.closed) return;
    this.closed = true;
    this.onClose(error);
  }
}
