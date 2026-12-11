import type { Backend } from "../ipc/backend";
import type { EmojiProbe } from "../ipc/types";

/** Fonts that draw emoji on each platform, in the order the picker's tiles use them. */
const EMOJI_FONTS = '"Apple Color Emoji", "Segoe UI Emoji", "Noto Color Emoji", sans-serif';
const SIZE = 32;

/**
 * Whether the system's emoji font draws `glyph` as one colored image. A missing emoji shows
 * as a monochrome box (or hex digits), and a missing sequence falls apart into several
 * images, which makes it wider than a single emoji.
 */
export function drawsEmoji(context: CanvasRenderingContext2D, glyph: string): boolean {
  context.clearRect(0, 0, SIZE * 3, SIZE);
  context.font = `${SIZE * 0.75}px ${EMOJI_FONTS}`;
  context.textBaseline = "top";
  const reference = context.measureText("\u{1F600}").width;
  const width = context.measureText(glyph).width;
  if (reference > 0 && width > reference * 1.5) return false;
  context.fillStyle = "#000";
  context.fillText(glyph, 0, 0);
  const { data } = context.getImageData(0, 0, SIZE * 3, SIZE);
  for (let i = 0; i < data.length; i += 4) {
    const [r = 0, g = 0, b = 0, a = 0] = [data[i], data[i + 1], data[i + 2], data[i + 3]];
    if (a > 32 && (Math.abs(r - g) > 24 || Math.abs(g - b) > 24 || Math.abs(r - b) > 24)) {
      return true;
    }
  }
  return false;
}

/**
 * The newest version whose probe the font draws, counting up from the oldest and stopping at
 * the first gap (fonts add versions in order). `null` when nothing can be measured, so the
 * picker shows everything rather than guess.
 */
export function newestDrawn(
  probes: EmojiProbe[],
  draws: (glyph: string) => boolean,
): string | null {
  let newest: string | null = null;
  for (const probe of probes) {
    if (!draws(probe.glyph)) break;
    newest = probe.version;
  }
  return newest;
}

/** Measures the emoji font and tells the main process which emoji the picker can show. */
export async function reportEmojiSupport(backend: Backend): Promise<void> {
  const canvas = document.createElement("canvas");
  canvas.width = SIZE * 3;
  canvas.height = SIZE;
  let context: CanvasRenderingContext2D | null = null;
  try {
    context = canvas.getContext("2d", { willReadFrequently: true });
  } catch {
    context = null;
  }
  if (!context) return;
  const probes = await backend.emojiProbes();
  if (probes.length === 0) return;
  // An emoji font that draws nothing in color (or a canvas that can't be read) tells us
  // nothing; leave the picker unfiltered.
  const ctx = context;
  if (!drawsEmoji(ctx, probes[0]?.glyph ?? "\u{1F600}")) return;
  await backend.setEmojiSupport(newestDrawn(probes, (glyph) => drawsEmoji(ctx, glyph)));
}
