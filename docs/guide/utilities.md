# Text tools, timers, colors and the dictionary

## Text tools

**Transform Text** works on the text you selected, else the clipboard, else what you type.
It lists every transform with a live preview of the result; ↵ pastes it over your selection,
⌘↵ copies it. Transforms that cannot apply, such as Base64 decoding text that is not Base64,
are marked.

- **Case**: lower, upper, title, sentence, swap, camel, Pascal, snake, constant and kebab
  case, and slugify.
- **Lines and spaces**: sort (either way), reverse lines or text, remove duplicate lines,
  trim and collapse whitespace.
- **Encoding**: Base64, URL and HTML encode and decode; format and minify JSON.
- **Hashes**: MD5, SHA-1, SHA-256 and SHA-512.
- **Time**: Unix timestamps and ISO 8601 dates, each into the other.

Every transform is also a command of its own (type `camel case`). Next to them: count
characters, words and lines, validate JSON, and generate UUIDs, ULIDs, passwords,
lorem ipsum and random numbers.

## Timers

Type a duration: `timer 10m tea`, `25m`, `1h30`, `90 seconds` or `at 9:30`. The bar answers
with the end time; ↵ starts it. **Timers** lists running countdowns and stopwatches, and
**Pomodoro** runs work and break sessions. Timers survive a restart, show the next one to end
in the tray, and finish with a notification and a sound.

## Colors

Type a color, `#ff8800`, `rgb(255 136 0)`, `hsl(…)`, `oklch(…)` or `color teal`, and the bar
shows a swatch with its other formats. **Pick Color** picks any pixel on screen with a loupe:
arrow keys move by one pixel (ten with Shift), ↵ picks. Picked colors go to **Color History**
and copy as HEX, RGB, HSL, OKLCH, SwiftUI or a CSS variable.

Picking on Wayland goes through the desktop's screenshot portal.

## Dictionary

Type `define serendipity`, `meaning of ephemeral` or `ubiquitous definition` for a definition
right in the bar, or use **Define Word**. On macOS the system dictionary answers. Elsewhere
Spellbar uses Open English WordNet, which it offers to download once (about 11 MB, checked
against a fixed checksum); unknown words get spelling suggestions.
