#!/bin/sh
# Compatibility entry point for the RISC-V benchmark scripts.
set -eu
cd "$(dirname -- "$0")/../.."
name=$1
mode=$2
args=$3
defaults=$4
case "$mode" in
    kernel) target=test-run-rv ;;
    linux) target=test-linux-rv ;;
    *) echo "expected kernel or linux" >&2; exit 2 ;;
esac

if [ "${EMBEDDED:-0}" != 1 ]; then
    exec make "$target" CASE="benchmarks/$name" TEST_ARGS="$args" \
        SUITE_SMP="${SMP:-8}" SUITE_TIMEOUT="${TIMEOUT:-180}"
fi

# Explicit legacy mode still uses an initproc containing the executable.
if [ "$mode" != kernel ] || [ "$args" != "$defaults" ]; then
    echo "EMBEDDED=1 requires kernel mode and default arguments ($defaults)" >&2
    exit 2
fi
make "kernel-rv-$name" test-image-rv LIBC=static LINK=static
base=tests/build/rv
log="$base/logs/embedded/benchmarks/$name.log"
mkdir -p "$(dirname "$log")"
echo "Embedded log: $log"
timeout "${TIMEOUT:-180}" "${QEMU:-qemu-system-riscv64}" \
    -machine virt -m 2G -smp "${SMP:-8}" -nographic -bios default \
    -kernel "${KERNEL_IMAGE:-$base/benchmarks/kernel-rv-$name}" \
    -drive "file=$base/tests.img,if=none,format=raw,id=x0" \
    -device virtio-blk-device,drive=x0,bus=virtio-mmio-bus.0 -snapshot \
    -netdev user,id=net0 -device "${NET_DEVICE:-virtio-net-device},netdev=net0" \
    -no-reboot >"$log" 2>&1 || { cat "$log"; exit 1; }
cat "$log"
grep -Eq 'MMBENCH_END status=0 failures=0|WAITBENCH_DONE phase_failures=0' "$log"
