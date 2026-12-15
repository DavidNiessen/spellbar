import { Tag } from "@spellbar/ui";
import { type KeyboardEvent, useCallback, useEffect, useId, useState } from "react";
import { errorMessage } from "../../ipc/backend";
import { useSettings } from "../context";
import {
  Button,
  ConfirmDialog,
  NumberField,
  Path,
  rowAnchor,
  Section,
  Select,
  SettingRow,
  Switch,
} from "../controls";
import type { McpServerConfig, McpServerStatus, McpState } from "../types";
import styles from "./AiPage.module.css";
import pageStyles from "./pages.module.css";

/** `KEY=value` lines (or `Name: value` with `separator` ":") as a map; blank lines skipped. */
export function parsePairs(text: string, separator: "=" | ":"): Record<string, string> {
  const pairs: Record<string, string> = {};
  for (const line of text.split("\n")) {
    const at = line.indexOf(separator);
    if (at <= 0) continue;
    const key = line.slice(0, at).trim();
    if (key) pairs[key] = line.slice(at + 1).trim();
  }
  return pairs;
}

/** A map as lines, the other way round from `parsePairs`. */
export function formatPairs(pairs: Record<string, string>, separator: "=" | ":"): string {
  const glue = separator === ":" ? ": " : "=";
  return Object.entries(pairs)
    .map(([key, value]) => `${key}${glue}${value}`)
    .join("\n");
}

/** One line about how a server is reached. */
export function transportSummary(config: McpServerConfig): string {
  const transport = config.transport;
  if (transport.kind === "http") return transport.url;
  return [transport.command, ...transport.args].join(" ");
}

/** Where a server stands, in words. */
export function serverStatusText(server: McpServerStatus): string {
  switch (server.state) {
    case "off":
      return "Off";
    case "connecting":
      return "Connecting…";
    case "ready":
      return `Connected · ${server.tools.length} ${server.tools.length === 1 ? "tool" : "tools"}`;
    case "failed":
      return server.error ?? "Could not connect";
  }
}

interface Draft {
  original: string | null;
  name: string;
  kind: "stdio" | "http";
  command: string;
  args: string;
  env: string;
  url: string;
  headers: string;
}

const EMPTY_DRAFT: Draft = {
  original: null,
  name: "",
  kind: "stdio",
  command: "",
  args: "",
  env: "",
  url: "",
  headers: "",
};

function draftOf(config: McpServerConfig): Draft {
  const transport = config.transport;
  return {
    original: config.name,
    name: config.name,
    kind: transport.kind,
    command: transport.kind === "stdio" ? transport.command : "",
    args: transport.kind === "stdio" ? transport.args.join("\n") : "",
    env: transport.kind === "stdio" ? formatPairs(transport.env, "=") : "",
    url: transport.kind === "http" ? transport.url : "",
    headers: transport.kind === "http" ? formatPairs(transport.headers, ":") : "",
  };
}

function configOf(draft: Draft, enabled: boolean): McpServerConfig {
  return {
    name: draft.name.trim(),
    enabled,
    transport:
      draft.kind === "stdio"
        ? {
            kind: "stdio",
            command: draft.command.trim(),
            args: draft.args
              .split("\n")
              .map((arg) => arg.trim())
              .filter(Boolean),
            env: parsePairs(draft.env, "="),
          }
        : { kind: "http", url: draft.url.trim(), headers: parsePairs(draft.headers, ":") },
  };
}

const KINDS = [
  { value: "stdio", label: "Program (stdio)" },
  { value: "http", label: "URL (Streamable HTTP)" },
] as const;

/** Settings › AI › MCP: the servers whose tools the model may call, and Spellbar's own. */
export function McpSettings() {
  const { backend } = useSettings();
  const [state, setState] = useState<McpState | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [removing, setRemoving] = useState<string | null>(null);

  const load = useCallback(() => {
    backend
      .mcpState()
      .then(setState)
      .catch((error: unknown) => setProblem(errorMessage(error)));
  }, [backend]);
  useEffect(() => {
    load();
    return backend.onAiChanged(load);
  }, [backend, load]);

  const run = (work: () => Promise<McpState>, after?: () => void) => {
    setProblem(null);
    work()
      .then((next) => {
        setState(next);
        after?.();
      })
      .catch((error: unknown) => setProblem(errorMessage(error)));
  };

  if (!state) return null;
  const enabledOf = (name: string | null) =>
    state.servers.find((server) => server.config.name === name)?.config.enabled ?? true;

  return (
    <>
      <Section
        title="MCP Servers"
        description="Tools from Model Context Protocol servers, offered to the model in chat. A program runs on this computer with your permissions; a URL receives what the model sends it. Their tools ask before each call until you change it under Tools."
      >
        <div id={rowAnchor("mcp-servers")}>
          {state.servers.map((server) => (
            <McpServerRow
              key={server.config.name}
              server={server}
              onToggle={(enabled) =>
                run(() => backend.setMcpServerEnabled(server.config.name, enabled))
              }
              onEdit={() => {
                setProblem(null);
                setDraft(draftOf(server.config));
              }}
              onReconnect={() => run(() => backend.reconnectMcpServer(server.config.name))}
              onRemove={() => setRemoving(server.config.name)}
            />
          ))}
          {problem && !draft && (
            <p className={pageStyles.problemLine} role="alert">
              {problem}
            </p>
          )}
          {draft ? (
            <ServerEditor
              draft={draft}
              problem={problem}
              onChange={setDraft}
              onCancel={() => {
                setDraft(null);
                setProblem(null);
              }}
              onSave={() =>
                run(
                  () =>
                    backend.saveMcpServer(
                      draft.original,
                      configOf(draft, enabledOf(draft.original)),
                    ),
                  () => setDraft(null),
                )
              }
            />
          ) : (
            <div className={styles.modelsFooter}>
              {state.servers.length === 0 && (
                <span className={pageStyles.hint}>No servers yet.</span>
              )}
              <Button
                variant="primary"
                onClick={() => {
                  setProblem(null);
                  setDraft({ ...EMPTY_DRAFT });
                }}
              >
                Add Server
              </Button>
            </div>
          )}
        </div>
      </Section>
      <LocalServerSection state={state} run={run} />
      {removing && (
        <ConfirmDialog
          title={`Remove “${removing}”?`}
          message="Spellbar disconnects from it and the model no longer sees its tools."
          confirmLabel="Remove"
          destructive
          onCancel={() => setRemoving(null)}
          onConfirm={() => {
            const name = removing;
            setRemoving(null);
            run(() => backend.removeMcpServer(name));
          }}
        />
      )}
    </>
  );
}

function McpServerRow({
  server,
  onToggle,
  onEdit,
  onReconnect,
  onRemove,
}: {
  server: McpServerStatus;
  onToggle(enabled: boolean): void;
  onEdit(): void;
  onReconnect(): void;
  onRemove(): void;
}) {
  const name = server.config.name;
  return (
    <div className={styles.command} id={`mcp-server-${name}`}>
      <Switch label={`Use ${name}`} checked={server.config.enabled} onChange={onToggle} />
      <div className={styles.modelText}>
        <span className={styles.commandName}>
          {name} <Tag>{server.config.transport.kind === "http" ? "URL" : "Program"}</Tag>
        </span>
        <span className={styles.commandPrompt}>{transportSummary(server.config)}</span>
        <span
          className={server.state === "failed" ? pageStyles.rowProblem : styles.toolCapabilities}
          role={server.state === "failed" ? "alert" : undefined}
        >
          {serverStatusText(server)}
        </span>
        {server.tools.length > 0 && (
          <span className={styles.toolCapabilities}>Tools: {server.tools.join(", ")}</span>
        )}
      </div>
      <div className={styles.buttons}>
        {server.state === "failed" && <Button onClick={onReconnect}>Reconnect</Button>}
        <Button onClick={onEdit}>Edit</Button>
        <Button onClick={onRemove}>Remove</Button>
      </div>
    </div>
  );
}

function ServerEditor({
  draft,
  problem,
  onChange,
  onCancel,
  onSave,
}: {
  draft: Draft;
  problem: string | null;
  onChange(draft: Draft): void;
  onCancel(): void;
  onSave(): void;
}) {
  const id = useId();
  const set = <K extends keyof Draft>(key: K, value: Draft[K]) =>
    onChange({ ...draft, [key]: value });
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      onCancel();
    } else if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      onSave();
    }
  };
  const field = (key: "command" | "url", label: string, placeholder: string) => (
    <label className={styles.field} htmlFor={`${id}-${key}`}>
      <span>{label}</span>
      <input
        id={`${id}-${key}`}
        className={styles.input}
        value={draft[key]}
        placeholder={placeholder}
        onKeyDown={onKeyDown}
        onChange={(event) => set(key, event.target.value)}
      />
    </label>
  );
  const lines = (key: "args" | "env" | "headers", label: string, placeholder: string) => (
    <label className={styles.field} htmlFor={`${id}-${key}`}>
      <span>{label}</span>
      <textarea
        id={`${id}-${key}`}
        className={styles.input}
        rows={2}
        value={draft[key]}
        placeholder={placeholder}
        onKeyDown={onKeyDown}
        onChange={(event) => set(key, event.target.value)}
      />
    </label>
  );
  return (
    <div className={styles.editor}>
      <div className={styles.fieldRow}>
        <label className={styles.field} htmlFor={`${id}-name`}>
          <span>Name</span>
          <input
            id={`${id}-name`}
            className={styles.input}
            value={draft.name}
            placeholder="files"
            // biome-ignore lint/a11y/noAutofocus: the editor opened to add a server.
            autoFocus
            onKeyDown={onKeyDown}
            onChange={(event) => set("name", event.target.value)}
          />
        </label>
        <label className={styles.field} htmlFor={`${id}-kind`}>
          <span>Connect To</span>
          <Select
            id={`${id}-kind`}
            value={draft.kind}
            options={KINDS}
            onChange={(value) => set("kind", value)}
          />
        </label>
      </div>
      {draft.kind === "stdio" ? (
        <>
          {field("command", "Command", "/usr/local/bin/mcp-server-files")}
          {lines("args", "Arguments, one per line", "--root\n~/Documents")}
          {lines("env", "Environment, one NAME=value per line", "API_KEY=…")}
        </>
      ) : (
        <>
          {field("url", "URL", "https://example.com/mcp")}
          {lines("headers", "Headers, one Name: value per line", "Authorization: Bearer …")}
        </>
      )}
      {problem && (
        <p className={pageStyles.rowProblem} role="alert">
          {problem}
        </p>
      )}
      <div className={styles.buttons}>
        <Button onClick={onCancel}>Cancel</Button>
        <Button variant="primary" onClick={onSave}>
          {draft.original === null ? "Add Server" : "Save"}
        </Button>
      </div>
    </div>
  );
}

function LocalServerSection({
  state,
  run,
}: {
  state: McpState;
  run(work: () => Promise<McpState>): void;
}) {
  const { backend } = useSettings();
  const local = state.local;
  const [portProblem, setPortProblem] = useState<string | null>(null);
  const save = (change: Partial<{ enabled: boolean; port: number; exposed: string[] }>) =>
    run(() =>
      backend.setLocalMcpServer({
        enabled: local.enabled,
        port: local.port,
        exposed: local.exposed,
        ...change,
      }),
    );
  return (
    <Section
      title="Spellbar as an MCP Server"
      description="Lets agents on this computer use Spellbar's tools over MCP. It listens on 127.0.0.1 only; clients send the token from the token file, and each must be approved below."
    >
      <SettingRow
        id="mcp-local-server"
        label="Run MCP Server"
        controlId="mcp-local-enabled"
        description={
          local.error ?? (local.url ? <Path>{local.url}</Path> : "Off. Nothing listens.")
        }
        problem={local.error}
      >
        <Switch
          id="mcp-local-enabled"
          checked={local.enabled}
          onChange={(enabled) => save({ enabled })}
        />
      </SettingRow>
      <SettingRow
        id="mcp-local-port"
        label="Port"
        controlId="mcp-local-port-field"
        problem={portProblem}
      >
        <NumberField
          id="mcp-local-port-field"
          value={local.port}
          min={1024}
          max={65535}
          onProblem={setPortProblem}
          onCommit={async (port) => {
            save({ port });
            return null;
          }}
        />
      </SettingRow>
      <SettingRow id="mcp-local-token" label="Token" description={<Path path={local.tokenPath} />}>
        <Button onClick={() => void backend.copyMcpToken()}>Copy Token</Button>
      </SettingRow>
      <SettingRow id="mcp-local-tools" label="Tools Offered">
        <div className={styles.toolChecks}>
          {local.tools.map((tool) => (
            <label key={tool.key} className={styles.toolCheck}>
              <input
                type="checkbox"
                checked={local.exposed.includes(tool.key)}
                onChange={(event) =>
                  save({
                    exposed: event.target.checked
                      ? [...local.exposed, tool.key]
                      : local.exposed.filter((key) => key !== tool.key),
                  })
                }
              />
              {tool.title}
            </label>
          ))}
        </div>
      </SettingRow>
      {local.clients.map((client) => (
        <SettingRow
          key={client.name}
          id={`mcp-client-${client.name}`}
          label={client.name}
          description={client.approved ? "Approved" : "Waiting for your approval"}
        >
          <div className={styles.buttons}>
            {client.approved ? (
              <Button onClick={() => run(() => backend.setMcpClient(client.name, false))}>
                Revoke
              </Button>
            ) : (
              <Button
                variant="primary"
                onClick={() => run(() => backend.setMcpClient(client.name, true))}
              >
                Approve
              </Button>
            )}
            <Button onClick={() => run(() => backend.setMcpClient(client.name, null))}>
              Forget
            </Button>
          </div>
        </SettingRow>
      ))}
    </Section>
  );
}
