# Quicklinks

A quicklink opens a link, a folder or an app link with the words you type. Make one for the
sites you search, the folders you open and the deep links of other apps.

## Creating quicklinks

**Create Quicklink** asks for a name, the link, an optional app to open it with and an icon.
Put `{argument}` where your words go:

```text
https://www.example.org/search?q={argument}
~/Projects/{argument name="Project"}
```

Up to three arguments are asked right in the search field. Values in web links are
percent-encoded; add `| raw` to keep a value as typed. A link that reads `{selection}` uses the
text selected in the app you came from. All [placeholders](snippets.md#placeholders) work.

**Browse Quicklink Presets** adds ready-made search engines and sites as ordinary
quicklinks, and **Save as Quicklink** on a file or folder makes one from it.

Quicklinks live in `quicklinks.toml`: `[[quicklinks]]` tables with `name`, `link` and
optionally `open-with` and `icon`.

**Settings › Quicklinks** lists them with a search field. Click one to change its name, link,
app or icon, or **New Quicklink** to add one; the form explains the placeholders and says what
to fix before anything is saved, and **Delete Quicklink…** removes it. **File** shows
`quicklinks.toml` as it is, to edit it in place; it is saved only when it can be read.
