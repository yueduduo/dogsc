#!/usr/bin/env bash
# Build on Ubuntu 20.04 to keep the glibc and GTK runtime requirements compatible.
set -euo pipefail
umask 022
cd "$(dirname "$0")"

case "${1:-}" in
    "") cargo build --release --locked --bins ;;
    --no-build) ;;
    *) printf 'Usage: %s [--no-build]\n' "$0" >&2; exit 2 ;;
esac

release="${CARGO_TARGET_DIR:-target}/release"
for binary in dogsc dogsc-mcp; do
    if [[ ! -x "$release/$binary" ]]; then
        printf 'Missing release binary %s\n' "$release/$binary" >&2
        exit 1
    fi
done
version="$(awk -F '"' '/^version = / {print $2; exit}' Cargo.toml)-1"
arch="$(dpkg --print-architecture)"
stage="$(mktemp -d)"
trap 'rm -r -- "$stage"' EXIT
chmod 0755 "$stage"
install -d -m 0755 "$stage/DEBIAN" dist
install -Dm755 -t "$stage/usr/bin" "$release/dogsc" "$release/dogsc-mcp"
install -Dm644 ../LICENSE "$stage/usr/share/doc/dogsc/copyright"
install -Dm644 Resources/AppIconMaster.png "$stage/usr/share/pixmaps/dogsc.png"
for size in 16 22 24 32 48 64 128 256 512; do
    icon_dir="$stage/usr/share/icons/hicolor/${size}x${size}/apps"
    install -d -m 0755 "$icon_dir"
    ffmpeg -hide_banner -loglevel error -y -i Resources/AppIconMaster.png \
        -vf "scale=${size}:${size}:flags=lanczos" -frames:v 1 -pix_fmt rgba \
        "$icon_dir/dogsc.png"
    chmod 0644 "$icon_dir/dogsc.png"
done
# Keep the original fonts and their separate licensing notice private to DogSC.
(
    cd Resources/Fonts
    sha256sum --check --strict SHA256SUMS
    install -Dm644 -t "$stage/usr/share/dogsc/Fonts" \
        AlibabaPuHuiTi-3-{55-Regular,65-Medium,75-SemiBold}.otf LICENSE.txt
)
install -d -m 0755 "$stage/usr/share/applications"
desktop="$stage/usr/share/applications/dogsc.desktop"
cat > "$desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=DogSC
GenericName=Screen Recorder
GenericName[zh_CN]=屏幕录制
Comment=Record your screen and edit the timeline
Comment[zh_CN]=录制屏幕并剪辑视频
Exec=dogsc gui
Icon=dogsc
StartupWMClass=dogsc
Terminal=false
Categories=AudioVideo;Video;Recorder;
Keywords=screen;capture;record;editor;
Keywords[zh_CN]=录屏;剪辑;视频;
DESKTOP
if command -v desktop-file-validate >/dev/null; then
    desktop-file-validate "$desktop"
fi
for script in postinst postrm; do
    cat > "$stage/DEBIAN/$script" <<'HOOK'
#!/bin/sh
set -e
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q /usr/share/applications || true
fi
HOOK
    chmod 0755 "$stage/DEBIAN/$script"
done
cat > "$stage/DEBIAN/control" <<CONTROL
Package: dogsc
Version: $version
Architecture: $arch
Section: video
Priority: optional
Maintainer: DogSC contributors <noreply@github.com>
Homepage: https://github.com/laogou717/dogsc
Installed-Size: $(du -sk "$stage/usr" | cut -f1)
Depends: libc6 (>= 2.31), libgcc-s1, libfontconfig1, libgtk-3-0 (>= 3.24), libxkbcommon-x11-0, libvulkan1, libxcb1, libgstreamer1.0-0 (>= 1.16), libgstreamer-plugins-base1.0-0, gstreamer1.0-plugins-base, gstreamer1.0-plugins-good, gstreamer1.0-libav, gstreamer1.0-pulseaudio, ffmpeg (>= 7:4.2), x11-xserver-utils, pulseaudio-utils, util-linux, coreutils, xdg-utils
Recommends: fonts-noto-cjk, xdg-desktop-portal, xdg-desktop-portal-gtk
Description: DogSC desktop recorder and editor for Ubuntu 20.04
 Capture Xorg screens, regions and windows with optional camera and audio,
 edit the timeline in GPUI or through MCP, and export using FFmpeg.
CONTROL

dpkg-deb --root-owner-group -Zxz --build "$stage" "dist/dogsc_${version}_${arch}.deb"
