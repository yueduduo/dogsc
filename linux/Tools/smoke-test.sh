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
export NO_AT_BRIDGE=1 GIO_USE_VFS=local KWIN_COMPOSE=N
unset DISPLAY WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS SESSION_MANAGER
xvfb-run -a -s '-screen 0 1280x800x24 -nolisten tcp' dbus-run-session -- bash -eu -o pipefail <<'INNER'
dogsc doctor
xsetroot -solid '#234678'
project="$(dogsc record --folder "$HOME" --name 冒烟验证 --seconds 1.5 --region 30,42,640,360 --fps 30 --no-cursor --no-clicks)"
[[ -s "$project/project.json" ]]
[[ ! -e "$project/events/pointer.jsonl" ]]
dogsc export "$project" "$HOME/out.mp4"
ffprobe -v error -select_streams v:0 -show_entries stream=codec_name,width,height,avg_frame_rate -of csv=p=0 "$HOME/out.mp4" | grep -Fx 'h264,640,360,30/1'
ffmpeg -nostdin -v error -xerror -i "$HOME/out.mp4" -f null -
# GPUI needs a managed, visible X11 window before it will present the first
# frame. Start the manager after capture so the source stays deterministic.
if command -v openbox >/dev/null; then
    openbox --sm-disable >"$HOME/wm.log" 2>&1 &
elif command -v kwin_x11 >/dev/null; then
    kwin_x11 --replace >"$HOME/wm.log" 2>&1 &
else
    echo "The GPUI smoke test needs openbox or kwin_x11." >&2
    exit 1
fi
wm=$!
cleanup() {
    if [[ -n "${editor:-}" ]]; then
        kill "$editor" 2>/dev/null || true
        wait "$editor" 2>/dev/null || true
    fi
    kill "$wm" 2>/dev/null || true
    wait "$wm" 2>/dev/null || true
}
trap cleanup EXIT
for attempt in {1..80}; do
    if LC_ALL=C xprop -root _NET_SUPPORTING_WM_CHECK | grep -q 'window id # 0x'; then break; fi
    sleep 0.1
done
LC_ALL=C xprop -root _NET_SUPPORTING_WM_CHECK | grep -q 'window id # 0x' || { cat "$HOME/wm.log"; exit 1; }

# CI may supply a software Vulkan ICD through VK_ICD_FILENAMES. Check pixels
# inside the client, not just the window title or the WM's decoration.
dogsc gui "$project" &
editor=$!
painted=false
for attempt in {1..100}; do
    kill -0 "$editor"
    client=$(LC_ALL=C xprop -root _NET_ACTIVE_WINDOW | awk '/window id #/ {print $NF}')
    if [[ "$client" == 0x* && "$client" != 0x0 ]] &&
       LC_ALL=C xprop -id "$client" _NET_WM_PID 2>/dev/null | grep -q " = $editor$"; then
        geometry=$(LC_ALL=C xwininfo -id "$client")
        width=$(awk '$1=="Width:" {print $2}' <<<"$geometry")
        x=$(awk '$1=="Absolute" && $2=="upper-left" && $3=="X:" {print $4}' <<<"$geometry")
        y=$(awk '$1=="Absolute" && $2=="upper-left" && $3=="Y:" {print $4}' <<<"$geometry")
        if (( width >= 900 && x >= 0 && y >= 0 )) &&
           ffmpeg -nostdin -v error -f x11grab -draw_mouse 0 -video_size 640x110 \
               -i "$DISPLAY+$x,$y" -frames:v 1 -pix_fmt gray -f rawvideo - |
               od -An -tu1 -v | awk '{for(i=1;i<=NF;i++) seen[$i]=1} END {exit length(seen)<16}'; then
            painted=true
            break
        fi
    fi
    sleep 0.1
done
if ! "$painted"; then
    echo "The editor did not paint. Verify the Vulkan ICD and the X11 window manager." >&2
    xwininfo -root -tree >&2
    exit 1
fi
printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"project_summary","arguments":{}}}' |
    timeout 10 dogsc-mcp "$project" | grep -F '冒烟验证' | grep -F '\"live\":true'
INNER
