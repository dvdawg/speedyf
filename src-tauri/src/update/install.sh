#!/bin/sh
# SpeedyF's installer (src-tauri/src/update/helper.rs starts it as the app
# quits after Restart to Update). Swaps the staged build in, opens it, and
# waits for it to paint a window; puts the previous app back if it never does,
# or if anything else goes wrong. Whatever happens, an app that opens is left
# in place, and result.json says how it went for the next launch to report.
#
#   install.sh <pid> <staged app> <installed app> <state dir> <commit>
#
# SPEEDYF_OPEN and SPEEDYF_WAIT_SECONDS exist for the tests.

pid=$1
staged=$2
target=$3
state=$4
commit=$5
open_cmd=${SPEEDYF_OPEN:-open}
wait_secs=${SPEEDYF_WAIT_SECONDS:-60}
log="$state/install.log"

# What gets swapped: the whole app when its folder can take new entries, or
# else, for an app the user owns in a folder they can't write to (a
# non-admin account's /Applications), the app's Contents inside it.
if [ -w "$(dirname "$target")" ]; then
  from=$staged
  into=$target
else
  from=$staged/Contents
  into=$target/Contents
fi
new="$into.new"
old="$into.old"
bad="$into.bad"

mkdir -p "$state"

say() {
  printf '%s %s\n' "$(date '+%Y-%m-%d %H:%M:%S')" "$*" >>"$log"
}

# result <outcome> <message>: the messages are fixed sentences without
# quotes or backslashes, and the commit is hex, so this is valid JSON.
result() {
  printf '{"outcome":"%s","commit":"%s","message":"%s"}\n' "$1" "$commit" "$2" \
    >"$state/result.json.tmp" && mv "$state/result.json.tmp" "$state/result.json"
  say "result: $1: $2"
}

launch() {
  say "opening $1"
  "$open_cmd" "$1" >>"$log" 2>&1
}

copy() {
  if command -v ditto >/dev/null 2>&1; then
    ditto "$1" "$2"
  else
    cp -Rp "$1" "$2"
  fi
}

running() {
  pgrep -f "$target/Contents/MacOS/" >/dev/null 2>&1
}

say "installing $commit from $from into $into"

# 1. Wait for SpeedyF to quit. If it doesn't, touch nothing: it is still open.
waited=0
while kill -0 "$pid" 2>/dev/null; do
  if [ "$waited" -ge "$wait_secs" ]; then
    result failed "SpeedyF didn't quit, so the update wasn't installed."
    exit 1
  fi
  sleep 1
  waited=$((waited + 1))
done

# 2. Copy the new build next to the installed one.
rm -rf "$new"
if ! copy "$from" "$new" >>"$log" 2>&1; then
  rm -rf "$new"
  result failed "SpeedyF couldn't copy the update into place, so it kept the previous version."
  launch "$target"
  exit 1
fi

# 3. Swap them, putting the old one back if the second move fails.
rm -rf "$old"
if ! mv "$into" "$old" >>"$log" 2>&1; then
  rm -rf "$new"
  result failed "SpeedyF couldn't move the previous version aside, so it kept it."
  launch "$target"
  exit 1
fi
if ! mv "$new" "$into" >>"$log" 2>&1; then
  mv "$old" "$into" >>"$log" 2>&1
  rm -rf "$new"
  result failed "SpeedyF couldn't move the update into place, so it kept the previous version."
  launch "$target"
  exit 1
fi

# 4. Open it and wait for its first window (the app writes "started" then).
rm -f "$state/started"
: >"$state/waiting"
launch "$target"
waited=0
while [ ! -e "$state/started" ] && [ "$waited" -lt "$wait_secs" ]; do
  sleep 1
  waited=$((waited + 1))
done
rm -f "$state/waiting"

# 5. It started: say so first (the new build is waiting to hear), then
# remove the previous version and the staged copy.
if [ -e "$state/started" ]; then
  rm -f "$state/started"
  result installed "SpeedyF was updated."
  rm -rf "$old" "$staged"
  exit 0
fi

# 6. It didn't: stop it and put the previous version back.
say "the new build didn't start within $wait_secs seconds"
pkill -TERM -f "$target/Contents/MacOS/" >/dev/null 2>&1
waited=0
while running && [ "$waited" -lt 5 ]; do
  sleep 1
  waited=$((waited + 1))
done
pkill -KILL -f "$target/Contents/MacOS/" >/dev/null 2>&1
rm -rf "$bad"
if mv "$into" "$bad" >>"$log" 2>&1 && mv "$old" "$into" >>"$log" 2>&1; then
  rm -rf "$bad"
  result rolledBack "The new build didn't start, so SpeedyF put the previous version back."
else
  # Leave whichever app is still at the target path.
  [ -e "$into" ] || mv "$bad" "$into" >>"$log" 2>&1
  result failed "The new build didn't start, and SpeedyF couldn't put the previous version back. It is beside the app, with .old at the end of its name."
fi
launch "$target"
exit 0
