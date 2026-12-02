#!/usr/bin/env bash
# Packs NeoDesk Headless, the service-only build for servers without a
# desktop (cargo build --release --features headless), as a deb, an rpm
# and a portable tar.gz.
#
#   packaging/headless/build-packages.sh <version> <arch> <binary> <out dir>
#
# <version> 1.5.0 or 1.5.0-rc.4 (the packages carry 1.5.0~rc.4), <arch>
# x86_64 or aarch64. Writes
#   neodesk-headless_<version>_<amd64|arm64>.deb
#   neodesk-headless-<version>.<x86_64|aarch64>.rpm
#   neodesk-headless-<version>-linux-<arch>.tar.gz
# Each installs /usr/bin/neodesk and the neodesk service, which starts at
# boot. The deb's dependencies are the packages of the libraries the binary
# links (dpkg -S on ldd's list); rpmbuild finds the rpm's own.
set -euo pipefail
VERSION="${1:?version}"; ARCH="${2:?arch}"; BIN="${3:?binary}"; OUT="${4:?out dir}"
HERE="$(cd "$(dirname "$0")" && pwd)"
PKG_VERSION="${VERSION/-/\~}"
case "$ARCH" in
  x86_64) DEB_ARCH=amd64 ;;
  aarch64) DEB_ARCH=arm64 ;;
  *) echo "unknown arch $ARCH" >&2; exit 2 ;;
esac
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

stage() {
  local root="$1"
  install -D -m 0755 "$BIN" "$root/usr/bin/neodesk"
  install -D -m 0644 "$HERE/neodesk.service" "$root/usr/lib/systemd/system/neodesk.service"
}

# The deb
DEB="$WORK/deb"
stage "$DEB"
mkdir -p "$DEB/DEBIAN"
deps="$(ldd "$BIN" | awk '/=> \//{print $3}' | while read -r lib; do
  dpkg -S "$(readlink -f "$lib")" 2>/dev/null || dpkg -S "$lib" 2>/dev/null || true
done | cut -d: -f1 | sort -u | grep -v '^libc6$' | paste -sd, - | sed 's/,/, /g')"
cat > "$DEB/DEBIAN/control" <<EOF
Package: neodesk-headless
Version: $PKG_VERSION
Architecture: $DEB_ARCH
Maintainer: NeoDesk <hello@neode.sk>
Homepage: https://neode.sk
Section: net
Priority: optional
Depends: libc6${deps:+, $deps}, systemd
Conflicts: neodesk
Description: NeoDesk Headless, remote shell and files for servers
 The NeoDesk service for computers without a desktop. It joins a NeoDesk
 server from the command line and takes terminal and file sessions from
 the web console.
EOF
cat > "$DEB/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e
if [ "$1" = configure ] && [ -d /run/systemd/system ]; then
  systemctl daemon-reload >/dev/null 2>&1 || :
  systemctl enable neodesk >/dev/null 2>&1 || :
  systemctl restart neodesk >/dev/null 2>&1 || :
fi
EOF
cat > "$DEB/DEBIAN/prerm" <<'EOF'
#!/bin/sh
set -e
if [ "$1" = remove ] && [ -d /run/systemd/system ]; then
  systemctl stop neodesk >/dev/null 2>&1 || :
  /usr/bin/neodesk --lift-resource-rules || :
  systemctl disable neodesk >/dev/null 2>&1 || :
fi
EOF
cat > "$DEB/DEBIAN/postrm" <<'EOF'
#!/bin/sh
set -e
if [ -d /run/systemd/system ]; then systemctl daemon-reload >/dev/null 2>&1 || :; fi
if [ "$1" = purge ]; then rm -f /etc/neodesk/neodesk-install.txt; fi
EOF
chmod 0755 "$DEB/DEBIAN/postinst" "$DEB/DEBIAN/prerm" "$DEB/DEBIAN/postrm"
dpkg-deb --root-owner-group --build "$DEB" "$OUT/neodesk-headless_${VERSION}_${DEB_ARCH}.deb"

# The rpm
if command -v rpmbuild >/dev/null; then
  RPM="$WORK/rpm"
  mkdir -p "$RPM"/{BUILD,RPMS,SOURCES,SPECS,SRPMS}
  stage "$RPM/root"
  RPM_VERSION="${VERSION%%-*}"
  RPM_RELEASE="1"
  case "$VERSION" in *-*) RPM_RELEASE="0.${VERSION#*-}"; RPM_RELEASE="${RPM_RELEASE//-/.}" ;; esac
  cat > "$RPM/SPECS/neodesk-headless.spec" <<EOF
Name: neodesk-headless
Version: $RPM_VERSION
Release: $RPM_RELEASE
Summary: NeoDesk Headless, remote shell and files for servers
License: AGPL-3.0-only
URL: https://neode.sk
Conflicts: neodesk
%description
The NeoDesk service for computers without a desktop. It joins a NeoDesk
server from the command line and takes terminal and file sessions from
the web console.
%install
mkdir -p %{buildroot}
cp -a $RPM/root/. %{buildroot}/
%files
/usr/bin/neodesk
/usr/lib/systemd/system/neodesk.service
%post
systemctl daemon-reload >/dev/null 2>&1 || :
systemctl enable neodesk >/dev/null 2>&1 || :
systemctl restart neodesk >/dev/null 2>&1 || :
%preun
if [ \$1 -eq 0 ]; then
  systemctl stop neodesk >/dev/null 2>&1 || :
  /usr/bin/neodesk --lift-resource-rules || :
  systemctl disable neodesk >/dev/null 2>&1 || :
fi
%postun
systemctl daemon-reload >/dev/null 2>&1 || :
EOF
  rpmbuild --define "_topdir $RPM" --target "$ARCH" -bb "$RPM/SPECS/neodesk-headless.spec" >/dev/null
  cp "$RPM"/RPMS/*/neodesk-headless-*.rpm "$OUT/neodesk-headless-${VERSION}.${ARCH}.rpm"
else
  echo "rpmbuild is missing: no rpm" >&2
fi

# The portable tar.gz, with its own installer
TAR="$WORK/neodesk-headless-${VERSION}"
install -D -m 0755 "$BIN" "$TAR/neodesk"
install -m 0644 "$HERE/neodesk.service" "$TAR/neodesk.service"
cat > "$TAR/install.sh" <<'EOF'
#!/bin/sh
# Installs NeoDesk Headless from this folder: /usr/bin/neodesk and the
# neodesk service, started now and at boot. Run it as root.
set -e
[ "$(id -u)" = 0 ] || { echo "Run it as root: sudo ./install.sh"; exit 1; }
here="$(cd "$(dirname "$0")" && pwd)"
install -m 0755 "$here/neodesk" /usr/bin/neodesk
install -D -m 0644 "$here/neodesk.service" /etc/systemd/system/neodesk.service
systemctl daemon-reload
systemctl enable --now neodesk
echo "NeoDesk Headless runs. Join it to your server: sudo neodesk --join <invite link>"
EOF
chmod 0755 "$TAR/install.sh"
tar -C "$WORK" -czf "$OUT/neodesk-headless-${VERSION}-linux-${ARCH}.tar.gz" "neodesk-headless-${VERSION}"
ls -la "$OUT"
