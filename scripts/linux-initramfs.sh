#!/bin/sh
set -eu
out=$1
image=$2
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
test -r "$image" || { echo "Missing disk image: $image" >&2; exit 1; }
# debugfs lives in /usr/sbin on Debian, including for unprivileged reads.
PATH=$PATH:/usr/sbin
debugfs -R "dump /musl/busybox $tmp/busybox" "$image"
test -s "$tmp/busybox" || { echo "Expected static /musl/busybox in $image" >&2; exit 1; }
cat >"$tmp/list" <<END
dir /dev 0755 0 0
nod /dev/console 0600 0 0 c 5 1
dir /root 0755 0 0
dir /bin 0755 0 0
file /bin/busybox $tmp/busybox 0755 0 0
slink /bin/sh busybox 0777 0 0
file /init configs/linux/init 0755 0 0
END
"$out/usr/gen_init_cpio" "$tmp/list" >"${3:-$out/initramfs.cpio}"
