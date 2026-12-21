#!/bin/sh
# Shared entry point for GitHub Actions and GitLab CI.
set -eu
test -r configs/ci-suites || { echo "Missing configs/ci-suites" >&2; exit 1; }
if ! grep -q '^[[:space:]]*[^#[:space:]]' configs/ci-suites; then
    echo "No preliminary suites enabled"
    exit 0
fi

case "$CI_ARCH" in
    rv) package=qemu-system-riscv ;;
    la) package=qemu-system-misc ;;
    *) echo 'Expected CI_ARCH=rv or la' >&2; exit 2 ;;
esac
case "$CI_LIBC" in musl|glibc) ;; *) echo 'Expected CI_LIBC=musl or glibc' >&2; exit 2 ;; esac

if [ "${CI_INSTALL_DEPS:-0}" = 1 ]; then
    apt-get update -qq
    apt-get install -y --no-install-recommends build-essential ca-certificates curl git \
        python3 xz-utils gzip ipxe-qemu "$package"
    rustup toolchain install --no-self-update
fi

make download-images IMAGE_ARCH="$CI_ARCH"
make ci-test CI_ARCH="$CI_ARCH" CI_LIBC="$CI_LIBC"
