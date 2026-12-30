#!/bin/sh
# Packages the code editor (game-editor/CodeEditor.l2) as the desktop application "L2 Studio".
#
#   tools/package_studio.sh install     for this user, into ~/.local (no root needed)
#   tools/package_studio.sh uninstall   removes that again
#   tools/package_studio.sh deb         out/l2-studio_<version>_<arch>.deb for Debian and Ubuntu
#
# The application brings the toolchain along (run, debug, lint, build). Needs SDL 3.4; building
# programs with it also needs a C compiler and LLVM's llc.
set -eu
cd "$(dirname "$0")/.."

NAME=l2-studio
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
DATA=${XDG_DATA_HOME:-$HOME/.local/share}
APP=$HOME/.local/lib/$NAME

# compiles everything into the directory $1
build_app() {
    cargo build --release
    case $(uname -m) in
        x86_64) target=amd64 ;;
        aarch64) target=arm64 ;;
        *) echo "unsupported machine: $(uname -m)" >&2; exit 1 ;;
    esac
    work=$(mktemp -d)
    target/release/language-2 build -q game-editor/CodeEditor.l2 --target $target -o "$work/$NAME"
    mkdir -p "$1"
    # moved into place, so that a running program is not written to
    for f in "$work/$NAME" target/release/language-2 target/release/libl2_native_rt.so target/release/libl2_native_rt.a; do
        cp "$f" "$1/.new"
        mv -f "$1/.new" "$1/$(basename "$f")"
    done
    strip "$1/$NAME" "$1/language-2"
    rm -rf "$work"
}

# menu entry, icons and file type below the data directory $1; $2 = the program
desktop_files() {
    mkdir -p "$1/applications" "$1/mime/packages"
    cat > "$1/applications/$NAME.desktop" <<END
[Desktop Entry]
Type=Application
Name=L2 Studio
GenericName=Code Editor
GenericName[ko]=코드 에디터
Comment=Write, build and debug language-2 programs
Comment[ko]=language-2 프로그램을 작성하고 빌드하고 디버그합니다
Exec="$2" %f
Icon=$NAME
Terminal=false
Categories=Development;IDE;
MimeType=text/x-language-2;
StartupWMClass=$NAME
Keywords=l2;language-2;code;editor;debugger;
END
    cat > "$1/mime/packages/$NAME.xml" <<END
<?xml version="1.0" encoding="UTF-8"?>
<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">
  <mime-type type="text/x-language-2">
    <comment>language-2 source code</comment>
    <comment xml:lang="ko">language-2 소스 코드</comment>
    <sub-class-of type="text/plain"/>
    <glob pattern="*.l2"/>
  </mime-type>
</mime-info>
END
    for f in game-editor/icon/$NAME-*.png; do
        size=${f##*-}
        size=${size%.png}
        mkdir -p "$1/icons/hicolor/${size}x$size/apps"
        cp "$f" "$1/icons/hicolor/${size}x$size/apps/$NAME.png"
    done
}

# tells the desktop about the changed files
refresh() {
    update-desktop-database -q "$DATA/applications" 2>/dev/null || true
    update-mime-database "$DATA/mime" 2>/dev/null || true
    # a cache is only used when it is there; without one the directories are read
    if [ -f "$DATA/icons/hicolor/icon-theme.cache" ]; then
        gtk-update-icon-cache -qtf "$DATA/icons/hicolor" 2>/dev/null || true
    fi
}

case ${1:-} in
    install)
        build_app "$APP"
        desktop_files "$DATA" "$APP/$NAME"
        mkdir -p "$HOME/.local/bin"
        ln -sf "$APP/$NAME" "$HOME/.local/bin/$NAME"
        refresh
        echo "installed L2 Studio $VERSION: $APP"
        ;;
    uninstall)
        for f in $NAME language-2 libl2_native_rt.so libl2_native_rt.a; do rm -f "$APP/$f"; done
        rmdir "$APP" 2>/dev/null || true
        rm -f "$HOME/.local/bin/$NAME" "$DATA/applications/$NAME.desktop" "$DATA/mime/packages/$NAME.xml" "$DATA"/icons/hicolor/*/apps/$NAME.png
        refresh
        echo "removed L2 Studio (its list of recent projects stays in ~/.config/$NAME)"
        ;;
    deb)
        arch=$(dpkg --print-architecture)
        root=$(mktemp -d)
        chmod 755 "$root"
        build_app "$root/usr/lib/$NAME"
        desktop_files "$root/usr/share" "/usr/bin/$NAME"
        mkdir -p "$root/usr/bin" "$root/DEBIAN" out
        ln -s "../lib/$NAME/$NAME" "$root/usr/bin/$NAME"
        cat > "$root/DEBIAN/control" <<END
Package: $NAME
Version: $VERSION
Architecture: $arch
Maintainer: language-2 developers <noreply@localhost>
Section: devel
Priority: optional
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: libc6, libgcc-s1, libsdl3-0 (>= 3.4)
Recommends: gcc, llvm, zenity
Description: code editor and debugger for language-2
 Editor with completion by type, lint, building and a bytecode debugger.
 It contains the language-2 toolchain.
END
        chmod -R go-w "$root/usr"
        find "$root/usr" -type d -exec chmod 755 {} +
        find "$root/usr/share" -type f -exec chmod 644 {} +
        dpkg-deb --root-owner-group -Zxz -b "$root" "out/${NAME}_${VERSION}_$arch.deb"
        rm -rf "$root"
        ;;
    *)
        sed -n '2,9s/^# \{0,1\}//p' "$0"
        exit 2
        ;;
esac
