/** Prefix of the images views show from the backend, such as `media:clipboard/42`. */
export const MEDIA_SCHEME = "media:";

/**
 * True for a `media:` path the backend may serve: segments of letters, digits, `-`, `_` and
 * `.`, without `..`. Anything else could reach outside the scheme's paths once made a URL.
 */
export function isMediaPath(path: string): boolean {
  return /^[A-Za-z0-9_-]+(\/[A-Za-z0-9_.-]+)*$/.test(path) && !path.split("/").includes("..");
}

/** A `#rrggbb` or `#rrggbbaa` color, as `Icon::Color` carries. */
export function isHexColor(color: string): boolean {
  return /^#(?:[0-9a-f]{6}|[0-9a-f]{8})$/i.test(color);
}
