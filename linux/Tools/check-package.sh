#!/usr/bin/env bash
# Verify a locally built .deb without installing it or using a desktop session.
set -euo pipefail
if [[ $# != 1 || ! -f "$1" ]]; then
    printf 'Usage: %s dogsc_VERSION_ARCH.deb\n' "$0" >&2
    exit 2
fi
deb="$(realpath "$1")"
root="$(cd "$(dirname "$0")/.." && pwd)"
resources="$root/Resources"
stage="$(mktemp -d)"
trap 'rm -r -- "$stage"' EXIT
dpkg-deb --info "$deb"
[[ "$(dpkg-deb --field "$deb" Package)" == dogsc ]]
[[ "$(dpkg-deb --field "$deb" Architecture)" == "$(dpkg --print-architecture)" ]]
version="$(dpkg-deb --field "$deb" Version)"
dpkg-deb --extract "$deb" "$stage"
usr="$stage/usr"
cmp "$root/../LICENSE" "$usr/share/doc/dogsc/copyright"
cmp "$resources/AppIconMaster.png" "$usr/share/pixmaps/dogsc.png"
for size in 16 22 24 32 48 64 128 256 512; do
    icon="$usr/share/icons/hicolor/${size}x${size}/apps/dogsc.png"
    [[ -f "$icon" ]]
    dims="$(ffprobe -v error -select_streams v:0 -show_entries stream=width,height -of csv=p=0:s=x "$icon")"
    [[ "$dims" == "${size}x${size}" ]] || { printf 'Unexpected icon size %s for %s\n' "$dims" "$icon" >&2; exit 1; }
done
fonts="$usr/share/dogsc/Fonts"
cmp "$resources/Fonts/LICENSE.txt" "$fonts/LICENSE.txt"
(cd "$fonts" && sha256sum --check --strict "$resources/Fonts/SHA256SUMS")
desktop="$usr/share/applications/dogsc.desktop"
desktop-file-validate "$desktop"
grep -Fxq 'Exec=dogsc gui' "$desktop"
grep -Fxq 'Icon=dogsc' "$desktop"
grep -Fxq 'StartupWMClass=dogsc' "$desktop"
ctrl="$stage/control"
mkdir -p "$ctrl"
dpkg-deb --control "$deb" "$ctrl"
for script in postinst postrm; do
    [[ -x "$ctrl/$script" ]]
done
for binary in dogsc dogsc-mcp; do
    path="$usr/bin/$binary"
    [[ -x "$path" ]]
    # Check each binary's actual symbol requirements, including the MCP host.
    glibc="$(objdump -T "$path" | grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' | sort -Vu | tail -1)"
    if ! dpkg --compare-versions "${glibc#GLIBC_}" le 2.31; then
        printf '%s requires %s, incompatible with Ubuntu 20.04\n' "$binary" "$glibc" >&2
        exit 1
    fi
    if [[ "$("$path" --version)" != "$binary ${version%-*}" ]]; then
        printf '%s does not match Debian package version %s\n' "$binary" "$version" >&2
        exit 1
    fi
    "$path" --help >/dev/null
done
mkdir -m 700 "$stage/home" "$stage/runtime"
cd "$stage/home"
env -u WAYLAND_DISPLAY -u DISPLAY HOME="$stage/home" XDG_RUNTIME_DIR="$stage/runtime" \
    XDG_SESSION_TYPE=x11 PULSE_SERVER="unix:$stage/no-pulse" DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent \
    xvfb-run -a -s '-screen 0 640x480x24 -nolisten tcp' "$usr/bin/dogsc" doctor
printf 'Verified %s\n' "$deb"
