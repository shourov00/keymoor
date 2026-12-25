#!/bin/bash
# package.sh <version> <program> <folder for the packages>. Runs inside linux.Dockerfile.
set -euo pipefail
version=$1 program=$2 out=$3
deb=$(dpkg --print-architecture) rpm=$(uname -m)
summary="SSH and SFTP client with terminals, a file browser and server monitoring"
mkdir -p "$out"

root=/pack/usr
install -Dm755 "$program" "$root/bin/kodescape-shell"
mkdir -p "$root/share/kodescape-shell"
cp -r build/linux/web "$root/share/kodescape-shell/web"
install -Dm644 desktop/linux/kodescape-shell.desktop "$root/share/applications/kodescape-shell.desktop"
install -Dm644 desktop/linux/icon.png "$root/share/icons/hicolor/512x512/apps/kodescape-shell.png"
install -Dm644 -t "$root/share/doc/kodescape-shell" LICENSE Licenses.txt
find /pack -type d -exec chmod 755 {} +
find "$root/share" -type f -exec chmod 644 {} +

name="Kodescape-Shell-$version-linux-$rpm"
mkdir -p "/tar/$name"
cp -r /pack/usr/. "/tar/$name/"
install -m755 desktop/linux/install.sh "/tar/$name/install.sh"
tar -C /tar --owner=0 --group=0 -czf "$out/$name.tar.gz" "$name"

cp -r /pack /deb
mkdir /deb/DEBIAN
cat >/deb/DEBIAN/control <<END
Package: kodescape-shell
Version: $version
Architecture: $deb
Maintainer: Fazley Rabbi <43615391+shourov00@users.noreply.github.com>
Installed-Size: $(du -sk /pack | cut -f1)
Depends: libwebkit2gtk-4.1-0, libgtk-3-0t64 | libgtk-3-0, libc6 (>= 2.34), libudev1, ca-certificates
Recommends: xdg-utils, xdg-user-dirs
Section: net
Priority: optional
Homepage: https://github.com/shourov00/kodescape-shell
Description: $summary
 Hosts, keys and snippets are kept in an encrypted vault on this computer.
END
dpkg-deb --root-owner-group -Zxz --build /deb "$out/kodescape-shell_${version}_$deb.deb" >/dev/null

cat >/spec <<END
Name: kodescape-shell
Version: $version
Release: 1
Summary: $summary
License: Apache-2.0
URL: https://github.com/shourov00/kodescape-shell
AutoReqProv: no
Requires: webkit2gtk4.1, gtk3, glibc >= 2.34, systemd-libs, ca-certificates
Recommends: xdg-utils, xdg-user-dirs
%description
Hosts, keys and snippets are kept in an encrypted vault on this computer.
%install
cp -r /pack/. %{buildroot}
%files
/usr/bin/kodescape-shell
/usr/share/kodescape-shell
/usr/share/doc/kodescape-shell
/usr/share/applications/kodescape-shell.desktop
/usr/share/icons/hicolor/512x512/apps/kodescape-shell.png
END
rpmbuild --quiet -bb --define "_rpmdir /rpm" --define "_build_id_links none" --define "__os_install_post %{nil}" --define "debug_package %{nil}" /spec
cp /rpm/*/*.rpm "$out/kodescape-shell-$version-1.$rpm.rpm"
ls -l "$out"
