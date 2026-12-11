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
  HardDrive,
  Hash,
  Info,
  Link,
  Lock,
  LogOut,
  type LucideIcon,
  Moon,
  Percent,
  Power,
  RotateCcw,
  Ruler,
  Search,
  Settings,
  Smile,
  Sparkles,
  Star,
  SunMoon,
  Terminal,
  TextCursorInput,
  Timer,
  Trash,
  Trash2,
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
  "hard-drive": HardDrive,
  hash: Hash,
  help: CircleHelp,
  info: Info,
  link: Link,
  lock: Lock,
  "log-out": LogOut,
  moon: Moon,
  percent: Percent,
  power: Power,
  "rotate-ccw": RotateCcw,
  ruler: Ruler,
  search: Search,
  settings: Settings,
  smile: Smile,
  sparkles: Sparkles,
  star: Star,
  "sun-moon": SunMoon,
  terminal: Terminal,
  text: TextCursorInput,
  timer: Timer,
  trash: Trash,
  "trash-2": Trash2,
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
