# Bookmarks, contacts and calendars

## Bookmarks and history

Spellbar reads the bookmarks of Chrome, Edge, Brave, Vivaldi, Arc, Chromium, Firefox and
Safari, including Flatpak and Snap installs. Bookmarks appear in root search in their own
section (or with the `b` scope) and open in the browser they came from.

**Search Browser History** searches your history when you open it; to add history to root
search, set `[browsers] history-in-root = true`. On macOS, **Search Browser Tabs** lists the
tabs open in Safari and Chromium browsers that are running.

Settings › Browsers lists every profile found and why one could not be read. Safari needs the
Full Disk Access permission. Nothing is read from a browser you do not use.

## Contacts

**Search Contacts** finds people in your system's address book and in vCard files
(`[contacts] folders`, else `~/.contacts` and `~/.local/share/contacts`, where CardDAV sync
tools keep them). Root search matches names, organisations, email addresses and phone numbers.
↵ opens the contact; actions write an email, call, copy a detail or open it in your contacts
app.

## Calendars

**My Schedule** shows today and the next seven days from your system's calendars and
iCalendar files (`[calendar] folders`, else `~/.calendars` and `~/.local/share/calendars`),
with repeating events expanded in their own time zone. **Join Next Meeting** opens the video
call link of the meeting that is running or about to start. Settings › Contacts & Calendar
turns both on and off and hides calendars you do not want.

Spellbar never fetches calendar subscriptions from the internet.
