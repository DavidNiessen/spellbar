import { useCallback, useEffect, useState } from "react";
import { errorMessage } from "../../ipc/backend";
import { displayPath } from "../../paths";
import { useSettings } from "../context";
import { Banner, Button, ConfirmDialog, Section, Switch } from "../controls";
import { timeAgo, useNow } from "../privacy";
import type {
  ItemConflict,
  ItemKey,
  LocalItem,
  PackInfo,
  PackItemKind,
  PackPreview,
  PlanAction,
  RemovalPlan,
} from "../types";
import { ChangeList } from "./ChangeList";
import pageStyles from "./pages.module.css";
import styles from "./SyncPage.module.css";

export const KIND_TEXT: Record<PackItemKind, string> = {
  quicklink: "Quicklink",
  snippet: "Snippet",
  script: "Script",
  "ai-command": "AI command",
  workflow: "Workflow",
  "window-command": "Window command",
  "window-layout": "Window layout",
  theme: "Theme",
};

const ACTION_TEXT: Record<PlanAction, { label: string; tone: string }> = {
  add: { label: "New", tone: "green" },
  update: { label: "Updated", tone: "blue" },
  unchanged: { label: "Same", tone: "gray" },
  remove: { label: "Removed", tone: "orange" },
};

/** Why an item needs a decision. */
export function conflictText(conflict: ItemConflict): string {
  if (conflict.kind === "exists")
    return "You have an item with this ID. It stays unless replaced; if replaced, removing the pack puts yours back.";
  if (conflict.kind === "ownedBy")
    return `The pack "${conflict.pack}" has an item with this ID. It stays unless replaced.`;
  return "You changed this item since the pack installed it. Your version stays unless replaced.";
}

const keyId = (key: ItemKey) => `${key.kind}:${key.id}`;

/** A pack author's text as a sentence, so the next one does not run on from it. */
export function sentence(text: string): string {
  const trimmed = text.trim();
  return /[.!?…:)"”]$/u.test(trimmed) ? trimmed : `${trimmed}.`;
}

const isRestored = (plan: RemovalPlan, key: ItemKey) =>
  plan.restored.some((other) => keyId(other) === keyId(key));

/** What removing a pack does to the items it left alone, for the confirmation. */
export function removalMessage(plan: RemovalPlan): string {
  const restored = plan.removed.filter((key) => isRestored(plan, key));
  const deleted = plan.removed.length - restored.length;
  const parts: string[] = [];
  if (deleted)
    parts.push(
      deleted === 1
        ? "1 item it installed is removed."
        : `${deleted} items it installed are removed.`,
    );
  if (restored.length)
    parts.push(
      `${restored.length === 1 ? "1 item it had replaced goes" : `${restored.length} items it had replaced go`} back to the version you had before: ${restored
        .map((key) => `${KIND_TEXT[key.kind]} ${key.id}`)
        .join(", ")}.`,
    );
  if (!parts.length) parts.push("None of its items are left to remove.");
  parts.push("A backup is made first.");
  return parts.join(" ");
}

/**
 * The store's packs (SET-11): sets of quicklinks, snippets, scripts, AI commands, workflows,
 * window layouts and themes kept in a git repository. Installing shows every item and what
 * conflicts; updates come from new commits; removing takes only the items the pack owns.
 */
export function PacksPanel() {
  const { backend } = useSettings();
  const now = useNow();
  const [packs, setPacks] = useState<PackInfo[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [source, setSource] = useState("");
  const [preview, setPreview] = useState<PackPreview | null>(null);
  const [replace, setReplace] = useState<Set<string>>(new Set());
  const [autoUpdate, setAutoUpdate] = useState(false);
  const [removing, setRemoving] = useState<{ pack: PackInfo; plan: RemovalPlan } | null>(null);
  const [removeChanged, setRemoveChanged] = useState(false);
  const [making, setMaking] = useState(false);

  const load = useCallback(() => {
    backend
      .syncState()
      .then((state) => setPacks(state.packs))
      .catch((error: unknown) => setProblem(errorMessage(error)));
  }, [backend]);
  useEffect(load, [load]);
  useEffect(() => backend.onSyncChanged(load), [backend, load]);

  const run = (what: string, work: () => Promise<unknown>) => {
    setBusy(what);
    setNotice(null);
    setProblem(null);
    work()
      .then((done) => {
        if (typeof done === "string") setNotice(done);
      })
      .catch((error: unknown) => setProblem(errorMessage(error)))
      .finally(() => {
        setBusy(null);
        load();
      });
  };
  const show = (next: PackPreview) => {
    setReplace(new Set());
    setAutoUpdate(false);
    setPreview(next);
  };

  if (!packs) return problem ? <Banner tone="danger">{problem}</Banner> : null;
  const conflicts = preview?.items.filter((item) => item.conflict) ?? [];

  return (
    <>
      {problem ? <Banner tone="danger">{problem}</Banner> : null}
      {notice ? <Banner tone="info">{notice}</Banner> : null}
      <Section
        title="Packs"
        description="Quicklinks, snippets, scripts, AI commands, workflows, window layouts and themes a team shares in a git repository. Packs are checked for new commits once a day."
      >
        {packs.length === 0 ? (
          <p className={styles.quiet} style={{ padding: "var(--g-space-3) var(--g-space-4)" }}>
            No packs added yet.
          </p>
        ) : (
          <ul className={styles.list} aria-label="Installed packs">
            {packs.map((pack) => (
              <li key={pack.name} className={styles.listRow}>
                <div className={styles.listMain}>
                  <span className={styles.listTitle}>
                    {pack.title}
                    {pack.updateAvailable ? (
                      <span className={styles.tag} data-tone="blue">
                        Update
                      </span>
                    ) : null}
                  </span>
                  <span className={styles.listMeta}>
                    {[
                      pack.source,
                      pack.reference,
                      `${pack.items} ${pack.items === 1 ? "item" : "items"}`,
                      pack.commit ? `commit ${pack.commit}` : null,
                      `updated ${timeAgo(pack.updatedMs, now)}`,
                      pack.problem,
                    ]
                      .filter(Boolean)
                      .join(" · ")}
                  </span>
                </div>
                <span className={styles.inline}>
                  <span className={styles.listMeta} aria-hidden="true">
                    Auto-update
                  </span>
                  <Switch
                    label={`Update ${pack.title} on its own`}
                    checked={pack.autoUpdate}
                    onChange={(on) =>
                      run(pack.name, () => backend.setPackAutoUpdate(pack.name, on))
                    }
                  />
                </span>
                {pack.updateAvailable ? (
                  <Button
                    disabled={busy === pack.name}
                    onClick={() =>
                      run(pack.name, async () => show(await backend.previewPackUpdate(pack.name)))
                    }
                  >
                    Review Update…
                  </Button>
                ) : null}
                <Button
                  variant="danger"
                  onClick={() =>
                    run(pack.name, async () => {
                      setRemoveChanged(false);
                      setRemoving({ pack, plan: await backend.packRemoval(pack.name) });
                    })
                  }
                >
                  Remove…
                </Button>
              </li>
            ))}
          </ul>
        )}
        <div className={styles.footer}>
          <Button
            variant="quiet"
            disabled={busy === "check"}
            onClick={() =>
              run("check", async () => {
                await backend.checkPacks();
                return "Checked every pack for updates";
              })
            }
          >
            {busy === "check" ? "Checking…" : "Check for Updates"}
          </Button>
          <Button onClick={() => setMaking(true)}>Make a Pack…</Button>
        </div>
      </Section>
      <Section
        title="Add a Pack"
        plain
        description="A git repository with a spellbar-pack.json: an https or SSH URL, owner/repo on GitHub, or a folder on this computer. Add #branch or #tag to follow one."
      >
        <form
          className={pageStyles.sourceRow}
          onSubmit={(event) => {
            event.preventDefault();
            run("preview", async () => show(await backend.previewPack(source.trim())));
          }}
        >
          <label className={pageStyles.filter}>
            <input
              aria-label="Pack source"
              placeholder="https://github.com/acme/spellbar-team"
              value={source}
              onChange={(event) => setSource(event.target.value)}
            />
          </label>
          <Button variant="primary" type="submit" disabled={!source.trim() || busy === "preview"}>
            {busy === "preview" ? "Fetching…" : "Preview…"}
          </Button>
        </form>
      </Section>
      {preview ? (
        <ConfirmDialog
          wide
          title={`${preview.update ? "Update" : "Install"} ${preview.manifest.title}?`}
          message={[
            preview.manifest.description ? sentence(preview.manifest.description) : null,
            preview.manifest.author ? `By ${preview.manifest.author}.` : null,
            `${preview.source}${preview.commit ? ` at ${preview.commit}` : ""}.`,
            "A backup is made first.",
          ]
            .filter(Boolean)
            .join(" ")}
          confirmLabel={preview.update ? "Update" : "Install"}
          onCancel={() => setPreview(null)}
          onConfirm={() => {
            const { token, manifest, update } = preview;
            const replaced = (preview.items ?? [])
              .filter((item) => replace.has(keyId(item.key)))
              .map((item) => item.key);
            setPreview(null);
            run("install", async () => {
              await backend.installPack(token ?? 0, replaced, update ? null : autoUpdate);
              setSource("");
              return `${manifest.title} ${update ? "updated" : "installed"}`;
            });
          }}
        >
          {preview.problems.map((line) => (
            <p key={line} className={styles.itemNote}>
              {line}
            </p>
          ))}
          {conflicts.length ? (
            <p className={styles.quiet}>
              {conflicts.length === 1 ? "1 item conflicts" : `${conflicts.length} items conflict`}{" "}
              with yours. Check the ones the pack should replace.
            </p>
          ) : null}
          <ul className={styles.items} aria-label="Pack items">
            {preview.items.map((item) => (
              <li key={keyId(item.key)} className={styles.item}>
                <div className={styles.itemHead}>
                  {item.conflict ? (
                    <input
                      type="checkbox"
                      aria-label={`Replace ${item.name}`}
                      checked={replace.has(keyId(item.key))}
                      onChange={(event) => {
                        const next = new Set(replace);
                        if (event.target.checked) next.add(keyId(item.key));
                        else next.delete(keyId(item.key));
                        setReplace(next);
                      }}
                    />
                  ) : null}
                  <span className={styles.itemName}>{item.name}</span>
                  <span className={styles.itemKind}>{KIND_TEXT[item.key.kind]}</span>
                  <span className={styles.tag} data-tone={ACTION_TEXT[item.action].tone}>
                    {ACTION_TEXT[item.action].label}
                  </span>
                </div>
                {item.conflict ? (
                  <p className={styles.itemNote}>{conflictText(item.conflict)}</p>
                ) : null}
                {item.change && (item.conflict || item.action === "update") ? (
                  <ChangeList changes={[item.change]} />
                ) : null}
              </li>
            ))}
          </ul>
          {!preview.update ? (
            <label className={pageStyles.checkbox}>
              <input
                type="checkbox"
                checked={autoUpdate}
                onChange={(event) => setAutoUpdate(event.target.checked)}
              />
              Install updates on their own (items you changed are never replaced)
            </label>
          ) : null}
        </ConfirmDialog>
      ) : null}
      {removing ? (
        <ConfirmDialog
          wide
          title={`Remove ${removing.pack.title}?`}
          message={removalMessage(removing.plan)}
          confirmLabel="Remove"
          destructive
          onCancel={() => setRemoving(null)}
          onConfirm={() => {
            const { pack } = removing;
            setRemoving(null);
            run(pack.name, async () => {
              await backend.removePack(pack.name, removeChanged);
              return `${pack.title} removed`;
            });
          }}
        >
          {removing.plan.changed.length ? (
            <>
              <p className={styles.quiet}>
                You changed {removing.plan.changed.length} of its items:{" "}
                {removing.plan.changed.map((key) => `${KIND_TEXT[key.kind]} ${key.id}`).join(", ")}.
                They stay as your own unless you remove them too
                {removing.plan.changed.some((key) => isRestored(removing.plan, key))
                  ? "; the ones it had replaced then go back to your earlier version"
                  : ""}
                .
              </p>
              <label className={pageStyles.checkbox}>
                <input
                  type="checkbox"
                  checked={removeChanged}
                  onChange={(event) => setRemoveChanged(event.target.checked)}
                />
                Remove the changed items too
              </label>
            </>
          ) : null}
        </ConfirmDialog>
      ) : null}
      {making ? (
        <MakePackDialog
          onClose={() => setMaking(false)}
          onDone={(text) => {
            setMaking(false);
            setNotice(text);
          }}
        />
      ) : null}
    </>
  );
}

/** A pack name made from a title: "Acme Team" → "acme-team". */
export function packNameOf(title: string): string {
  return title
    .normalize("NFKD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
}

/** Picks items of the config folder and writes them as a pack to a git repository. */
function MakePackDialog({ onClose, onDone }: { onClose(): void; onDone(text: string): void }) {
  const { backend } = useSettings();
  const [items, setItems] = useState<LocalItem[] | null>(null);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [name, setName] = useState("");
  /** The name follows the title until it is typed in by hand. */
  const [nameTyped, setNameTyped] = useState(false);
  const [title, setTitle] = useState("");
  const [description, setDescription] = useState("");
  const [author, setAuthor] = useState("");
  const [folder, setFolder] = useState("");
  const [remote, setRemote] = useState("");
  const [publish, setPublish] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [working, setWorking] = useState(false);

  useEffect(() => {
    backend
      .packItems()
      .then(setItems)
      .catch((error: unknown) => setProblem(errorMessage(error)));
  }, [backend]);

  const validName = /^[a-z0-9][a-z0-9-]*$/.test(name);
  const ready = validName && title.trim() && folder && selected.size > 0 && !working;

  const make = () => {
    setWorking(true);
    setProblem(null);
    backend
      .exportPack({
        manifest: {
          name,
          title: title.trim(),
          description: description.trim(),
          author: author.trim() || null,
          version: null,
        },
        items: (items ?? [])
          .filter((item) => selected.has(keyId(item.key)))
          .map((item) => item.key),
        folder,
        remote: remote.trim() || null,
        publish,
      })
      .then((done) =>
        onDone(
          done.commit
            ? `Pack written to ${displayPath(folder)} (commit ${done.commit})${done.published ? " and published" : ""}`
            : "The pack in that folder already has these items",
        ),
      )
      .catch((error: unknown) => setProblem(errorMessage(error)))
      .finally(() => setWorking(false));
  };

  return (
    <ConfirmDialog
      wide
      title="Make a Pack"
      message="The chosen items are written to a folder as a pack and committed. Teammates add the repository's URL under Add a Pack."
      confirmLabel={working ? "Writing…" : publish ? "Write and Publish" : "Write"}
      confirmDisabled={!ready}
      onCancel={onClose}
      onConfirm={make}
    >
      {problem ? <Banner tone="danger">{problem}</Banner> : null}
      <div className={styles.form} style={{ padding: 0 }}>
        <label className={styles.field}>
          Title
          <input
            value={title}
            onChange={(event) => {
              setTitle(event.target.value);
              if (!nameTyped) setName(packNameOf(event.target.value));
            }}
          />
        </label>
        <label className={styles.field}>
          Name (a-z, 0-9, -)
          <input
            value={name}
            aria-invalid={name !== "" && !validName}
            onChange={(event) => {
              setName(event.target.value);
              setNameTyped(event.target.value !== "");
            }}
            spellCheck={false}
          />
        </label>
        <label className={`${styles.field} ${styles.wideField}`}>
          Description
          <input value={description} onChange={(event) => setDescription(event.target.value)} />
        </label>
        <label className={styles.field}>
          Author
          <input value={author} onChange={(event) => setAuthor(event.target.value)} />
        </label>
        <div className={styles.field}>
          Folder
          <div className={styles.inline}>
            <Button
              onClick={() =>
                void backend.pickFolder("Folder for the pack").then((path) => {
                  if (path) setFolder(path);
                })
              }
            >
              Choose…
            </Button>
            <span className={styles.listMeta} title={folder || undefined}>
              {folder ? displayPath(folder) : "None chosen"}
            </span>
          </div>
        </div>
        <label className={`${styles.field} ${styles.wideField}`}>
          Repository to publish to (optional; the folder's own remote otherwise)
          <input
            value={remote}
            placeholder="git@github.com:acme/spellbar-team.git"
            onChange={(event) => setRemote(event.target.value)}
            spellCheck={false}
          />
        </label>
      </div>
      <label className={pageStyles.checkbox}>
        <input
          type="checkbox"
          checked={publish}
          onChange={(event) => setPublish(event.target.checked)}
        />
        Push the commit to the repository
      </label>
      {items === null ? (
        <p className={styles.quiet}>Reading your items…</p>
      ) : (
        <ul className={styles.items} aria-label="Items to put in the pack">
          {items.map((item) => (
            <li key={keyId(item.key)} className={styles.item}>
              <label className={styles.itemHead}>
                <input
                  type="checkbox"
                  checked={selected.has(keyId(item.key))}
                  onChange={(event) => {
                    const next = new Set(selected);
                    if (event.target.checked) next.add(keyId(item.key));
                    else next.delete(keyId(item.key));
                    setSelected(next);
                  }}
                />
                <span className={styles.itemName}>{item.name}</span>
                <span className={styles.itemKind}>
                  {KIND_TEXT[item.key.kind]}
                  {item.pack ? ` · from ${item.pack}` : ""}
                </span>
              </label>
            </li>
          ))}
        </ul>
      )}
    </ConfirmDialog>
  );
}
