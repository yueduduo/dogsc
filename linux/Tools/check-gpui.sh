#!/usr/bin/env bash
# Never send test input to an inherited display, session bus or home directory.
set -euo pipefail
cd "$(dirname "$0")/.."
target="$(realpath "${CARGO_TARGET_DIR:-target}")"
export DOGSC_GPUI_BIN="${DOGSC_GPUI_BIN:-$target/debug/dogsc}"
export DOGSC_GPUI_OUT="${DOGSC_GPUI_OUT:-$PWD/dist/gpui}"
mkdir -p "$DOGSC_GPUI_OUT"
cargo build --locked --bin dogsc --example gpui-check
export DOGSC_ICON_REPORT="$DOGSC_GPUI_OUT/icons.js"
work="$(mktemp -d)"
trap 'rm -r -- "$work"' EXIT
export HOME="$work" XDG_CONFIG_HOME="$work/config" XDG_RUNTIME_DIR="$work" XDG_DATA_HOME="$work/data" XDG_CACHE_HOME="$work/cache" PULSE_SERVER="unix:$work/no-pulse" XDG_SESSION_TYPE=x11 GTK_THEME="${GTK_THEME:-Adwaita:dark}"
export NO_AT_BRIDGE=1 GIO_USE_VFS=local KWIN_COMPOSE=N
unset DISPLAY WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS SESSION_MANAGER IBUS_ADDRESS IBUS_USE_PORTAL XMODIFIERS
if [[ ${DOGSC_TEST_PINYIN:-0} == 1 ]]; then
    export DOGSC_SCALES=1 LANG=zh_CN.UTF-8 LC_ALL=zh_CN.UTF-8
    export XMODIFIERS=@im=ibus GTK_IM_MODULE=ibus QT_IM_MODULE=ibus
fi
for scale in ${DOGSC_SCALES:-1 1.25 1.5 2}; do
  export GPUI_X11_SCALE_FACTOR="$scale" XDG_CONFIG_HOME="$work/config-$scale"
  case "$scale" in
    1) screen=1440x900 ;;
    1.25) screen=1800x1125 ;;
    1.5) screen=2160x1350 ;;
    2) screen=2880x1800 ;;
    *) echo "Unsupported test scale $scale" >&2; exit 2 ;;
  esac
  xvfb-run -a -s "-screen 0 ${screen}x24 -nolisten tcp" dbus-run-session -- bash -eu -c '
    if command -v openbox >/dev/null; then
        openbox --sm-disable >"$HOME/wm.log" 2>&1 &
    else
        kwin_x11 --replace >"$HOME/wm.log" 2>&1 &
    fi
    wm=$!
    trap "kill $wm 2>/dev/null || true; wait $wm 2>/dev/null || true" EXIT
    for n in {1..60}; do
        if xprop -root _NET_SUPPORTING_WM_CHECK | grep -q "window id"; then break;fi
        sleep .1
    done
    kill -0 "$wm" || { cat "$HOME/wm.log"; exit 1; }
    if [[ ${DOGSC_TEST_PINYIN:-0} == 1 ]]; then
        # This bus, HOME, X11 server and input method are private to this test.
        gsettings set org.freedesktop.ibus.general preload-engines "[\"pinyin\"]"
        gsettings set org.freedesktop.ibus.general use-global-engine true
        ibus-daemon -dx --address="unix:tmpdir=$HOME" --panel=disable --emoji-extension=disable --cache=none
        for n in {1..80}; do
            if xprop -root XIM_SERVERS | grep -qi ibus; then break; fi
            sleep .1
        done
        IBUS_ADDRESS="$(ibus address)"
        [[ "$IBUS_ADDRESS" == *"$HOME/"* ]] || exit 1
        export IBUS_ADDRESS
        trap "ibus exit || true; kill $wm 2>/dev/null || true; wait $wm 2>/dev/null || true" EXIT
    fi
    DOGSC_TEST_XVFB="$DISPLAY" "$1"
  ' _ "$target/debug/examples/gpui-check"
done
