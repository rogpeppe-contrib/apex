#!/bin/bash
# Drive apex-ui in a nested Xephyr, isolated from the user's own apex:
# private HOME, XDG_* and APEX_SOCKET under $W, binaries copied into $W/bin
# (so a rebuild mid-run doesn't swap the daemon out from under the UI).
#
#   ui.sh start [ARGS...]   build, copy binaries, start Xephyr and apex-ui
#   ui.sh stop              kill everything this script started
#   ui.sh shot [NAME]       screenshot the Xephyr screen to $W/shots/NAME.png
#   ui.sh key KEYS...       xdotool key into the apex-ui window (e.g. ctrl+shift+r)
#   ui.sh type TEXT         xdotool type into the apex-ui window
#   ui.sh click X Y [BTN]   click at X,Y on the Xephyr screen (button 1 default)
#   ui.sh log [N]           the UI's state log, last N lines, times as HH:MM:SS
#   ui.sh daemon            the pid of the isolated daemon
#   ui.sh env               print the environment the UI runs in (to eval)
#   ui.sh run CMD...        run a command in that environment (e.g. apex ls)
#
# Environment: W (workspace dir, default /tmp/apex-ui-test-$USER),
# APEX_DISPLAY (default :77), APEX_GEOM (default 1200x800),
# APEX_NOBUILD=1 to skip cargo build, APEX_BIN=DIR to take apex-ui and apex
# from DIR instead of target/debug (implies APEX_NOBUILD).
set -euo pipefail

W=${W:-/tmp/apex-ui-test-$USER}
DISP=${APEX_DISPLAY:-:77}
GEOM=${APEX_GEOM:-1200x800}
REPO=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)

env_vars() {
	cat <<EOF
export DISPLAY=$DISP
export HOME=$W/home
export XDG_STATE_HOME=$W/state
export XDG_CONFIG_HOME=$W/config
export XDG_DATA_HOME=$W/data
export XDG_CACHE_HOME=$W/cache
export XDG_RUNTIME_DIR=$W/run
export TMPDIR=$W/tmp
export APEX_SOCKET=$W/a.sock
export PATH=$W/bin:$PATH
unset WAYLAND_DISPLAY
EOF
}

in_env() {
	eval "$(env_vars)"
	"$@"
}

ui_window() {
	in_env xdotool search --sync --onlyvisible --pid "$(cat "$W/ui.pid")" | head -1
}

case ${1:-} in
start)
	shift
	if [ -e "$W/xephyr.pid" ] && kill -0 "$(cat "$W/xephyr.pid")" 2>/dev/null; then
		echo "already running; ui.sh stop first" >&2
		exit 1
	fi
	if [ -z "${APEX_NOBUILD:-}${APEX_BIN:-}" ]; then
		(cd "$REPO" && cargo build -q -p apex-client -p apex-cli)
	fi
	mkdir -p "$W"/{bin,home,state,config,data,cache,run,tmp,shots}
	chmod 700 "$W/run"
	bin=${APEX_BIN:-$REPO/target/debug}
	cp "$bin/apex-ui" "$bin/apex" "$W/bin/"
	if command -v rc >/dev/null; then
		cp "$(command -v rc)" "$W/bin/"
	fi
	Xephyr "$DISP" -screen "$GEOM" -ac -br -noreset >"$W/xephyr.log" 2>&1 &
	echo $! >"$W/xephyr.pid"
	for _ in $(seq 50); do
		DISPLAY=$DISP xdpyinfo >/dev/null 2>&1 && break
		sleep 0.1
	done
	(in_env "$W/bin/apex-ui" "$@" >"$W/ui.log" 2>&1) &
	# the subshell's pid is not the UI's: find the UI by its path
	for _ in $(seq 50); do
		pid=$(pgrep -f "^$W/bin/apex-ui" | head -1 || true)
		[ -n "$pid" ] && break
		sleep 0.1
	done
	echo "$pid" >"$W/ui.pid"
	ui_window >/dev/null
	echo "W=$W display=$DISP ui pid=$pid"
	;;
stop)
	for f in ui xephyr; do
		[ -e "$W/$f.pid" ] && kill "$(cat "$W/$f.pid")" 2>/dev/null || true
		rm -f "$W/$f.pid"
	done
	# the daemon and its children: only those running from $W/bin; a
	# daemon wedged on its event loop doesn't act on SIGTERM
	pkill -f "^$W/bin/apex" 2>/dev/null || true
	for _ in $(seq 20); do
		pgrep -f "^$W/bin/apex" >/dev/null || break
		timeout 0.1 tail -f /dev/null || true
	done
	pkill -9 -f "^$W/bin/apex" 2>/dev/null || true
	;;
shot)
	name=${2:-$(date +%H%M%S)}
	in_env import -window root "$W/shots/$name.png"
	echo "$W/shots/$name.png"
	;;
key)
	shift
	win=$(ui_window)
	in_env xdotool windowactivate --sync "$win" 2>/dev/null || in_env xdotool windowfocus --sync "$win"
	in_env xdotool key --clearmodifiers "$@"
	;;
type)
	shift
	win=$(ui_window)
	in_env xdotool windowfocus --sync "$win"
	in_env xdotool type --delay 20 "$*"
	;;
click)
	in_env xdotool mousemove "$2" "$3" click "${4:-1}"
	;;
log)
	tail -n "${2:-30}" "$W/state/apex/log" 2>/dev/null | grep -v ' saved ' | while read -r ts rest; do
		echo "$(date -d "@$ts" +%T) $rest"
	done
	;;
daemon)
	pgrep -f "^$W/bin/apex .*server|^apex .*server" -u "$USER" -a | while read -r pid _; do
		if tr '\0' '\n' <"/proc/$pid/environ" 2>/dev/null | grep -qx "APEX_SOCKET=$W/a.sock"; then
			echo "$pid"
		fi
	done
	;;
env)
	env_vars
	;;
run)
	shift
	in_env "$@"
	;;
*)
	sed -n '2,/^set /p' "$0" | sed '$d; s/^# \{0,1\}//'
	exit 2
	;;
esac
