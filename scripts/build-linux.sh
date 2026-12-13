#!/bin/sh
# Linux build entry point (Windows uses bat\*.bat and the npm scripts without "-linux").
#
#   scripts/build-linux.sh sidecar    the backend with its _internal into src-tauri/bin
#   scripts/build-linux.sh ui         the iced UI, then the AppImage around it and the sidecar staged
#                                     by "sidecar" (native/vrct-ui/target/appimage/VRCT-x86_64.AppImage)
#   scripts/build-linux.sh appimage   sidecar, then ui
#
# Neither Node.js nor Tauri is used on Linux. AppImage layout: the UI is /usr/bin/VRCT, the sidecar
# /usr/bin/VRCT-sidecar with _internal beside it as /usr/bin/_internal (the sidecar's RPATH is
# $ORIGIN/_internal). Writable data goes to $VRCT_DATA_DIR, else $XDG_DATA_HOME/vrct, else
# ~/.local/share/vrct.
#
# appimagetool: $APPIMAGETOOL, else appimagetool on PATH, else the pinned release below, downloaded
# once and checked against its SHA-256. The AppImage runtime is always the pinned one below (the
# static type2 runtime: needs fusermount, not libfuse2), so appimagetool downloads nothing itself.
set -eu

triple=x86_64-unknown-linux-gnu
root=$(cd "$(dirname "$0")/.." && pwd)
uidir=$root/native/vrct-ui
out=$uidir/target/appimage

tool_url=https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage
tool_sha256=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
runtime_url=https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
runtime_sha256=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d

sidecar() {
    cd "$root/native"
    cargo xtask fetch-native
    cargo build --release -p vrct-backend --bin VRCT-sidecar
    cargo xtask stage-sidecar --release --out ../src-tauri/bin --exe-name "VRCT-sidecar-$triple"
}

# fetch <url> <sha256> <file>: downloads <url> to <file> unless a file with that SHA-256 is there
fetch() {
    if ! echo "$2  $3" | sha256sum -c - >/dev/null 2>&1; then
        mkdir -p "${3%/*}"
        curl -fsSL --retry 3 -o "$3.part" "$1"
        echo "$2  $3.part" | sha256sum -c - >/dev/null || { rm -f "$3.part"; echo "SHA-256 mismatch: $1" >&2; exit 1; }
        mv "$3.part" "$3"
        chmod +x "$3"
    fi
}

ui() {
    staged=$root/src-tauri/bin
    [ -x "$staged/VRCT-sidecar-$triple" ] && [ -d "$staged/_internal" ] ||
        { echo "No staged sidecar in $staged: run $0 sidecar first" >&2; exit 1; }
    cd "$uidir"
    cargo build --release --bin VRCT

    appdir=$out/VRCT.AppDir
    rm -rf "$appdir"
    mkdir -p "$appdir/usr/bin"
    cp target/release/VRCT "$appdir/usr/bin/VRCT"
    cp "$staged/VRCT-sidecar-$triple" "$appdir/usr/bin/VRCT-sidecar"
    cp -a "$staged/_internal" "$appdir/usr/bin/_internal"
    cp "$root/src-tauri/icons/128x128.png" "$appdir/VRCT.png"
    ln -s VRCT.png "$appdir/.DirIcon"
    # a script, not a symlink: the process is then named VRCT, not AppRun
    printf '#!/bin/sh\nexec "$(dirname "$0")/usr/bin/VRCT" "$@"\n' > "$appdir/AppRun"
    chmod +x "$appdir/AppRun"
    cat > "$appdir/VRCT.desktop" <<END
[Desktop Entry]
Type=Application
Name=VRCT
Comment=Speech-to-text and translation for VRChat
Exec=VRCT
Icon=VRCT
Terminal=false
Categories=Utility;
StartupWMClass=VRCT
END

    tool=${APPIMAGETOOL:-$(command -v appimagetool || true)}
    if [ -z "$tool" ]; then
        tool=$out/tools/appimagetool-1.9.1-x86_64.AppImage
        fetch "$tool_url" "$tool_sha256" "$tool"
    fi
    runtime=$out/tools/runtime-20251108-x86_64
    fetch "$runtime_url" "$runtime_sha256" "$runtime"

    appimage=$out/VRCT-x86_64.AppImage
    rm -f "$appimage"
    # extract-and-run: appimagetool is itself an AppImage, and FUSE may be missing (containers)
    ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$tool" --no-appstream --runtime-file "$runtime" "$appdir" "$appimage"
    rm -rf "$appdir"
    ls -l "$appimage"
}

case "${1:-}" in
sidecar) sidecar ;;
ui) ui ;;
appimage)
    sidecar
    ui
    ;;
*)
    echo "usage: $0 sidecar | ui | appimage" >&2
    exit 2
    ;;
esac
