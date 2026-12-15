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

## Text and QR codes in images

Spellbar reads the text in images you copy, such as a screenshot, so you can find the clip by
a word in it. Its row is titled with the start of that text (or the image size while there is
none), the preview shows the text under the image, and **Copy Text** (⌘⇧C / Ctrl+Shift+C)
copies it. When an image holds a QR code, the preview shows what it says, with **Open QR Code
Link** (⌘O / Ctrl+O) for a link and **Copy QR Code Content** (⌘⇧Q / Ctrl+Shift+Q).

Text is read with the system's text recognition (on Linux with Tesseract, when it is
installed; see [Files](files.md#text-in-images)). QR codes are read by Spellbar itself, on
every system. All of it happens on your computer, and the text is stored encrypted with the
clip. Turn it off in Settings › Clipboard › Text in Images.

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
`exclude-apps`, `ignore-passwords` and `recognize-text`.
