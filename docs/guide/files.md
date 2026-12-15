# Files

Spellbar keeps its own index of file and folder names, so file search answers as you type
and works the same on every system. It indexes the folders you choose (your home folder by
default) and follows changes live.

## Finding files

- In root search, files appear in the **Files** section when the name matches well.
- **Search Files** (or the `f` scope: type `f ` and a name) searches only files and folders,
  with a filter for the kind and a preview of the selected file. It is also a fallback: when a
  query finds little, **Search Files** at the end of the list opens it with the query.
- Files that match equally well are listed with the most recently modified first, then by
  name, with numbers in order (`file-2` before `file-10`), in Search Files, the `f` scope and
  root search alike.
- **Recent Files** lists what you opened lately, from the system's list and Spellbar's own.

## Operators

Add operators to a query to narrow it; a query with operators searches only files.

| Operator | Example | Matches |
| --- | --- | --- |
| `kind:` | `kind:pdf`, `kind:image`, `kind:pdf\|image` | a kind of file, or an extension |
| `ext:` | `ext:md,txt` | these extensions |
| `in:` | `in:projects`, `in:~/Documents` | a folder anywhere above the file, or a path |
| `modified:` | `modified:today`, `modified:<7d`, `modified:2026-01..2026-03` | when it last changed |
| `size:` | `size:>10mb`, `size:1mb..5mb` | its size |
| `content:` | `budget content:marmalade` | text inside the file, or in an image |

For example `invoice kind:pdf modified:this-year`. A space after the colon is fine too
(`content: budget`), and quotes keep a value with spaces together (`in:"My Projects"`).

## File contents

**Search File Contents** (the `fc` scope, or `content:` in a query, such as `content:compost`)
finds files by the words inside them. Each result shows the passage where the words were
found, with the words emphasised, and the detail says whether they were in the file's text or
in the text recognized in an image. Settings › Files › File Contents in Root Search also adds
content matches to root search.

Two indexes answer, and their results are merged with each file listed once:

- **Spellbar's content index** reads the files in your indexed folders: text, Markdown and
  source code, RTF, PDF, Word, Excel and PowerPoint, OpenDocument files, and the text in
  images and screenshots. It runs in the background at low priority, follows changes as they
  happen and, on a laptop, waits for a charger before reading many files.
- **The system's content index**: the metadata index on macOS, Windows Search on Windows and
  LocalSearch on GNOME. It also finds files outside your indexed folders.

In Settings › Files › Content Index you can turn either off, choose which kinds of files are
read, set the largest file read (25 MB), leave folders out, and see how many files were read,
with **Rebuild Content Index** to read everything again. The index stays on your computer;
the privacy dashboard shows its size and clears it.

### Text in images

Images are read with the system's text recognition: Vision on macOS and Windows OCR on
Windows (it uses the languages in Windows' Language & region settings). On Linux, install
Tesseract (`tesseract-ocr` on Debian and Ubuntu, `tesseract` on Fedora and Arch) with the
language packages you need; Settings says when it is missing. Scanned PDFs are not run through
text recognition.

## Actions

Open (↵), Open With…, Show in File Manager (⌘⇧F), Quick Look or preview (⌘Y), Copy File,
Copy Path, Move to Trash (Ctrl+X, after a confirmation) and Save as Quicklink.

## What is indexed

Settings › Files chooses the folders and whether hidden files are included. Spellbar honours
`.gitignore` and `.ignore` files, skips build and dependency folders, and reads
`file-index.ignore` in the configuration folder: `.gitignore` syntax, applied to every folder,
with `!` lines to bring back what the built-in rules leave out. The index costs about 50 bytes
per file and is kept between starts.

The content index reads only files the file index lists, minus the folders left out under
Settings › Files › Folders Not Read; it keeps up to 1 MB of text per file. The settings are in
`[files]` of `settings.toml`: `content-index`, `system-content-search`, `content-kinds`
(`"text"`, `"code"`, `"pdf"`, `"office"`, `"images"`), `content-max-mb`, `content-excluded` and
`pause-on-battery`.
