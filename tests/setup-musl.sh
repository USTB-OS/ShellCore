#!/bin/sh
# Build a local cross-GCC wrapper with musl headers, start files and loader.
set -eu
case "$1" in
    rv) cpu=riscv64 ;;
    la) cpu=loongarch64 ;;
    *) exit 2 ;;
esac
cd "$(dirname "$0")"
mkdir -p build/toolchains
cd build/toolchains
archive=musl-1.2.5.tar.gz
prefix="$PWD/$1"
tmp=$(mktemp -d "$PWD/tmp.XXXXXXXX")
trap 'rm -rf "$tmp"' EXIT
if [ ! -f "$archive" ]; then
    curl -fsSL --connect-timeout 15 --retry 2 "https://sources.buildroot.net/musl/$archive" -o "$tmp/$archive"
    mv "$tmp/$archive" "$archive"
fi
echo "a9a118bbe84d8764da0ea0d28b3ab3fae8477fc7e4085d90102b8596fc7c75e4  $archive" | sha256sum -c -
tar xzf "$archive" -C "$tmp"
cd "$tmp/musl-1.2.5"
CC="$cpu-linux-gnu-gcc" CROSS_COMPILE="$cpu-linux-gnu-" ./configure \
    --target="$cpu-linux-musl" --prefix="$prefix" --syslibdir=/lib --enable-wrapper=gcc
# Stage /lib/ld-musl-* under DESTDIR, never install into the host /lib.
make -s -j"${MUSL_JOBS:-8}" install DESTDIR="$tmp/stage"
mkdir -p "$prefix"
cp -a "$tmp/stage$prefix/." "$prefix/"
