#!/bin/sh
# Build VRCT and install it for the current user, without root.
#
#   scripts/install-linux.sh             build the AppImage, then install it
#   scripts/install-linux.sh uninstall   remove what the install put in place (settings and models stay)
#
# Installs: ~/.local/bin/vrct-linux (the AppImage), an application menu entry "VRCT" and its icon.
# Settings and models are in $XDG_DATA_HOME/vrct (~/.local/share/vrct); neither command touches them.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}
# vrct-linux, not vrct: that name may already be a launcher of the Windows build under Wine
bin=$HOME/.local/bin/vrct-linux
desktop=$data/applications/vrct-linux.desktop
icon=$data/icons/hicolor/128x128/apps/vrct-linux.png

if [ "${1:-}" = uninstall ]; then
    rm -f "$bin" "$desktop" "$icon"
    echo "Removed VRCT. Settings and models are still in $data/vrct"
    exit 0
fi
[ $# -eq 0 ] || { echo "usage: $0 [uninstall]" >&2; exit 2; }

missing=
for tool in cargo npm pkg-config; do
    command -v "$tool" >/dev/null || missing="$missing $tool"
done
[ -n "$missing" ] || pkg-config --exists webkit2gtk-4.1 || missing=" webkit2gtk-4.1"
if [ -n "$missing" ]; then
    echo "Missing:$missing" >&2
    echo "Rust: https://rustup.rs   Node.js with npm: https://nodejs.org   On Debian or Ubuntu also:" >&2
    echo "  sudo apt install build-essential cmake pkg-config curl wget file libwebkit2gtk-4.1-dev libxdo-dev \\" >&2
    echo "    libssl-dev libayatana-appindicator3-dev librsvg2-dev libasound2-dev" >&2
    exit 1
fi

cd "$root"
[ -d node_modules ] || npm ci
sh scripts/build-linux.sh appimage
appimage=$(echo src-tauri/target/release/bundle/appimage/*.AppImage)

mkdir -p "${bin%/*}" "${desktop%/*}" "${icon%/*}"
# copy, then rename: a VRCT that is running keeps its old file
cp "$appimage" "$bin.new"
chmod +x "$bin.new"
mv "$bin.new" "$bin"
cp src-tauri/icons/128x128.png "$icon"
cat > "$desktop" <<END
[Desktop Entry]
Type=Application
Name=VRCT
Comment=Speech-to-text and translation for VRChat
Exec="$bin"
Icon=$icon
Terminal=false
Categories=Utility;
END

echo
echo "Installed. Start VRCT from the application menu, or run: $bin"
case ":$PATH:" in
*":$HOME/.local/bin:"*) echo "(vrct-linux is enough: ~/.local/bin is on your PATH)" ;;
esac
# an AppImage mounts itself with FUSE 2
ldconfig -p 2>/dev/null | grep -q 'libfuse\.so\.2' ||
    echo "Warning: libfuse2 is not installed, so the AppImage will not start (Ubuntu 24.04: sudo apt install libfuse2t64)"
