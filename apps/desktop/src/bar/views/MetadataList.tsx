import { Tag } from "@spellbar/ui";
import type { Metadata } from "../../ipc/types";
import styles from "./MetadataList.module.css";

export interface MetadataListProps {
  metadata: Metadata[];
  onOpenUrl(url: string): void;
}

/** Label and value pairs under a detail's Markdown or beside a detail view. */
export function MetadataList({ metadata, onOpenUrl }: MetadataListProps) {
  return (
    <dl className={styles.list}>
      {metadata.map((entry, index) => {
        // Entries have no IDs; their order is stable for a rendering.
        const key = `${entry.type}:${index}`;
        switch (entry.type) {
          case "separator":
            return <hr key={key} className={styles.separator} />;
          case "label":
            return (
              <div key={key} className={styles.row}>
                <dt>{entry.title}</dt>
                <dd>{entry.text}</dd>
              </div>
            );
          case "link":
            return (
              <div key={key} className={styles.row}>
                <dt>{entry.title}</dt>
                <dd>
                  <a
                    href={entry.url}
                    onClick={(event) => {
                      event.preventDefault();
                      onOpenUrl(entry.url);
                    }}
                  >
                    {entry.text}
                  </a>
                </dd>
              </div>
            );
          case "tags":
            return (
              <div key={key} className={styles.row}>
                <dt>{entry.title}</dt>
                <dd className={styles.tags}>
                  {entry.tags.map((tag) => (
                    <Tag key={tag}>{tag}</Tag>
                  ))}
                </dd>
              </div>
            );
          default:
            return null;
        }
      })}
    </dl>
  );
}
