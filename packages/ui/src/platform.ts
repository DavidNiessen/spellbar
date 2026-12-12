/** Desktop platforms Spellbar runs on. */
export type Platform = "macos" | "windows" | "linux";

/** Best guess of the platform from the user agent, for contexts without a host (website, tests). */
export function detectPlatform(
  userAgent: string = globalThis.navigator?.userAgent ?? "",
): Platform {
  if (/Mac|iPhone|iPad/.test(userAgent)) return "macos";
  if (/Windows/.test(userAgent)) return "windows";
  return "linux";
}
