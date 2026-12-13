# Files

Spellbar keeps its own index of file and folder names, so file search answers as you type
and works the same on every system. It indexes the folders you choose (your home folder by
default) and follows changes live.

## Finding files

- In root search, files appear in the **Files** section when the name matches well.
- **Search Files** (or the `f` scope: type `f ` and a name) searches only files and folders,
  with a filter for the kind and a preview of the selected file.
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
| `content:` | `budget content:marmalade` | text inside the file, through the system's search index |

For example `invoice kind:pdf modified:this-year`.

## File contents

**Search File Contents** (the `fc` scope, or `content:` in a query) asks the index the
operating system already keeps: the metadata index on macOS, Windows Search on Windows and
LocalSearch on GNOME. Settings › Files can also add content matches to root search.

## Actions

Open (↵), Open With…, Show in File Manager (⌘⇧O), Quick Look or preview (⌘Y), Copy File,
Copy Path, Move to Trash (Ctrl+X, after a confirmation) and Save as Quicklink.

## What is indexed

Settings › Files chooses the folders and whether hidden files are included. Spellbar honours
`.gitignore` and `.ignore` files, skips build and dependency folders, and reads
`file-index.ignore` in the configuration folder: `.gitignore` syntax, applied to every folder,
with `!` lines to bring back what the built-in rules leave out. The index costs about 50 bytes
per file and is kept between starts.
