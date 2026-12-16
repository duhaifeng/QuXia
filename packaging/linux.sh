#!/usr/bin/env bash
set -euo pipefail
[[ $(uname -s) == Linux ]] || { echo "Linux required" >&2; exit 1; }
source "$(dirname "$0")/native.sh"

libs=$(readelf -d "$binary")
if [[ $libs == *libwebkit* ]]; then
    echo "Refusing to package a WebKit build: $binary" >&2
    exit 1
fi

arch=$(dpkg --print-architecture)
deb="qu-xia_${version}_${arch}.deb"
root="$work/pkg"
install -Dm755 "$binary" "$root/usr/bin/quxia"
install -Dm644 packaging/icon.png "$root/usr/share/icons/hicolor/512x512/apps/quxia.png"
mkdir -p "$root/usr/share/applications" "$root/DEBIAN" "$work/debian"
cat > "$root/usr/share/applications/QuXia.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=QuXia
Comment=Local music player
Comment[zh_CN]=本地音乐播放器
Exec=quxia
Icon=quxia
Terminal=false
Categories=AudioVideo;Audio;Music;Player;
EOF

# Resolve direct dependencies (including the distro's ALSA ABI) with dpkg-dev.
# Glow, winit and rfd also open libraries at runtime, outside the ELF dependency list.
cat > "$work/debian/control" <<'EOF'
Source: qu-xia

Package: qu-xia
Architecture: any
EOF
linked=$(cd "$work" && dpkg-shlibdeps -O pkg/usr/bin/quxia)
cat > "$root/DEBIAN/control" <<EOF
Package: qu-xia
Version: $version
Architecture: $arch
Maintainer: QuXia <quxia@localhost>
Section: sound
Priority: optional
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: ${linked#shlibs:Depends=}, libegl1, libgl1, libwayland-client0, libwayland-cursor0, libwayland-egl1, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcursor1, libxi6, libdbus-1-3, xdg-desktop-portal
Recommends: xdg-desktop-portal-gtk | xdg-desktop-portal-backend, fonts-noto-cjk
Description: QuXia local music player
EOF

dpkg-deb --build --root-owner-group -Zxz "$root" "$work/$deb"
mv -f "$work/$deb" "$out/$deb"
echo "$out/$deb"
