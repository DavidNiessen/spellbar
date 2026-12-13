#!/bin/bash
# @spellbar.schemaVersion 1
# @spellbar.title Time In…
# @spellbar.description Pick a city and see its time
# @spellbar.mode dmenu
# @spellbar.icon 🕰️
# @spellbar.packageName Utilities
#
# A dmenu script: the first run prints one choice per line. When you pick one, the script
# runs again with the choice as its last argument, in SPELLBAR_CHOICE and on standard input.
# What it prints then is shown in the HUD (one line), or as a new list (several lines).

if [ -z "$SPELLBAR_CHOICE" ]; then
  cat <<'CITIES'
Auckland
Berlin
Chicago
Dubai
Hong Kong
London
Los Angeles
Mumbai
New York
Paris
São Paulo
Singapore
Sydney
Tokyo
CITIES
  exit 0
fi

case "$SPELLBAR_CHOICE" in
  Auckland) zone=Pacific/Auckland ;;
  Berlin) zone=Europe/Berlin ;;
  Chicago) zone=America/Chicago ;;
  Dubai) zone=Asia/Dubai ;;
  "Hong Kong") zone=Asia/Hong_Kong ;;
  London) zone=Europe/London ;;
  "Los Angeles") zone=America/Los_Angeles ;;
  Mumbai) zone=Asia/Kolkata ;;
  "New York") zone=America/New_York ;;
  Paris) zone=Europe/Paris ;;
  "São Paulo") zone=America/Sao_Paulo ;;
  Singapore) zone=Asia/Singapore ;;
  Sydney) zone=Australia/Sydney ;;
  Tokyo) zone=Asia/Tokyo ;;
  *) echo "Unknown city: $SPELLBAR_CHOICE" >&2; exit 1 ;;
esac
echo "$SPELLBAR_CHOICE: $(TZ=$zone date '+%H:%M, %A')"
