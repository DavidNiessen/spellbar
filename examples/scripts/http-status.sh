#!/bin/bash
# @spellbar.schemaVersion 1
# @spellbar.title HTTP Status Codes
# @spellbar.description Look up what an HTTP status code means
# @spellbar.mode list
# @spellbar.icon 🌐
# @spellbar.packageName Developer
# @spellbar.keywords ["http", "status", "code"]
#
# A list script: it prints a JSON item list once, and Spellbar filters it as you type.
# Enter copies the code; ⌘↵ / Ctrl+↵ opens its page on the MDN web docs.

item() {
  local code=$1 name=$2 detail=$3
  printf '{"title":"%s %s","subtitle":"%s","arg":"%s","keywords":["%s"],' \
    "$code" "$name" "$detail" "$code" "$name"
  printf '"detail":"## %s %s\\n\\n%s","actions":[' "$code" "$name" "$detail"
  printf '{"title":"Copy Code","type":"copy"},'
  printf '{"title":"Open Documentation","type":"open","value":"https://developer.mozilla.org/docs/Web/HTTP/Status/%s","shortcut":"mod+enter"}' "$code"
  printf ']}'
}

printf '{"placeholder":"Search status codes","items":['
first=1
while IFS='|' read -r code name detail; do
  [ -z "$code" ] && continue
  [ $first -eq 0 ] && printf ','
  first=0
  item "$code" "$name" "$detail"
done <<'CODES'
200|OK|The request succeeded.
201|Created|The request succeeded and a new resource was created.
204|No Content|There is no content to send for this request.
301|Moved Permanently|The resource has a new permanent URL, given in the Location header.
302|Found|The resource is temporarily at another URL.
304|Not Modified|The cached version is still current.
400|Bad Request|The server cannot process the request because of a client error.
401|Unauthorized|Authentication is needed to get the resource.
403|Forbidden|The client is known but has no right to the resource.
404|Not Found|The server cannot find the resource.
409|Conflict|The request conflicts with the current state of the server.
418|I'm a teapot|The server refuses to brew coffee with a teapot.
422|Unprocessable Content|The request was well-formed but has semantic errors.
429|Too Many Requests|The client sent too many requests in a given time.
500|Internal Server Error|The server met a situation it does not know how to handle.
502|Bad Gateway|The gateway got an invalid response from the upstream server.
503|Service Unavailable|The server is not ready: down for maintenance or overloaded.
504|Gateway Timeout|The gateway did not get a response in time.
CODES
printf ']}\n'
