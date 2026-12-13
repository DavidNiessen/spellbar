# Clipboard history

Spellbar keeps what you copy so you can find and paste it again: text, rich text, links,
colors, images and files. Open **Clipboard History** from root search, or type `c ` and a few
letters to search it directly.

## Using it

- Type to search; the dropdown filters by type (text, links, colors, images).
- ↵ pastes the clip into the app you were using, ⌘↵ copies it.
- The detail pane shows the clip with the app it came from, its type, size and how often you
  copied it.
- **Pin** (⌘⇧P) keeps a clip at the top, and pinned clips are never removed by age.
- **Paste as Plain Text** drops formatting.
- **Delete Clip** (Ctrl+X) removes one; **Clear History** removes all.

## Paste in sequence

**Paste Sequentially** starts from a clip and queues it and every clip copied after it, oldest
first. Each time you paste in another app, the next clip moves onto the clipboard. Copying
something else, or **Stop Paste Sequence**, ends it.

## Privacy

The history never leaves your computer and is encrypted on disk, with the key in the system's
credential store.

- Copies that apps mark as concealed or transient are skipped, and so are known password
  managers.
- Add apps whose copies should never be kept in Settings › Clipboard › Excluded Apps.
- Choose how long clips are kept (30 days by default) and how many (1000).
- Turn the history off entirely in the same place.

The settings are `[clipboard]` in `settings.toml`: `history`, `keep-days`, `max-items`,
`exclude-apps` and `ignore-passwords`.
