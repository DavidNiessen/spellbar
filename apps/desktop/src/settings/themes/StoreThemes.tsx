import {
  type Appearance,
  builtinTheme,
  readTheme,
  type ThemeFile,
  themeAppearances,
} from "@spellbar/ui";
import { ChevronLeft } from "lucide-react";
import { useEffect, useState } from "react";
import { Markdown } from "../../bar/views/Markdown";
import { errorMessage } from "../../ipc/backend";
import { useSettings } from "../context";
import { Banner, Button, Path, Section, Segmented, SettingRow } from "../controls";
import pageStyles from "../pages/pages.module.css";
import type { StoreTheme, StoreThemeDetail } from "../types";
import { ScaledStage, ThemeCard } from "./ThemeCard";
import { PREVIEW_SIZE, preferredAppearance } from "./ThemeEditor";
import { ThemePreview } from "./ThemePreview";
import styles from "./themes.module.css";

/** A theme file good enough for a card, from the colors a catalogue lists. */
export function cardTheme(listing: StoreTheme): ThemeFile {
  const colors: ThemeFile["colors"] = {};
  listing.appearances.forEach((appearance, index) => {
    const [panel, text, accent, selection] = listing.swatches[index] ?? [];
    if (appearance !== "light" && appearance !== "dark") return;
    if (!panel || !text || !accent) return;
    colors[appearance] = {
      panel,
      text,
      textSecondary: text,
      accent,
      ...(selection && selection !== text ? { selection } : {}),
    };
  });
  return {
    format: 1,
    id: listing.id,
    name: listing.name,
    version: listing.version,
    author: listing.author,
    ...(listing.highContrast ? { highContrast: true } : {}),
    colors,
  };
}

/** Whether a version is newer than another: `1.10.0` > `1.9.0`. */
function newer(a: string, b: string): boolean {
  const parts = (version: string) =>
    version
      .split(/[.+-]/)
      .slice(0, 3)
      .map((part) => Number.parseInt(part, 10) || 0);
  const [x, y] = [parts(a), parts(b)];
  for (let index = 0; index < 3; index++) {
    const difference = (x[index] ?? 0) - (y[index] ?? 0);
    if (difference) return difference > 0;
  }
  return false;
}

/** What the store offers for a listed theme. */
export function themeAction(listing: StoreTheme): "install" | "update" | null {
  const shipped = builtinTheme(listing.id);
  if (listing.update) return "update";
  if (listing.installed) return null;
  // Themes that ship with Spellbar need no install unless the marketplace has a newer one.
  if (shipped && !newer(listing.version, shipped.version)) return null;
  return "install";
}

function badges(listing: StoreTheme, showMarketplace: boolean): string[] {
  const out: string[] = [];
  if (listing.update) out.push(`Update ${listing.version}`);
  else if (listing.installed) out.push(`Installed ${listing.installed}`);
  else if (builtinTheme(listing.id)) out.push("Included");
  if (showMarketplace && listing.marketplace !== "spellbar") out.push(listing.marketplaceTitle);
  return out;
}

/** Whether `listing` matches what was typed, by name, ID, author or description. */
export function themeMatches(listing: StoreTheme, query: string): boolean {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const text = `${listing.name} ${listing.id} ${listing.author} ${listing.description} ${
    listing.highContrast ? "high contrast accessibility" : ""
  } ${listing.appearances.join(" ")}`.toLowerCase();
  return words.every((word) => text.includes(word));
}

/** The store's themes, as cards. */
export function ThemeListings({
  themes,
  showMarketplace,
  inUse,
  onOpen,
}: {
  themes: StoreTheme[];
  showMarketplace: boolean;
  inUse: string;
  onOpen(listing: StoreTheme): void;
}) {
  if (themes.length === 0) return <p className={pageStyles.empty}>No themes match.</p>;
  return (
    <ul className={styles.gallery} aria-label="Themes">
      {themes.map((listing) => (
        <li key={`${listing.marketplace}/${listing.id}`}>
          <ThemeCard
            theme={cardTheme(listing)}
            current={listing.id === inUse}
            badges={badges(listing, showMarketplace)}
            chooseLabel={`${listing.name} by ${listing.author}`}
            onChoose={() => onOpen(listing)}
          />
        </li>
      ))}
    </ul>
  );
}

/**
 * A theme's store page: a live preview from its file, its README and screenshots, and
 * install, update, use and uninstall. Themes are data, so installing asks no questions.
 */
export function ThemeStorePage({
  marketplace,
  id,
  revision,
  onBack,
  onChanged,
}: {
  marketplace: string;
  id: string;
  revision: number;
  onBack(): void;
  onChanged(): void;
}) {
  const { backend, platform, settings, update } = useSettings();
  const [detail, setDetail] = useState<StoreThemeDetail | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [appearance, setAppearance] = useState<Appearance | null>(null);

  useEffect(() => {
    void revision;
    backend
      .storeThemeDetail(marketplace, id)
      .then(setDetail)
      .catch((error: unknown) => setProblem(errorMessage(error)));
  }, [backend, marketplace, id, revision]);

  const back = (
    <Button variant="quiet" onClick={onBack} className={pageStyles.storeBack}>
      <ChevronLeft size={14} aria-hidden="true" /> All Themes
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
  const theme = readTheme(detail.text).theme ?? cardTheme(listing);
  const appearances = themeAppearances(theme);
  // Until another is picked, the preview shows the appearance windows show.
  const wanted = appearance ?? preferredAppearance(settings.appearance.theme);
  const shown = appearances.includes(wanted) ? wanted : appearances[0];
  const action = themeAction(listing);
  const inUse = settings.appearance.themeId === listing.id;
  const available = Boolean(listing.installed) || action === null;

  const run = async (work: () => Promise<unknown>, done: string) => {
    setBusy(true);
    setNotice(null);
    try {
      await work();
      setNotice(done);
      onChanged();
    } catch (error) {
      setNotice(errorMessage(error));
    } finally {
      setBusy(false);
    }
  };
  const use = () =>
    run(async () => {
      const reason = await update({ setting: "themeId", value: listing.id });
      if (reason) throw new Error(reason);
    }, `${listing.name} is in use`);

  return (
    <article className={styles.storeTheme} aria-label={listing.name}>
      {back}
      <header className={styles.storeThemeHeader}>
        <div>
          <h2>{listing.name}</h2>
          <p>{listing.description}</p>
          <p>
            {listing.author} · {listing.version} ·{" "}
            {detail.trust.kind === "official"
              ? "Reviewed by Spellbar"
              : `From ${detail.trust.title ?? "an added marketplace"}, not reviewed by Spellbar`}
          </p>
        </div>
        {action ? (
          <Button
            variant="primary"
            disabled={busy}
            onClick={() =>
              void run(
                () => backend.installTheme(marketplace, listing.id),
                action === "update" ? `Updated to ${listing.version}` : `Installed ${listing.name}`,
              )
            }
          >
            {busy ? "Installing…" : action === "update" ? "Update" : "Install"}
          </Button>
        ) : null}
        {available && !inUse ? (
          <Button
            variant={action ? "default" : "primary"}
            disabled={busy}
            onClick={() => void use()}
          >
            Use Theme
          </Button>
        ) : null}
        {inUse ? <span className={styles.badge}>In use</span> : null}
        {listing.installed && listing.installedHere ? (
          <Button
            variant="danger"
            disabled={busy}
            onClick={() =>
              void run(() => backend.uninstallTheme(listing.id), `Uninstalled ${listing.name}`)
            }
          >
            Uninstall
          </Button>
        ) : null}
      </header>
      {notice ? <Banner tone="info">{notice}</Banner> : null}
      <div className={styles.previewControls}>
        <Segmented
          label="Preview appearance"
          value={shown ?? "dark"}
          options={appearances.map((value) => ({
            value,
            label: value === "light" ? "Light" : "Dark",
          }))}
          onChange={(value) => setAppearance(value as Appearance)}
        />
        {listing.highContrast ? <span className={styles.badge}>High Contrast</span> : null}
      </div>
      <ScaledStage width={PREVIEW_SIZE.width} height={PREVIEW_SIZE.height}>
        <ThemePreview theme={theme} appearance={shown ?? "dark"} platform={platform} />
      </ScaledStage>
      {detail.screenshots.length ? (
        <div className={pageStyles.storeShots}>
          {detail.screenshots.map((url, index) => (
            <img key={url} src={url} alt={`${listing.name} screenshot ${index + 1}`} />
          ))}
        </div>
      ) : null}
      {detail.readme ? (
        <div className={pageStyles.storeReadme}>
          <Markdown
            markdown={detail.readme}
            onOpenUrl={(url) => void backend.openUrl(url)}
            mediaUrl={() => null}
          />
        </div>
      ) : null}
      <Section title="Details">
        <SettingRow id={`store-theme-${listing.id}-source`} label="Source" stacked>
          <Path>{detail.source}</Path>
        </SettingRow>
        <SettingRow id={`store-theme-${listing.id}-id`} label="ID">
          <Path>{listing.id}</Path>
        </SettingRow>
        {listing.license ? (
          <SettingRow id={`store-theme-${listing.id}-license`} label="License">
            <span className={pageStyles.hint}>{listing.license}</span>
          </SettingRow>
        ) : null}
      </Section>
    </article>
  );
}
