#!/bin/bash
# @spellbar.schemaVersion 1
# @spellbar.title Find Files by Name
# @spellbar.description Search your home folder by file name as you type
# @spellbar.mode list
# @spellbar.filter script
# @spellbar.icon 🔎
# @spellbar.packageName Files
#
# A list script that filters itself: with `@spellbar.filter script` Spellbar runs it again
# for every query, passing the text as the last argument and in SPELLBAR_QUERY, and shows
# the items it prints. Rows with a `path` open the file on Enter and can be revealed.

query=${SPELLBAR_QUERY:-${1:-}}
if [ ${#query} -lt 2 ]; then
  printf '{"items":[],"empty":"Type two letters or more"}\n'
  exit 0
fi

python3 - "$query" <<'PY'
import json, os, sys

query = sys.argv[1].lower()
home = os.path.expanduser("~")
items = []
for root, dirs, files in os.walk(home):
    # Hidden folders, dependency folders and deep trees are slow and rarely what you want.
    depth = os.path.relpath(root, home).count(os.sep)
    dirs[:] = [
        d for d in dirs
        if depth < 5 and not d.startswith(".") and d not in ("node_modules", "target")
    ]
    for name in files:
        if query in name.lower():
            path = os.path.join(root, name)
            items.append({
                "title": name,
                "subtitle": os.path.relpath(root, home),
                "path": path,
            })
            if len(items) >= 50:
                break
    if len(items) >= 50:
        break
print(json.dumps({"items": items, "empty": "No file names match"}))
PY
