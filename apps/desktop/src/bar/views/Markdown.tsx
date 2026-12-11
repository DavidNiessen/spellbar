import { memo } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import styles from "./Markdown.module.css";

export interface MarkdownProps {
  markdown: string;
  /** Opens a link in the default browser. */
  onOpenUrl(url: string): void;
}

/**
 * Renders a view's Markdown. Raw HTML is not rendered (it shows as text), links open in the
 * default browser instead of navigating the bar, and only embedded (`data:`) images load:
 * Glinto makes no network requests on a view's behalf.
 */
export const Markdown = memo(function Markdown({ markdown, onOpenUrl }: MarkdownProps) {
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
    img: ({ src, alt }) =>
      typeof src === "string" && src.startsWith("data:image/") ? (
        <img src={src} alt={alt ?? ""} />
      ) : (
        <span className={styles.blockedImage}>{alt || "Image"}</span>
      ),
  };
  return (
    <div className={styles.markdown}>
      <ReactMarkdown remarkPlugins={[remarkGfm]} components={components}>
        {markdown}
      </ReactMarkdown>
    </div>
  );
});
