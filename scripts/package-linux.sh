#!/usr/bin/env bash
set -euo pipefail

# Build Linux release packages (.rpm, .deb, .AppImage) for Zagi Call into dist/
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

VERSION="$(awk -F'"' '/^version *=/{print $2; exit}' Cargo.toml)"
ARCH="$(uname -m)"
DEB_ARCH="amd64"
[[ "$ARCH" == "aarch64" ]] && DEB_ARCH="arm64"
DIST_DIR="$ROOT_DIR/dist"
mkdir -p "$DIST_DIR"

FORMATS="${*:-rpm deb appimage}"

echo "[zagi-call-pkg] Building release binary (v${VERSION}, ${ARCH})..."
cargo build --release --bin zagi-call
BIN="$ROOT_DIR/target/release/zagi-call"

build_deb() {
  echo "[zagi-call-pkg] Packaging .deb (${DEB_ARCH})..."
  if command -v cargo-deb >/dev/null 2>&1; then
    cargo deb --no-build --output "$DIST_DIR/zagi-call_${VERSION}_${DEB_ARCH}.deb"
  elif command -v dpkg-deb >/dev/null 2>&1; then
    local stage="$DIST_DIR/.stage-deb"
    rm -rf "$stage"
    mkdir -p "$stage/DEBIAN" \
      "$stage/usr/bin" \
      "$stage/usr/share/applications" \
      "$stage/usr/share/metainfo" \
      "$stage/usr/share/icons/hicolor/256x256/apps"
    install -Dm755 "$BIN" "$stage/usr/bin/zagi-call"
    install -Dm644 packaging/linux/zagi-call.desktop "$stage/usr/share/applications/zagi-call.desktop"
    install -Dm644 packaging/linux/com.basancorp.ZagiCall.metainfo.xml "$stage/usr/share/metainfo/com.basancorp.ZagiCall.metainfo.xml"
    install -Dm644 assets/zagi-call.png "$stage/usr/share/icons/hicolor/256x256/apps/zagi-call.png"
    cat > "$stage/DEBIAN/control" <<EOF
Package: zagi-call
Version: ${VERSION}
Section: net
Priority: optional
Architecture: ${DEB_ARCH}
Maintainer: Basancorp
Depends: libvulkan1, libwayland-client0, libxkbcommon0
Recommends: ffmpeg
Description: Native GPU-accelerated Rust desktop client for Zalo (GPUI)
EOF
    dpkg-deb --build --root-owner-group "$stage" "$DIST_DIR/zagi-call_${VERSION}_${DEB_ARCH}.deb"
    rm -rf "$stage"
  else
    echo "[zagi-call-pkg] SKIP .deb: install cargo-deb or dpkg-deb"
  fi
}

build_rpm() {
  echo "[zagi-call-pkg] Packaging .rpm (${ARCH})..."
  if command -v cargo-generate-rpm >/dev/null 2>&1; then
    cargo generate-rpm --output "$DIST_DIR"
  elif command -v rpmbuild >/dev/null 2>&1; then
    local top="$DIST_DIR/.rpmbuild"
    rm -rf "$top"
    mkdir -p "$top"/{BUILD,RPMS,SOURCES,SPECS,SRPMS}
    cat > "$top/SPECS/zagi-call.spec" <<EOF
Name:           zagi-call
Version:        ${VERSION}
Release:        1%{?dist}
Summary:        Lightweight native Rust desktop client for Zalo
License:        GPL-3.0-only
Requires:       vulkan-loader, libxkbcommon
Recommends:     ffmpeg-free
%global debug_package %{nil}

%description
Zagi Call is a native GPU-accelerated Rust desktop client for Zalo built with GPUI.

%install
install -Dm755 "$BIN" %{buildroot}/usr/bin/zagi-call
install -Dm644 "$ROOT_DIR/packaging/linux/zagi-call.desktop" %{buildroot}/usr/share/applications/zagi-call.desktop
install -Dm644 "$ROOT_DIR/packaging/linux/com.basancorp.ZagiCall.metainfo.xml" %{buildroot}/usr/share/metainfo/com.basancorp.ZagiCall.metainfo.xml
install -Dm644 "$ROOT_DIR/assets/zagi-call.png" %{buildroot}/usr/share/icons/hicolor/256x256/apps/zagi-call.png

%files
/usr/bin/zagi-call
/usr/share/applications/zagi-call.desktop
/usr/share/metainfo/com.basancorp.ZagiCall.metainfo.xml
/usr/share/icons/hicolor/256x256/apps/zagi-call.png
EOF
    rpmbuild --define "_topdir $top" -bb "$top/SPECS/zagi-call.spec"
    find "$top/RPMS" -name '*.rpm' -exec cp -f {} "$DIST_DIR/" \;
    rm -rf "$top"
  else
    echo "[zagi-call-pkg] SKIP .rpm: install cargo-generate-rpm or rpm-build"
  fi
}

build_appimage() {
  echo "[zagi-call-pkg] Packaging .AppImage (${ARCH})..."
  local appdir="$DIST_DIR/ZagiCall.AppDir"
  rm -rf "$appdir"
  mkdir -p "$appdir/usr/bin" \
    "$appdir/usr/share/applications" \
    "$appdir/usr/share/metainfo" \
    "$appdir/usr/share/icons/hicolor/256x256/apps"
  install -Dm755 "$BIN" "$appdir/usr/bin/zagi-call"
  install -Dm644 packaging/linux/zagi-call.desktop "$appdir/zagi-call.desktop"
  install -Dm644 packaging/linux/zagi-call.desktop "$appdir/usr/share/applications/zagi-call.desktop"
  install -Dm644 packaging/linux/com.basancorp.ZagiCall.metainfo.xml "$appdir/usr/share/metainfo/com.basancorp.ZagiCall.metainfo.xml"
  install -Dm644 assets/zagi-call.png "$appdir/zagi-call.png"
  install -Dm644 assets/zagi-call.png "$appdir/usr/share/icons/hicolor/256x256/apps/zagi-call.png"
  cat > "$appdir/AppRun" <<'EOF'
#!/usr/bin/env bash
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/zagi-call" "$@"
EOF
  chmod +x "$appdir/AppRun"

  if command -v appimagetool >/dev/null 2>&1; then
    ARCH="$ARCH" appimagetool "$appdir" "$DIST_DIR/Zagi Call-${VERSION}-${ARCH}.AppImage"
    rm -rf "$appdir"
  else
    echo "[zagi-call-pkg] AppDir staged at $appdir (install appimagetool to finalize .AppImage)"
  fi
}

for fmt in $FORMATS; do
  case "$fmt" in
    deb) build_deb ;;
    rpm) build_rpm ;;
    appimage) build_appimage ;;
    *) echo "[zagi-call-pkg] Unknown format: $fmt" >&2; exit 1 ;;
  esac
done

echo "[zagi-call-pkg] Output artifacts in $DIST_DIR:"
ls -lh "$DIST_DIR"
