import { Glyph } from "@spellbar/ui";
import { Search } from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { ItemIcon } from "../../bar/ItemIcon";
import { Markdown } from "../../bar/views/Markdown";
import { errorMessage } from "../../ipc/backend";
import { useSettings } from "../context";
import {
  Banner,
  Button,
  ConfirmDialog,
  Path,
  rowAnchor,
  Section,
  Segmented,
  Select,
  SettingRow,
  Switch,
} from "../controls";
import { ThemeListings, ThemeStorePage, themeMatches } from "../themes/StoreThemes";
import type {
  StoreCapability,
  StoreCatalogue,
  StoreDetail,
  StoreListing,
  StoreMarketplace,
  StorePlan,
  StoreTarget,
  StoreTheme,
} from "../types";
import { PacksPanel } from "./PacksPanel";
import styles from "./pages.module.css";

/** The tab of all marketplaces' plugins, and the one that manages marketplaces. */
const ALL = "";
const MANAGE = "\u0000manage";
/** The tab of shared packs (SET-11). */
const PACKS = "\u0000packs";

/** Set by "Get More Themes": the store opens at its themes. */
let themesNext = false;

/** Makes the store open at its themes the next time it is shown. */
export function showStoreThemes() {
  themesNext = true;
}

type Kind = "plugins" | "themes";

/** "Developer Tools" for `developer-tools`. */
export function categoryTitle(category: string): string {
  return category
    .split("-")
    .map((word) => word.charAt(0).toUpperCase() + word.slice(1))
    .join(" ");
}

/** Whether `listing` matches what was typed, by name, ID, author or description. */
export function matches(listing: StoreListing, query: string): boolean {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const text =
    `${listing.name} ${listing.id} ${listing.author} ${listing.description}`.toLowerCase();
  return words.every((word) => text.includes(word));
}

/** "2 hours ago", for when a marketplace was fetched. */
/** What a marketplace lists: its plugins, and its themes when it has any. */
export function listedText(plugins: number, themes: number): string {
  const text = `${plugins} plugin${plugins === 1 ? "" : "s"}`;
  return themes === 0 ? text : `${text}, ${themes} theme${themes === 1 ? "" : "s"}`;
}

export function fetchedText(fetchedAt: number | null, now = Date.now()): string {
  if (fetchedAt === null) return "Never fetched";
  const minutes = Math.round((now - fetchedAt) / 60_000);
  if (minutes < 1) return "Fetched just now";
  if (minutes < 60) return `Fetched ${minutes} min ago`;
  const hours = Math.round(minutes / 60);
  if (hours < 48) return `Fetched ${hours} h ago`;
  return `Fetched ${Math.round(hours / 24)} days ago`;
}

/**
 * Settings › Store (EXT-7): the official marketplace and the ones the user added. Plugins
 * install only after the user saw what they may do; updates that ask for more say what is
 * new.
 */
export function StorePage() {
  const { backend, settings } = useSettings();
  const [catalogue, setCatalogue] = useState<StoreCatalogue | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [tab, setTab] = useState(ALL);
  const [query, setQuery] = useState("");
  const [category, setCategory] = useState("");
  const [open, setOpen] = useState<{ marketplace: string; id: string } | null>(null);
  const [kind, setKind] = useState<Kind>(() => {
    const themes = themesNext;
    themesNext = false;
    return themes ? "themes" : "plugins";
  });
  const [plan, setPlan] = useState<StorePlan | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [uninstalling, setUninstalling] = useState<StoreListing | null>(null);
  /** Counts loads, so an open plugin page reads its listing again after a change. */
  const [revision, setRevision] = useState(0);

  const load = useCallback(
    (refresh = false) =>
      backend
        .storeCatalogue(refresh)
        .then((next) => {
          setCatalogue(next);
          setRevision((current) => current + 1);
          setProblem(null);
        })
        .catch((error: unknown) => setProblem(errorMessage(error))),
    [backend],
  );
  useEffect(() => {
    void load();
  }, [load]);
  useEffect(() => backend.onStoreChanged(() => void load()), [backend, load]);

  const show = useCallback((target: StoreTarget) => {
    setTab(target.marketplace ?? ALL);
    if (target.plugin) setKind(target.plugin === "themes" ? "themes" : "plugins");
    setOpen(
      target.marketplace && target.plugin
        ? { marketplace: target.marketplace, id: target.plugin }
        : null,
    );
  }, []);
  useEffect(() => {
    void backend.takeStoreTarget().then((target) => target && show(target));
    return backend.onStoreTarget((target) => {
      void backend.takeStoreTarget();
      show(target);
    });
  }, [backend, show]);

  const shown = useMemo(
    () =>
      (catalogue?.listings ?? [])
        .filter((listing) => tab === ALL || listing.marketplace === tab)
        .filter((listing) => !category || listing.categories.includes(category))
        .filter((listing) => matches(listing, query))
        .sort((a, b) => Number(b.featured) - Number(a.featured) || a.name.localeCompare(b.name)),
    [catalogue, tab, category, query],
  );

  const prepare = (work: () => Promise<StorePlan>, what: string) => {
    setBusy(what);
    setNotice(null);
    work()
      .then(setPlan)
      .catch((error: unknown) => setNotice(errorMessage(error)))
      .finally(() => setBusy(null));
  };
  const install = (listing: StoreListing) =>
    prepare(() => backend.prepareInstall(listing.marketplace, listing.id), listing.id);

  if (problem) return <Banner tone="danger">{problem}</Banner>;
  if (!catalogue) return <p className={styles.empty}>Loading the store…</p>;
  // The count on the Themes switch is this tab's, whatever the search.
  const tabThemes = catalogue.themes.filter(
    (listing) => tab === ALL || listing.marketplace === tab,
  );
  const themes = tabThemes.filter((listing) => themeMatches(listing, query));
  const themeOpen =
    open &&
    !catalogue.listings.some(
      (listing) => listing.marketplace === open.marketplace && listing.id === open.id,
    ) &&
    catalogue.themes.some(
      (listing) => listing.marketplace === open.marketplace && listing.id === open.id,
    );

  const official = catalogue.marketplaces.find((marketplace) => marketplace.official);
  const tabs = [
    { value: ALL, label: "All" },
    ...catalogue.marketplaces.map((marketplace) => ({
      value: marketplace.name,
      label: marketplace.title,
    })),
    { value: PACKS, label: "Packs" },
    { value: MANAGE, label: "Manage" },
  ];

  return (
    <div id={rowAnchor("store")} className={styles.store}>
      <div className={styles.storeTabs} role="tablist" aria-label="Marketplaces">
        {tabs.map((entry) => (
          <button
            key={entry.value}
            type="button"
            role="tab"
            aria-selected={tab === entry.value}
            className={styles.storeTab}
            onClick={() => {
              setTab(entry.value);
              setOpen(null);
            }}
          >
            {entry.label}
          </button>
        ))}
      </div>
      {notice ? <Banner tone="danger">{notice}</Banner> : null}
      {tab === PACKS ? (
        <PacksPanel />
      ) : tab === MANAGE ? (
        <ManageMarketplaces
          marketplaces={catalogue.marketplaces}
          themes={catalogue.themes}
          onChanged={() => void load()}
          onPrepareDirect={(source) =>
            prepare(() => backend.prepareDirectInstall(source), "direct")
          }
          busy={busy === "direct"}
        />
      ) : open && (themeOpen || kind === "themes") ? (
        <ThemeStorePage
          key={`${open.marketplace}/${open.id}`}
          marketplace={open.marketplace}
          id={open.id}
          revision={revision}
          onBack={() => setOpen(null)}
          onChanged={() => void load()}
        />
      ) : open ? (
        <PluginPage
          key={`${open.marketplace}/${open.id}`}
          marketplace={open.marketplace}
          id={open.id}
          revision={revision}
          busy={busy === open.id}
          onBack={() => setOpen(null)}
          onInstall={install}
          onUninstall={setUninstalling}
        />
      ) : (
        <>
          {official?.problems.length && (tab === ALL || tab === official.name) ? (
            <p className={styles.problemLine} data-tone="quiet">
              {official.problems[0]}
            </p>
          ) : null}
          <div className={styles.storeFilters}>
            <Segmented
              label="Show"
              value={kind}
              options={[
                { value: "plugins", label: "Plugins" },
                { value: "themes", label: `Themes (${tabThemes.length})` },
              ]}
              onChange={(value) => setKind(value as Kind)}
            />
            <label className={styles.filter}>
              <Search size={15} aria-hidden="true" />
              <input
                type="search"
                placeholder={kind === "themes" ? "Search themes" : "Search plugins"}
                aria-label={kind === "themes" ? "Search themes" : "Search plugins"}
                value={query}
                onChange={(event) => setQuery(event.target.value)}
              />
            </label>
            {kind === "plugins" ? (
              <Select
                label="Category"
                value={category}
                options={[
                  { value: "", label: "All categories" },
                  ...catalogue.categories.map((value) => ({ value, label: categoryTitle(value) })),
                ]}
                onChange={setCategory}
              />
            ) : null}
          </div>
          {kind === "themes" ? (
            <ThemeListings
              themes={themes}
              showMarketplace={tab === ALL}
              inUse={settings.appearance.themeId}
              onOpen={(listing) => setOpen({ marketplace: listing.marketplace, id: listing.id })}
            />
          ) : shown.length === 0 ? (
            <p className={styles.empty}>
              {catalogue.listings.length === 0
                ? "No plugins yet. Add a marketplace under Manage, or install from a git repository or folder."
                : "No plugins match."}
            </p>
          ) : (
            <ul className={styles.storeList} aria-label="Plugins">
              {shown.map((listing) => (
                <li key={`${listing.marketplace}/${listing.id}`}>
                  <ListingRow
                    listing={listing}
                    showMarketplace={tab === ALL}
                    busy={busy === listing.id}
                    onOpen={() => setOpen({ marketplace: listing.marketplace, id: listing.id })}
                    onInstall={() => install(listing)}
                  />
                </li>
              ))}
            </ul>
          )}
        </>
      )}
      {plan ? (
        <InstallDialog
          plan={plan}
          onDone={(installed) => {
            setPlan(null);
            if (installed) {
              setNotice(null);
              void load();
            }
          }}
        />
      ) : null}
      {uninstalling ? (
        <UninstallDialog
          id={uninstalling.id}
          name={uninstalling.name}
          onDone={() => {
            setUninstalling(null);
            void load();
          }}
        />
      ) : null}
    </div>
  );
}

function Badges({ listing }: { listing: StoreListing }) {
  return (
    <span className={styles.storeBadges}>
      {listing.revoked ? (
        <span className={styles.storeBadge} data-tone="danger">
          Withdrawn
        </span>
      ) : null}
      {listing.update ? (
        <span className={styles.storeBadge} data-tone="accent">
          Update {listing.version}
        </span>
      ) : listing.installed ? (
        <span className={styles.storeBadge}>Installed {listing.installed}</span>
      ) : null}
      {listing.incompatible ? <span className={styles.storeBadge}>Not for this system</span> : null}
      {listing.warning ? (
        <span className={styles.storeBadge} data-tone="warning">
          Broad access
        </span>
      ) : null}
    </span>
  );
}

function ListingRow({
  listing,
  showMarketplace,
  busy,
  onOpen,
  onInstall,
}: {
  listing: StoreListing;
  showMarketplace: boolean;
  busy: boolean;
  onOpen(): void;
  onInstall(): void;
}) {
  const { backend } = useSettings();
  const action = listing.update ? "Update" : listing.installed ? null : "Install";
  return (
    <div className={styles.storeRow}>
      <button
        type="button"
        className={styles.storeRowMain}
        onClick={onOpen}
        aria-label={`${listing.name} by ${listing.author}`}
      >
        <ItemIcon icon={listing.icon} kind="command" iconUrl={backend.iconUrl} size={32} />
        <span className={styles.storeRowText}>
          <span className={styles.storeRowTitle}>
            {listing.name}
            <Badges listing={listing} />
          </span>
          <span className={styles.subtitle}>{listing.description}</span>
          <span className={styles.storeMeta}>
            {listing.author} · {listing.version}
            {showMarketplace ? ` · ${listing.marketplaceTitle}` : ""}
          </span>
        </span>
      </button>
      {action && !listing.incompatible && !listing.revoked ? (
        <Button
          variant={action === "Update" ? "primary" : "default"}
          disabled={busy}
          onClick={onInstall}
          aria-label={`${action} ${listing.name}`}
        >
          {busy ? "Checking…" : action}
        </Button>
      ) : null}
    </div>
  );
}

function PluginPage({
  marketplace,
  id,
  revision,
  busy,
  onBack,
  onInstall,
  onUninstall,
}: {
  marketplace: string;
  id: string;
  revision: number;
  busy: boolean;
  onBack(): void;
  onInstall(listing: StoreListing): void;
  onUninstall(listing: StoreListing): void;
}) {
  const { backend } = useSettings();
  const [detail, setDetail] = useState<StoreDetail | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    // `revision` changes after installs and refreshes: read the listing again.
    void revision;
    backend
      .storeDetail(marketplace, id)
      .then(setDetail)
      .catch((error: unknown) => setProblem(errorMessage(error)));
  }, [backend, marketplace, id, revision]);

  const back = (
    <Button variant="quiet" onClick={onBack} className={styles.storeBack}>
      <Glyph name="chevron-left" size={14} /> All Plugins
    </Button>
  );
  if (problem)
    return (
      <>
        {back}
        <Banner tone="danger">{problem}</Banner>
      </>
    );
  if (!detail) return back;
  const { listing } = detail;
  const action = listing.update ? "Update" : listing.installed ? null : "Install";

  return (
    <article className={styles.storeDetail} aria-label={listing.name}>
      {back}
      <header className={styles.storeHeader}>
        <ItemIcon icon={listing.icon} kind="command" iconUrl={backend.iconUrl} size={56} />
        <div className={styles.storeRowText}>
          <h2 className={styles.storeName}>{listing.name}</h2>
          <span className={styles.subtitle}>{listing.description}</span>
          <span className={styles.storeMeta}>
            {listing.author} · {listing.version} · <TrustText detail={detail} />
          </span>
          <Badges listing={listing} />
        </div>
        <div className={styles.storeActions}>
          {action && !listing.incompatible && !listing.revoked ? (
            <Button variant="primary" disabled={busy} onClick={() => onInstall(listing)}>
              {busy ? "Checking…" : action}
            </Button>
          ) : null}
          {listing.installed && listing.installedHere ? (
            <Button variant="danger" onClick={() => onUninstall(listing)}>
              Uninstall
            </Button>
          ) : null}
        </div>
      </header>
      {listing.revoked ? (
        <Banner tone="danger">This version was withdrawn: {listing.revoked}</Banner>
      ) : null}
      {listing.incompatible ? <Banner>{listing.incompatible}</Banner> : null}
      <Section
        title="What It Can Do"
        description="Installing allows these. You can take any back in Settings › Extensions."
      >
        <CapabilityList capabilities={detail.capabilities} />
      </Section>
      {detail.screenshots.length ? (
        <div className={styles.storeShots}>
          {detail.screenshots.map((url, index) => (
            <img key={url} src={url} alt={`${listing.name} screenshot ${index + 1}`} />
          ))}
        </div>
      ) : null}
      {detail.readme ? (
        <div className={styles.storeReadme}>
          <Markdown
            markdown={detail.readme}
            onOpenUrl={(url) => void backend.openUrl(url)}
            mediaUrl={() => null}
          />
        </div>
      ) : null}
      <Section title="Details">
        {detail.commands.length ? (
          <SettingRow id={`store-${listing.id}-commands`} label="Commands" stacked>
            <ul className={styles.pathList}>
              {detail.commands.map((command) => (
                <li key={command.name}>
                  {command.title}
                  {command.description ? (
                    <span className={styles.hint}> — {command.description}</span>
                  ) : null}
                </li>
              ))}
            </ul>
          </SettingRow>
        ) : null}
        <SettingRow id={`store-${listing.id}-source`} label="Source" stacked>
          <Path>{detail.source}</Path>
        </SettingRow>
        <SettingRow id={`store-${listing.id}-id`} label="ID">
          <Path>{listing.id}</Path>
        </SettingRow>
        {detail.license ? (
          <SettingRow id={`store-${listing.id}-license`} label="License">
            <span className={styles.hint}>{detail.license}</span>
          </SettingRow>
        ) : null}
        {detail.updated ? (
          <SettingRow id={`store-${listing.id}-updated`} label="Published">
            <span className={styles.hint}>{detail.updated}</span>
          </SettingRow>
        ) : null}
      </Section>
    </article>
  );
}

function TrustText({ detail }: { detail: StoreDetail }) {
  if (detail.trust.kind === "official") return <>Reviewed by Spellbar</>;
  return <>From {detail.trust.title ?? "an added marketplace"}, not reviewed by Spellbar</>;
}

function CapabilityList({ capabilities }: { capabilities: StoreCapability[] }) {
  if (capabilities.length === 0)
    return (
      <p className={styles.problemLine} data-tone="quiet">
        Nothing beyond its own folder.
      </p>
    );
  return (
    <ul className={styles.capabilityList}>
      {capabilities.map((capability) => (
        <li key={capability.key} data-warning={capability.warning || undefined}>
          <Glyph name={capability.warning ? "warning" : "check"} size={14} />
          <span>
            {capability.summary}
            {capability.warning ? (
              <span className={styles.hint}> — broad access: only if you trust it</span>
            ) : null}
          </span>
        </li>
      ))}
    </ul>
  );
}

/**
 * Shows what installing or updating means before anything is installed: who made it, where
 * it comes from, what it may do and, for an update, what is new. Installing allows what it
 * declares; cancelling throws the download away.
 */
export function InstallDialog({
  plan,
  onDone,
}: {
  plan: StorePlan;
  onDone(installed: boolean): void;
}) {
  const { backend } = useSettings();
  const [problem, setProblem] = useState<string | null>(null);
  const update = plan.installedVersion !== null;
  const verb = update ? "Update" : "Install";
  const shown = update ? plan.added : plan.capabilities;
  const trust =
    plan.trust.kind === "official"
      ? `Reviewed and built by Spellbar${plan.attested ? ", signature checked" : ""}.`
      : plan.trust.kind === "marketplace"
        ? `From ${plan.trust.title ?? "an added marketplace"}. Spellbar did not review it.`
        : "Installed straight from its source. Nobody reviewed it.";
  return (
    <ConfirmDialog
      title={
        update ? `Update ${plan.name} to ${plan.version}?` : `Install ${plan.name} ${plan.version}?`
      }
      message={`By ${plan.author}. ${trust}`}
      confirmLabel={update && plan.added.length ? "Allow and Update" : verb}
      onConfirm={() => {
        backend
          .install(plan.token)
          .then(() => onDone(true))
          .catch((error: unknown) => setProblem(errorMessage(error)));
      }}
      onCancel={() => {
        void backend.cancelInstall(plan.token);
        onDone(false);
      }}
    >
      <div className={styles.installBody}>
        {update ? (
          <p className={styles.dialogText}>
            {plan.added.length
              ? `${plan.installedVersion} → ${plan.version} asks for more:`
              : `${plan.installedVersion} → ${plan.version} asks for nothing new.`}
          </p>
        ) : (
          <p className={styles.dialogText}>It will be able to:</p>
        )}
        {shown.length || !update ? <CapabilityList capabilities={shown} /> : null}
        {plan.removed.length ? (
          <p className={styles.dialogText}>No longer asks for: {plan.removed.join(", ")}.</p>
        ) : null}
        {plan.replaces ? (
          <p className={styles.dialogText}>Replaces the copy from {plan.replaces}.</p>
        ) : null}
        <dl className={styles.installFacts}>
          <dt>Source</dt>
          <dd>{plan.source}</dd>
          {plan.commit ? (
            <>
              <dt>Commit</dt>
              <dd>
                <code>{plan.commit.slice(0, 12)}</code>
              </dd>
            </>
          ) : null}
          {plan.sha256 ? (
            <>
              <dt>SHA-256</dt>
              <dd>
                <code>{plan.sha256.slice(0, 16)}…</code>
              </dd>
            </>
          ) : null}
        </dl>
        {problem ? (
          <p className={styles.problemLine} role="alert">
            {problem}
          </p>
        ) : null}
      </div>
    </ConfirmDialog>
  );
}

/** Asks before uninstalling, with the choice to delete what the plugin stored. */
export function UninstallDialog({
  id,
  name,
  onDone,
}: {
  id: string;
  name: string;
  onDone(uninstalled: boolean): void;
}) {
  const { backend } = useSettings();
  const [clearData, setClearData] = useState(true);
  const [problem, setProblem] = useState<string | null>(null);
  return (
    <ConfirmDialog
      title={`Uninstall ${name}?`}
      message="Its files go, and what you allowed it is forgotten."
      confirmLabel="Uninstall"
      destructive
      onConfirm={() => {
        backend
          .uninstall(id, clearData)
          .then(() => onDone(true))
          .catch((error: unknown) => setProblem(errorMessage(error)));
      }}
      onCancel={() => onDone(false)}
    >
      <label className={styles.checkbox}>
        <input
          type="checkbox"
          checked={clearData}
          onChange={(event) => setClearData(event.target.checked)}
        />
        Also delete what it stored
      </label>
      {problem ? (
        <p className={styles.problemLine} role="alert">
          {problem}
        </p>
      ) : null}
    </ConfirmDialog>
  );
}

function ManageMarketplaces({
  marketplaces,
  themes,
  onChanged,
  onPrepareDirect,
  busy,
}: {
  marketplaces: StoreMarketplace[];
  themes: StoreTheme[];
  onChanged(): void;
  onPrepareDirect(source: string): void;
  busy: boolean;
}) {
  const { backend } = useSettings();
  const [source, setSource] = useState("");
  const [direct, setDirect] = useState("");
  const [status, setStatus] = useState<string | null>(null);
  const [working, setWorking] = useState<string | null>(null);
  const [removing, setRemoving] = useState<StoreMarketplace | null>(null);
  const [uninstall, setUninstall] = useState(false);

  const run = (what: string, work: () => Promise<unknown>, done?: string) => {
    setWorking(what);
    setStatus(null);
    work()
      .then(() => {
        if (done) setStatus(done);
        onChanged();
      })
      .catch((error: unknown) => setStatus(errorMessage(error)))
      .finally(() => setWorking(null));
  };
  const addSource = () =>
    run("add", () => backend.addMarketplace(source).then(() => setSource("")), "Marketplace added");

  return (
    <>
      <Section
        title="Marketplaces"
        description="Added marketplaces are fetched once a day while Spellbar runs. Spellbar reviews only its own."
      >
        {marketplaces.map((marketplace) => (
          <SettingRow
            key={marketplace.name}
            id={`marketplace-${marketplace.name}`}
            label={marketplace.title}
            description={[
              marketplace.source,
              listedText(
                marketplace.plugins,
                themes.filter((theme) => theme.marketplace === marketplace.name).length,
              ),
              fetchedText(marketplace.fetchedAt),
              marketplace.commit ? `commit ${marketplace.commit.slice(0, 12)}` : null,
              ...marketplace.problems,
            ]
              .filter(Boolean)
              .join(" · ")}
          >
            <div className={styles.buttonRow}>
              {!marketplace.official ? (
                <span className={styles.switchChoice}>
                  <Switch
                    id={`marketplace-${marketplace.name}-auto`}
                    label={`Update ${marketplace.title} plugins on their own`}
                    checked={marketplace.autoUpdate}
                    onChange={(on) =>
                      run(marketplace.name, () =>
                        backend.setMarketplaceAutoUpdate(marketplace.name, on),
                      )
                    }
                  />
                  <label htmlFor={`marketplace-${marketplace.name}-auto`}>Auto-Update</label>
                </span>
              ) : null}
              <Button
                disabled={working === marketplace.name}
                onClick={() =>
                  run(
                    marketplace.name,
                    () => backend.refreshMarketplace(marketplace.name),
                    `${marketplace.title} is up to date`,
                  )
                }
              >
                Refresh
              </Button>
              {!marketplace.official ? (
                <Button
                  variant="danger"
                  onClick={() => {
                    setUninstall(false);
                    setRemoving(marketplace);
                  }}
                >
                  Remove
                </Button>
              ) : null}
            </div>
          </SettingRow>
        ))}
      </Section>
      <Section
        title="Add a Marketplace"
        plain
        description="A git repository with a spellbar-marketplace.json: an https URL, owner/repo on GitHub, or a folder on this computer."
      >
        <form
          className={styles.sourceRow}
          onSubmit={(event) => {
            event.preventDefault();
            addSource();
          }}
        >
          <label className={styles.filter}>
            <input
              aria-label="Marketplace source"
              placeholder="https://github.com/acme/spellbar-plugins"
              value={source}
              onChange={(event) => setSource(event.target.value)}
            />
          </label>
          <Button variant="primary" type="submit" disabled={!source.trim() || working === "add"}>
            {working === "add" ? "Fetching…" : "Add"}
          </Button>
        </form>
      </Section>
      <Section
        title="Install from Source"
        plain
        description="A plugin's git repository (pinned to a tag or commit with #), a folder with a built plugin, or a .spellbar package."
      >
        <form
          className={styles.sourceRow}
          onSubmit={(event) => {
            event.preventDefault();
            onPrepareDirect(direct);
          }}
        >
          <label className={styles.filter}>
            <input
              aria-label="Plugin source"
              placeholder="https://github.com/acme/weather#v1.0.0"
              value={direct}
              onChange={(event) => setDirect(event.target.value)}
            />
          </label>
          <Button type="submit" disabled={!direct.trim() || busy}>
            {busy ? "Checking…" : "Install…"}
          </Button>
        </form>
      </Section>
      {status ? (
        <p className={styles.hint} role="status">
          {status}
        </p>
      ) : null}
      {removing ? (
        <ConfirmDialog
          title={`Remove ${removing.title}?`}
          message="Its plugins leave the store. Installed ones can stay as installs from the same source."
          confirmLabel="Remove"
          destructive
          onConfirm={() => {
            const { name } = removing;
            setRemoving(null);
            run(name, () => backend.removeMarketplace(name, uninstall), "Marketplace removed");
          }}
          onCancel={() => setRemoving(null)}
        >
          <label className={styles.checkbox}>
            <input
              type="checkbox"
              checked={uninstall}
              onChange={(event) => setUninstall(event.target.checked)}
            />
            Also uninstall its plugins
          </label>
        </ConfirmDialog>
      ) : null}
    </>
  );
}
