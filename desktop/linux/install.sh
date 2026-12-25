#!/bin/sh
# Installs Kodescape Shell for you alone, without root: sh install.sh. Removes it again with: sh install.sh --remove
set -eu
cd "$(dirname "$0")"
to=${PREFIX:-$HOME/.local}
remove() {
    rm -rf "$to/share/kodescape-shell/web" "$to/share/doc/kodescape-shell"
    rm -f "$to/bin/kodescape-shell" "$to/share/applications/kodescape-shell.desktop" "$to/share/icons/hicolor/512x512/apps/kodescape-shell.png"
}
remove
if [ "${1:-}" = --remove ]; then
    echo "Removed. Your vault is still in ${XDG_DATA_HOME:-$HOME/.local/share}/kodescape-shell; delete that folder if you do not need it."
    exit
fi
mkdir -p "$to/bin" "$to/share"
cp -r bin/. "$to/bin/"
cp -r share/. "$to/share/"
# Not every desktop looks for programs in this folder.
sed "s#^Exec=.*#Exec=\"$to/bin/kodescape-shell\"#" share/applications/kodescape-shell.desktop >"$to/share/applications/kodescape-shell.desktop"
echo "Installed. Open Kodescape Shell from your menu, or run $to/bin/kodescape-shell"
if command -v ldd >/dev/null && ldd "$to/bin/kodescape-shell" | grep -q "not found"; then
    echo "Something it needs is missing: WebKitGTK 4.1. Install libwebkit2gtk-4.1-0 (Debian, Ubuntu), webkit2gtk4.1 (Fedora) or webkit2gtk-4.1 (Arch)."
fi
