import { forwardRef } from "react";
import type { Metadata } from "../../ipc/types";
import styles from "./DetailPane.module.css";
import { Markdown } from "./Markdown";
import { MetadataList } from "./MetadataList";

export interface DetailPaneProps {
  markdown: string | null;
  metadata: Metadata[];
  /** `side`: metadata in a column beside the document (detail views); `below` otherwise. */
  layout: "side" | "below";
  onOpenUrl(url: string): void;
  mediaUrl(path: string): string | null;
}

/** A Markdown document with metadata; scrolls on its own (arrow keys scroll it). */
export const DetailPane = forwardRef<HTMLDivElement, DetailPaneProps>(function DetailPane(
  { markdown, metadata, layout, onOpenUrl, mediaUrl },
  ref,
) {
  const hasMetadata = metadata.length > 0;
  return (
    <div className={styles.pane} data-layout={layout}>
      <div ref={ref} className={styles.document}>
        {markdown ? (
          <Markdown markdown={markdown} onOpenUrl={onOpenUrl} mediaUrl={mediaUrl} />
        ) : null}
        {hasMetadata && layout === "below" ? (
          <div className={styles.metadataBelow}>
            <MetadataList metadata={metadata} onOpenUrl={onOpenUrl} />
          </div>
        ) : null}
      </div>
      {hasMetadata && layout === "side" ? (
        <aside className={styles.metadataSide} aria-label="Information">
          <MetadataList metadata={metadata} onOpenUrl={onOpenUrl} />
        </aside>
      ) : null}
    </div>
  );
});
