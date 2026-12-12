import { memo } from "react";
import ReactMarkdown, { type Components, defaultUrlTransform } from "react-markdown";
import remarkGfm from "remark-gfm";
import { MEDIA_SCHEME } from "../../ipc/media";
import styles from "./Markdown.module.css";

export interface MarkdownProps {
  markdown: string;
  /** Opens a link in the default browser. */
  onOpenUrl(url: string): void;
  /** URL of a `media:` image (see `Backend.mediaUrl`); `null` blocks it. */
  mediaUrl(path: string): string | null;
}

/** Keeps `media:` image sources for the `img` renderer; sanitizes every other URL. */
function urlTransform(url: string, key: string): string {
  if (key === "src" && url.startsWith(MEDIA_SCHEME)) return url;
  return defaultUrlTransform(url);
}

/**
 * Renders a view's Markdown. Raw HTML is not rendered (it shows as text), links open in the
 * default browser instead of navigating the bar, and only embedded (`data:`) images and the
 * app's own `media:` images load: Spellbar makes no network requests on a view's behalf.
 */
export const Markdown = memo(function Markdown({ markdown, onOpenUrl, mediaUrl }: MarkdownProps) {
  const components: Components = {
    a: ({ href, children }) => (
      <a
        href={href}
        onClick={(event) => {
          event.preventDefault();
          if (href) onOpenUrl(href);
        }}
      >
        {children}
      </a>
    ),
    img: ({ src, alt }) => {
      const url =
        typeof src !== "string"
          ? null
          : src.startsWith("data:image/")
            ? src
            : src.startsWith(MEDIA_SCHEME)
              ? mediaUrl(src.slice(MEDIA_SCHEME.length))
              : null;
      return url ? (
        <img
          src={url}
          alt={alt ?? ""}
          decoding="async"
          draggable={false}
          className={
            typeof src === "string" && src.startsWith(`${MEDIA_SCHEME}contact/`)
              ? styles.avatar
              : undefined
          }
        />
      ) : (
        <span className={styles.blockedImage}>{alt || "Image"}</span>
      );
    },
  };
  return (
    <div className={styles.markdown}>
      <ReactMarkdown
        remarkPlugins={[remarkGfm]}
        components={components}
        urlTransform={urlTransform}
      >
        {markdown}
      </ReactMarkdown>
    </div>
  );
});
