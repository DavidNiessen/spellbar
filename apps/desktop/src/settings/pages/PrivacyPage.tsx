import { useCallback, useEffect, useState } from "react";
import { ItemIcon } from "../../bar/ItemIcon";
import { errorMessage } from "../../ipc/backend";
import { useSettings } from "../context";
import {
  Banner,
  Button,
  ConfirmDialog,
  Path,
  rowAnchor,
  Section,
  Select,
  SettingRow,
  Switch,
} from "../controls";
import {
  auditDetail,
  auditOutcome,
  auditRepeats,
  capabilityTitle,
  formatBytes,
  formatDuration,
  PERIODS,
  type Period,
  STORE_TEXT,
  storeSummary,
  TOOL_POLICIES,
  timeAgo,
  timeUntil,
  useNow,
} from "../privacy";
import type {
  AiProviderRow,
  AiToolRow,
  AuditQuery,
  AuditRow,
  CapabilityUseRow,
  DataStore,
  PluginPrivacyRow,
  PrivacyOverview,
  ScheduledRow,
} from "../types";
import styles from "./pages.module.css";

/** Audit entries per page. */
export const AUDIT_PAGE = 100;
/** Something that asks first: what to ask and what to do. */
interface Confirmation {
  title: string;
  message: string;
  confirmLabel: string;
  run(): Promise<void>;
}

/**
 * Settings › Privacy (EXT-11): what each plugin may do and did, the log of its requests, the
 * data it keeps and when it runs on its own; and the data Spellbar keeps itself. Every part has
 * a way to take it back: revoke, clear, turn off.
 */
export function PrivacyPage() {
  const { backend } = useSettings();
  const now = useNow();
  const [overview, setOverview] = useState<PrivacyOverview | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [confirming, setConfirming] = useState<Confirmation | null>(null);
  /** Bumped after every change, so the audit log reads again too. */
  const [generation, setGeneration] = useState(0);

  const load = useCallback(() => {
    backend
      .privacyOverview()
      .then((next) => {
        setOverview(next);
        setGeneration((current) => current + 1);
      })
      .catch((error: unknown) => setProblem(errorMessage(error)));
  }, [backend]);
  useEffect(load, [load]);
  useEffect(() => backend.onCommandsChanged(load), [backend, load]);

  /** Runs a change, then reads everything again; a failure shows across the top. */
  const change = (step: () => Promise<unknown>) => {
    step()
      .then(() => {
        setProblem(null);
        load();
      })
      .catch((error: unknown) => setProblem(errorMessage(error)));
  };

  if (!overview) return problem ? <Banner tone="danger">{problem}</Banner> : null;

  return (
    <>
      <p className={styles.intro}>
        What plugins may do, what they did and what they keep, and the data Spellbar keeps on this
        computer. Nothing here leaves the computer.
      </p>
      {problem ? <Banner tone="danger">{problem}</Banner> : null}
      {!overview.pluginsAvailable ? (
        <Banner tone="info">Plugins are not available on this system.</Banner>
      ) : overview.plugins.length === 0 ? (
        <Section title="Extensions">
          <p className={styles.problemLine} data-tone="quiet">
            No plugin is installed or has asked for anything yet.
          </p>
        </Section>
      ) : (
        overview.plugins.map((plugin) => (
          <PluginSection
            key={plugin.id}
            plugin={plugin}
            now={now}
            onChange={change}
            onConfirm={setConfirming}
          />
        ))
      )}
      {overview.aiTools.length > 0 ? (
        <Section
          title="Model Tools"
          description="What the AI model may do in chat, and when it last asked. Calls are in the audit log under Model Tools."
        >
          {overview.aiTools.map((tool) => (
            <AiToolPrivacyRow
              key={tool.key}
              tool={tool}
              now={now}
              onChange={(policy) => change(() => backend.setToolPolicy(tool.key, policy))}
            />
          ))}
        </Section>
      ) : null}
      {overview.aiProviders.length > 0 ? (
        <Section
          title="AI Providers"
          description="Models outside Spellbar, set up in Settings › AI. A feature that answers with one sends it what you ask and the text it works on; each request is in the audit log under AI Providers."
        >
          {overview.aiProviders.map((provider) => (
            <AiProviderPrivacyRow key={provider.name} provider={provider} now={now} />
          ))}
        </Section>
      ) : null}
      {overview.pluginsAvailable ? (
        <AuditLog
          plugins={overview.plugins}
          bytes={overview.auditBytes}
          now={now}
          generation={generation}
          onProblem={setProblem}
        />
      ) : null}
      <Section
        title="Spellbar's Data"
        description="What Spellbar keeps on this computer to search and rank. It never leaves it."
      >
        {overview.stores.map((store) => (
          <StoreRow
            key={store.kind}
            store={store}
            onConfirm={(confirmation) =>
              setConfirming({
                ...confirmation,
                run: () => backend.clearDataStore(store.kind),
              })
            }
          />
        ))}
      </Section>
      {confirming ? (
        <ConfirmDialog
          title={confirming.title}
          message={confirming.message}
          confirmLabel={confirming.confirmLabel}
          destructive
          onConfirm={() => {
            const { run } = confirming;
            setConfirming(null);
            change(run);
          }}
          onCancel={() => setConfirming(null)}
        />
      ) : null}
    </>
  );
}

function PluginSection({
  plugin,
  now,
  onChange,
  onConfirm,
}: {
  plugin: PluginPrivacyRow;
  now: number;
  onChange(step: () => Promise<unknown>): void;
  onConfirm(confirmation: Confirmation): void;
}) {
  const { backend } = useSettings();
  const anchor = `privacy-${plugin.id}`;
  const title = plugin.loaded ? `${plugin.name} ${plugin.version ?? ""}`.trim() : plugin.name;
  return (
    <Section
      title={title}
      description={
        plugin.loaded ? undefined : "No longer installed. Its approvals and log entries remain."
      }
    >
      <div className={styles.privacyHeader} id={rowAnchor(anchor)}>
        <ItemIcon icon={plugin.icon} kind="command" iconUrl={backend.iconUrl} size={20} />
        <span className={styles.privacyId}>{plugin.id}</span>
        {plugin.folder ? <Path path={plugin.folder} /> : null}
      </div>
      {plugin.hostDisabled ? <p className={styles.problemLine}>{plugin.hostDisabled}</p> : null}
      {plugin.loaded ? (
        <SettingRow
          id={`${anchor}-enabled`}
          label="Turned On"
          description={
            plugin.userDisabled
              ? "Its commands are hidden and nothing of it runs."
              : "Its commands show in root search and its background commands run."
          }
        >
          <Switch
            checked={!plugin.userDisabled}
            label={`${plugin.name} turned on`}
            onChange={(enabled) => onChange(() => backend.setPluginEnabled(plugin.id, enabled))}
          />
        </SettingRow>
      ) : (
        <SettingRow
          id={`${anchor}-forget`}
          label="Approvals"
          description="Forget what you allowed it, so a reinstall asks again."
        >
          <Button onClick={() => onChange(() => backend.forgetPluginApprovals(plugin.id))}>
            Forget Approvals
          </Button>
        </SettingRow>
      )}
      {plugin.capabilities.map((capability) => (
        <CapabilityRow
          key={capability.key}
          plugin={plugin}
          capability={capability}
          now={now}
          onChange={onChange}
        />
      ))}
      <SettingRow
        id={`${anchor}-data`}
        label="Stored Data"
        description={`Storage ${formatBytes(plugin.storageBytes)} · Cache ${formatBytes(plugin.cacheBytes)}`}
      >
        <Button
          variant="danger"
          disabled={(plugin.storageBytes ?? 0) + (plugin.cacheBytes ?? 0) === 0}
          onClick={() =>
            onConfirm({
              title: `Clear the data of ${plugin.name}?`,
              message:
                "What it stored and cached is deleted. Its preferences and what you allowed it stay.",
              confirmLabel: "Clear Data",
              run: () => backend.clearPluginData(plugin.id),
            })
          }
        >
          Clear Data…
        </Button>
      </SettingRow>
      {plugin.scheduled.map((command) => (
        <ScheduleRow key={command.name} plugin={plugin} command={command} now={now} />
      ))}
    </Section>
  );
}

function CapabilityRow({
  plugin,
  capability,
  now,
  onChange,
}: {
  plugin: PluginPrivacyRow;
  capability: CapabilityUseRow;
  now: number;
  onChange(step: () => Promise<unknown>): void;
}) {
  const { backend } = useSettings();
  const used =
    capability.lastUsed == null
      ? "Never used"
      : capability.lastAllowed === capability.lastUsed
        ? `Last used ${timeAgo(capability.lastUsed, now)}`
        : `Last asked ${timeAgo(capability.lastUsed, now)}, refused`;
  const state =
    capability.state === "allow"
      ? "Allowed"
      : capability.state === "ask"
        ? "Asks first"
        : "Revoked";
  return (
    <SettingRow
      id={`privacy-${plugin.id}-${capability.key}`}
      label={capabilityTitle(capability.key)}
      description={
        <>
          <span className={styles.privacyFacts}>
            <span>Declares: {capability.declared ?? "no longer declared"}</span>
            <span>Granted: {capability.granted ?? "nothing"}</span>
            <span>
              {used} · {state}
            </span>
          </span>
          {capability.warning ? <span> Broad access.</span> : null}
        </>
      }
    >
      {capability.state === "deny" ? (
        plugin.loaded && capability.declared ? (
          <Button
            onClick={() =>
              onChange(() => backend.setExtensionCapability(plugin.id, capability.key, "ask"))
            }
          >
            Ask Again
          </Button>
        ) : null
      ) : plugin.loaded && capability.declared ? (
        <Button
          variant="danger"
          aria-label={`Revoke ${capabilityTitle(capability.key)}`}
          onClick={() =>
            onChange(() => backend.setExtensionCapability(plugin.id, capability.key, "deny"))
          }
        >
          Revoke
        </Button>
      ) : null}
    </SettingRow>
  );
}

function AiToolPrivacyRow({
  tool,
  now,
  onChange,
}: {
  tool: AiToolRow;
  now: number;
  onChange(policy: AiToolRow["policy"]): void;
}) {
  const facts = [
    tool.source,
    tool.lastUsed == null ? "Never called" : `Last called ${timeAgo(tool.lastUsed, now)}`,
    ...tool.capabilities,
  ];
  const id = `privacy-tool-${tool.key}`;
  return (
    <SettingRow
      id={id}
      label={tool.title}
      controlId={`${id}-policy`}
      description={<span className={styles.privacyFacts}>{facts.join(" · ")}</span>}
    >
      <Select
        id={`${id}-policy`}
        label={`${tool.title}: approval`}
        value={tool.policy}
        options={TOOL_POLICIES}
        onChange={onChange}
      />
    </SettingRow>
  );
}

const FEATURE_NAMES: Record<string, string> = {
  chat: "Chat",
  "quick-ai": "Quick AI",
  commands: "AI Commands",
  translate: "Translate",
  extensions: "Extensions",
};

function AiProviderPrivacyRow({ provider, now }: { provider: AiProviderRow; now: number }) {
  const facts = [
    provider.leavesDevice ? "Leaves this computer" : "On this computer",
    provider.baseUrl,
    provider.lastUsed == null ? "Never asked" : `Last asked ${timeAgo(provider.lastUsed, now)}`,
  ];
  const features = provider.features.map((feature) => FEATURE_NAMES[feature] ?? feature);
  return (
    <SettingRow
      id={`privacy-provider-${provider.name}`}
      label={provider.name}
      description={
        <span className={styles.privacyFacts}>
          {facts.join(" · ")}
          {" · "}
          {features.length > 0 ? `Used by ${features.join(", ")}` : "Not used by any feature"}
        </span>
      }
    />
  );
}

function ScheduleRow({
  plugin,
  command,
  now,
}: {
  plugin: PluginPrivacyRow;
  command: ScheduledRow;
  now: number;
}) {
  const every = command.intervalSecs ? `Runs every ${intervalWords(command.intervalSecs)}` : "";
  const kind = command.mode === "tray" ? "Menu bar or tray" : "Background";
  const next = plugin.userDisabled ? "turned off" : `next ${timeUntil(command.nextRunSecs)}`;
  const last = command.lastRun
    ? `last ran ${timeAgo(command.lastRun.time, now)}, took ${formatDuration(command.lastRun.durationMs)}`
    : "has not run since Spellbar started";
  return (
    <SettingRow
      id={`privacy-${plugin.id}-run-${command.name}`}
      label={command.title}
      description={[kind, every, next, last].filter(Boolean).join(" · ")}
      problem={command.lastRun?.error ? `Last run failed: ${command.lastRun.error}` : null}
    />
  );
}

function intervalWords(seconds: number): string {
  if (seconds % 3600 === 0) return seconds === 3600 ? "hour" : `${seconds / 3600} hours`;
  if (seconds % 60 === 0) return seconds === 60 ? "minute" : `${seconds / 60} minutes`;
  return `${seconds} seconds`;
}

function StoreRow({
  store,
  onConfirm,
}: {
  store: DataStore;
  onConfirm(confirmation: Omit<Confirmation, "run">): void;
}) {
  const text = STORE_TEXT[store.kind];
  return (
    <SettingRow
      id={`privacy-store-${store.kind}`}
      label={text.title}
      description={store.available ? storeSummary(store.kind, store.entries, store.bytes) : "Off"}
    >
      <Button
        variant="danger"
        disabled={!store.available}
        aria-label={`${text.clear.replace("…", "")} ${text.title}`}
        onClick={() =>
          onConfirm({
            title: `${text.confirm}?`,
            message: text.message,
            confirmLabel: text.confirm,
          })
        }
      >
        {text.clear}
      </Button>
    </SettingRow>
  );
}

function AuditLog({
  plugins,
  bytes,
  now,
  generation,
  onProblem,
}: {
  plugins: PluginPrivacyRow[];
  bytes: number | null;
  now: number;
  generation: number;
  onProblem(problem: string | null): void;
}) {
  const { backend } = useSettings();
  const [plugin, setPlugin] = useState("");
  const [capability, setCapability] = useState("");
  const [period, setPeriod] = useState<Period>("all");
  const [rows, setRows] = useState<AuditRow[] | null>(null);
  const [more, setMore] = useState(false);
  const [status, setStatus] = useState<string | null>(null);

  // The period counts back from when the filter was chosen, not from every clock tick.
  // biome-ignore lint/correctness/useExhaustiveDependencies: `generation` reads the log again after a change.
  const query = useCallback((): AuditQuery => {
    const ms = PERIODS.find((entry) => entry.value === period)?.ms ?? null;
    return {
      plugin: plugin || null,
      capability: capability || null,
      since: ms == null ? null : Date.now() - ms,
      before: null,
    };
  }, [plugin, capability, period, generation]);

  useEffect(() => {
    let current = true;
    backend
      .privacyAudit(query(), AUDIT_PAGE)
      .then((page) => {
        if (!current) return;
        setRows(page);
        setMore(page.length === AUDIT_PAGE);
      })
      .catch((error: unknown) => onProblem(errorMessage(error)));
    return () => {
      current = false;
    };
  }, [backend, query, onProblem]);

  const loadMore = () => {
    const last = rows?.at(-1);
    if (!last) return;
    backend
      .privacyAudit({ ...query(), before: last.time }, AUDIT_PAGE)
      .then((page) => {
        setRows((current) => [...(current ?? []), ...page]);
        setMore(page.length === AUDIT_PAGE);
      })
      .catch((error: unknown) => onProblem(errorMessage(error)));
  };

  const exportLog = () => {
    backend
      .exportPrivacyAudit(query())
      .then((count) => {
        if (count != null) setStatus(`Exported ${count} ${count === 1 ? "entry" : "entries"}.`);
      })
      .catch((error: unknown) => onProblem(errorMessage(error)));
  };

  const keys = [...new Set(plugins.flatMap((entry) => entry.capabilities.map((c) => c.key)))];
  // Entries name the plugin by ID; the table shows its name, and the ID on hover.
  const names = new Map(plugins.map((entry) => [entry.id, entry.name]));
  return (
    <Section
      title="Audit Log"
      description={`Every request a plugin made, allowed or not, newest first. Web requests show the method, host, status and size, never what was sent or received. ${formatBytes(bytes)} on disk.`}
    >
      <div className={styles.auditFilters} id={rowAnchor("privacy-audit")}>
        <Select
          label="Plugin"
          value={plugin}
          options={[
            { value: "", label: "All plugins" },
            ...plugins.map((entry) => ({ value: entry.id, label: entry.name })),
          ]}
          onChange={setPlugin}
        />
        <Select
          label="Capability"
          value={capability}
          options={[
            { value: "", label: "All capabilities" },
            ...keys.map((key) => ({ value: key, label: capabilityTitle(key) })),
          ]}
          onChange={setCapability}
        />
        <Select<Period>
          label="Period"
          value={period}
          options={PERIODS.map((entry) => ({ value: entry.value as Period, label: entry.label }))}
          onChange={setPeriod}
        />
        <Button className={styles.auditExport} onClick={exportLog}>
          Export JSON…
        </Button>
      </div>
      {status ? (
        <p className={styles.hint} role="status">
          {status}
        </p>
      ) : null}
      {rows && rows.length === 0 ? (
        <p className={styles.problemLine} data-tone="quiet">
          Nothing in the log for this filter.
        </p>
      ) : null}
      {rows && rows.length > 0 ? (
        <table className={styles.auditTable} aria-label="Audit log">
          <colgroup>
            <col className={styles.auditWhen} />
            <col className={styles.auditPlugin} />
            <col className={styles.auditCapability} />
            <col />
            <col className={styles.auditResult} />
          </colgroup>
          <thead>
            <tr>
              {["When", "Plugin", "Capability", "Request", "Result"].map((title) => (
                <th key={title} scope="col" className={styles.auditHead}>
                  {title}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((row, index) => {
              const outcome = auditOutcome(row);
              const repeats = auditRepeats(row, now);
              return (
                // biome-ignore lint/suspicious/noArrayIndexKey: entries have no IDs and several can share a millisecond.
                <tr key={`${row.time}-${index}`}>
                  <td
                    className={styles.auditCell}
                    title={repeats?.title ?? new Date(row.time ?? 0).toLocaleString()}
                  >
                    {timeAgo(row.time, now)}
                    {repeats ? <span className={styles.auditRepeats}>{repeats.until}</span> : null}
                  </td>
                  <td className={styles.auditCell} title={row.plugin}>
                    {names.get(row.plugin) ?? row.plugin}
                  </td>
                  <td className={styles.auditCell} title={capabilityTitle(row.capability)}>
                    {capabilityTitle(row.capability)}
                  </td>
                  <td
                    className={`${styles.auditCell} ${styles.auditDetail}`}
                    title={auditDetail(row)}
                  >
                    {auditDetail(row)}
                  </td>
                  <td
                    className={styles.auditCell}
                    data-tone={outcome.tone}
                    title={repeats ? `${outcome.text}, ${repeats.times}` : outcome.text}
                  >
                    {outcome.text}
                    {repeats ? <span className={styles.auditRepeats}>{repeats.times}</span> : null}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      ) : null}
      {more ? (
        <div className={styles.buttonRow}>
          <Button onClick={loadMore}>Show Older Entries</Button>
        </div>
      ) : null}
    </Section>
  );
}
