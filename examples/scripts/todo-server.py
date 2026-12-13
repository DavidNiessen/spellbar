#!/usr/bin/env python3
# @spellbar.schemaVersion 1
# @spellbar.title Todos
# @spellbar.description A small todo list that lives in a JSON-RPC process
# @spellbar.mode jsonrpc
# @spellbar.icon ✅
# @spellbar.packageName Productivity
#
# A JSON-RPC script: Spellbar starts it once when the command opens and keeps it running
# while the list is shown. Each line on standard input is a JSON-RPC 2.0 message from
# Spellbar; each line on standard output is an answer. Spellbar asks:
#
#   initialize {protocolVersion, adapter, arguments}  -> {title, placeholder} (optional)
#   query      {query, arguments}                     -> a JSON item list
#   action     {item: {id, title, arg}, action, value, query} -> what to do next
#   shutdown   (notification)                         -> exit
#
# The todos are kept in ~/.spellbar-todos.json.

import json
import os
import sys

STORE = os.path.expanduser("~/.spellbar-todos.json")


def load():
    try:
        with open(STORE, encoding="utf-8") as file:
            return json.load(file)
    except (OSError, ValueError):
        return []


def save(todos):
    with open(STORE, "w", encoding="utf-8") as file:
        json.dump(todos, file, indent=2)


def query(params):
    text = params.get("query", "").strip()
    todos = load()
    items = [
        {
            "id": str(index),
            "title": todo,
            "arg": str(index),
            "icon": "⬜",
            "actions": [
                {"title": "Done", "type": "run", "value": "done"},
                {"title": "Copy", "type": "copy", "value": todo, "shortcut": "mod+c"},
            ],
        }
        for index, todo in enumerate(todos)
        if text.lower() in todo.lower()
    ]
    if text and text not in todos:
        items.insert(
            0,
            {
                "id": "add",
                "title": f"Add “{text}”",
                "icon": "➕",
                "arg": text,
                "actions": [{"title": "Add Todo", "type": "run", "value": "add"}],
            },
        )
    return {
        "items": items,
        "empty": "Nothing to do. Type to add a todo.",
    }


def action(params):
    item = params.get("item", {})
    todos = load()
    if params.get("value") == "add":
        todos.append(item.get("arg", ""))
        save(todos)
        return {"type": "query", "query": ""}
    if params.get("value") == "done":
        index = int(item.get("arg", "-1"))
        if 0 <= index < len(todos):
            done = todos.pop(index)
            save(todos)
            return {"type": "hud", "message": f"Done: {done}"}
    return {"type": "keep"}


def answer(message):
    method = message.get("method")
    params = message.get("params") or {}
    if method == "initialize":
        return {"title": "Todos", "placeholder": "Search or add a todo"}
    if method == "query":
        return query(params)
    if method == "action":
        return action(params)
    raise LookupError(method)


for line in sys.stdin:
    try:
        message = json.loads(line)
    except ValueError:
        continue
    if message.get("method") == "shutdown":
        break
    if "id" not in message:
        continue  # Another notification: nothing to answer.
    try:
        reply = {"jsonrpc": "2.0", "id": message["id"], "result": answer(message)}
    except LookupError:
        reply = {
            "jsonrpc": "2.0",
            "id": message["id"],
            "error": {"code": -32601, "message": "Method not found"},
        }
    print(json.dumps(reply), flush=True)
