#!/usr/bin/env bash
# Smoke-test the actual release files in a disposable display and home directory.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ $# -ne 1 ]]; then echo "Usage: $0 dist/dogsc_VERSION_ARCH.deb" >&2; exit 2; fi
work="$(mktemp -d)"
trap 'rm -r -- "$work"' EXIT
dpkg-deb --extract "$1" "$work/app"
mkdir -m 700 "$work/home" "$work/runtime"
cd "$work/home"
export HOME="$work/home" XDG_RUNTIME_DIR="$work/runtime" XDG_SESSION_TYPE=x11
export XDG_CONFIG_HOME="$HOME/config" XDG_CACHE_HOME="$HOME/cache" XDG_DATA_HOME="$HOME/data"
export LANG=zh_CN.UTF-8 LANGUAGE=zh_CN GDK_BACKEND=x11 PULSE_SERVER="unix:$work/no-pulse" PATH="$work/app/usr/bin:$PATH"
unset DISPLAY WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS
xvfb-run -a -s '-screen 0 1280x800x24 -nolisten tcp' dbus-run-session -- bash -eu <<'INNER'
dogsc doctor
xsetroot -solid '#234678'
project="$(dogsc record --folder "$HOME" --name 冒烟验证 --seconds 1.5 --region 30,42,640,360 --fps 30 --no-cursor --no-clicks)"
[[ -s "$project/project.json" ]]
[[ ! -e "$project/events/pointer.jsonl" ]]
dogsc export "$project" "$HOME/out.mp4"
ffprobe -v error -select_streams v:0 -show_entries stream=codec_name,width,height,avg_frame_rate -of csv=p=0 "$HOME/out.mp4" | grep -Fx 'h264,640,360,30/1'
ffmpeg -nostdin -v error -xerror -i "$HOME/out.mp4" -f null -
dogsc gui "$project" &
editor=$!
trap 'kill "$editor" 2>/dev/null || true; wait "$editor" || true' EXIT
for attempt in {1..60}; do
    kill -0 "$editor"
    if xwininfo -root -tree | grep -E '"dogsc" "Dogsc".*[0-9]{4}x[0-9]+'; then
        break
    fi
    sleep 0.1
done
xwininfo -root -tree | grep -Eq '"dogsc" "Dogsc".*[0-9]{4}x[0-9]+'
printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"project_summary","arguments":{}}}' |
    timeout 10 dogsc-mcp "$project" | grep -F '冒烟验证' | grep -F '\"live\":true'
INNER
