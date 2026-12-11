import {
  AppWindow,
  ArrowRightLeft,
  Banknote,
  Binary,
  Calculator,
  Calendar,
  CircleHelp,
  Clipboard,
  Clock,
  Command,
  Copy,
  File,
  Folder,
  FolderOpen,
  Globe,
  Hash,
  type LucideIcon,
  Percent,
  Power,
  Ruler,
  Search,
  Settings,
  Sparkles,
  Star,
  Terminal,
  TextCursorInput,
  Timer,
  Zap,
} from "lucide-react";

/**
 * Glinto's glyph set: the names providers and plugins may use for `Icon::Glyph`. Names are
 * stable API; the drawing behind a name may change.
 */
const GLYPHS = {
  app: AppWindow,
  banknote: Banknote,
  binary: Binary,
  calculator: Calculator,
  calendar: Calendar,
  clipboard: Clipboard,
  clock: Clock,
  command: Command,
  convert: ArrowRightLeft,
  copy: Copy,
  file: File,
  folder: Folder,
  "folder-open": FolderOpen,
  globe: Globe,
  hash: Hash,
  help: CircleHelp,
  percent: Percent,
  power: Power,
  ruler: Ruler,
  search: Search,
  settings: Settings,
  sparkles: Sparkles,
  star: Star,
  terminal: Terminal,
  text: TextCursorInput,
  timer: Timer,
  zap: Zap,
} satisfies Record<string, LucideIcon>;

/** A glyph name from Glinto's set. */
export type GlyphName = keyof typeof GLYPHS;

/** True when `name` is a known glyph. */
export function isGlyphName(name: string): name is GlyphName {
  return Object.hasOwn(GLYPHS, name);
}

export interface GlyphProps {
  /** Glyph name; unknown names draw a neutral placeholder. */
  name: string;
  size?: number;
  className?: string;
}

/** Draws a glyph with the set's 1.75 px stroke. Decorative: hidden from screen readers. */
export function Glyph({ name, size = 18, className }: GlyphProps) {
  const Icon = isGlyphName(name) ? GLYPHS[name] : Command;
  return (
    <Icon
      size={size}
      strokeWidth={1.75}
      className={className}
      aria-hidden="true"
      focusable="false"
    />
  );
}
