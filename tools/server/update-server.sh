#!/usr/bin/env bash
# Runs on the server, uploaded by tools/deploy-server.ps1 next to <server folder>/gametable-server.new.
#
#   bash update-server.sh trial  <server folder> <port>   try the new build against a copy of the data
#   bash update-server.sh deploy <server folder> <port>   trial, back up, swap in the new build, restart
#
# No sudo: gametable.service runs the server as this user with Restart=always and KillSignal=SIGINT,
# so replacing the executable and sending the running server SIGINT makes systemd start the new
# build about 5 seconds later. If it doesn't start listening, the old build is put back.
set -euo pipefail

mode=${1:?trial or deploy}
server_folder=${2:?server folder}
port=${3:-51234}
TRIAL_PORT=51299
new_build="$server_folder/gametable-server.new"
live_build="$server_folder/gametable-server"
data_folder="$server_folder/data"

step() { echo "==> $*"; }

# Starts the new build on TRIAL_PORT against a copy of the database (no games, so it starts at
# once) and checks it reaches its listening line.
trial_new_build() {
  step "Trying the new build on port $TRIAL_PORT with a copy of the database"
  local trial_folder
  trial_folder=$(mktemp -d)
  mkdir -p "$trial_folder/games"
  cp "$data_folder"/cardflux.db* "$trial_folder/" 2>/dev/null || true
  timeout -s INT 10 "$new_build" --data "$trial_folder" --port "$TRIAL_PORT" > "$trial_folder/output.txt" 2>&1 || true
  sed 's/^/   /' "$trial_folder/output.txt"
  local listening=0
  grep -q "listening on port $TRIAL_PORT" "$trial_folder/output.txt" && listening=1
  rm -rf "$trial_folder"
  if [ "$listening" != 1 ]; then
    echo "The new build didn't start; the live server was not touched." >&2
    exit 1
  fi
}

main_pid() { systemctl show -p MainPID --value gametable; }

# Stops the running server cleanly; systemd starts whatever executable is in place again.
restart_service() {
  local old_pid
  old_pid=$(main_pid)
  [ "$old_pid" != 0 ] && kill -INT "$old_pid"
  for _ in $(seq 1 60); do kill -0 "$old_pid" 2>/dev/null || break; sleep 0.5; done
  for _ in $(seq 1 60); do
    local new_pid
    new_pid=$(main_pid)
    if [ "$new_pid" != 0 ] && [ "$new_pid" != "$old_pid" ]; then return; fi
    sleep 1
  done
}

# Waits (up to 10 minutes: it reads every game file first) for the service's listening line.
wait_until_listening() {
  local since=$1
  for _ in $(seq 1 120); do
    if journalctl -u gametable --since "$since" --no-pager | grep -q "listening on port $port"; then return 0; fi
    if ! systemctl is-active --quiet gametable; then return 1; fi
    sleep 5
  done
  return 1
}

[ -x "$new_build" ] || { echo "Missing $new_build" >&2; exit 1; }
trial_new_build
if [ "$mode" = trial ]; then
  rm -f "$new_build"
  step "Trial finished; the live server was not touched."
  exit 0
fi

backup_folder="$HOME/backups/$(date -u +%Y%m%d-%H%M%S)"
step "Backing up the old build and the database to $backup_folder"
mkdir -p "$backup_folder"
cp -p "$live_build" "$backup_folder/gametable-server"
cp -p "$data_folder"/cardflux.db* "$backup_folder/"

step "Swapping in the new build and restarting"
started_at=$(date '+%Y-%m-%d %H:%M:%S')
mv "$new_build" "$live_build"
restart_service
if wait_until_listening "$started_at"; then
  journalctl -u gametable --since "$started_at" --no-pager | grep "gametable-server\[" | sed 's/^/   /' | tail -25
  step "Deployed."
  exit 0
fi

echo "The new build didn't start listening; putting the old one back." >&2
journalctl -u gametable --since "$started_at" --no-pager | tail -25 >&2
cp -p "$backup_folder/gametable-server" "$live_build"
started_at=$(date '+%Y-%m-%d %H:%M:%S')
restart_service
wait_until_listening "$started_at" && echo "The old build is running again." >&2
exit 1
