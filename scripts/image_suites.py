"""Discover *_testcode.sh inside the guest. Run each in a fresh snapshot."""
import argparse
import os
from pathlib import Path
import re
import selectors
import subprocess
import sys
import time

STANDARD = """basic busybox lua libctest libcbench cyclictest iperf netperf
              iozone lmbench unixbench ltp""".split()
DISCOVER = ('for f in /musl/*_testcode.sh /glibc/*_testcode.sh; do '
            'if [ -f "$f" ]; then echo "FOUND $f"; fi; done')
SCRIPT = re.compile(rb"FOUND /(musl|glibc)/([a-zA-Z0-9_+-]+)_testcode\.sh")
STATUS = re.compile(rb"__SUITE_STATUS_([0-9]+)__")


def qemu(args, *, linux=False):
    rv = args.arch == "rv"
    target = "riscv64gc-unknown-none-elf" if rv else "loongarch64-unknown-none"
    command = (["qemu-system-riscv64", "-machine", "virt", "-bios", "default"]
               if rv else ["qemu-system-loongarch64"])
    block = ("virtio-blk-device,drive=disk,bus=virtio-mmio-bus.0" if rv
             else "virtio-blk-pci,drive=disk")
    net = "virtio-net-device" if rv else "virtio-net-pci"
    image = str(args.image.resolve()).replace(",", ",,")
    kernel = f"os/target/{target}/release/os"
    if linux:
        if not rv:
            command += ["-bios", args.la_efi]
        boot = "riscv/boot/Image" if rv else "loongarch/boot/vmlinux.efi"
        kernel = f"build/linux/{args.arch}/arch/{boot}"
        command += ["-initrd", str(args.image.with_name("initramfs.cpio")),
                    "-append", "console=ttyS0,115200"]
    return command + [
        "-kernel", kernel, "-m", args.mem,
        "-smp", str(args.smp), "-nographic", "-monitor", "none",
        "-snapshot", "-no-reboot", "-rtc", "base=utc",
        "-drive", f"file={image},if=none,format=raw,id=disk", "-device", block,
        "-netdev", "user,id=net0", "-device", f"{net},netdev=net0",
    ]


def run(args, command, log, *, linux=False):
    """Stream serial output to disk. Bound the memory used to detect markers."""
    with log.open("wb") as out, selectors.DefaultSelector() as sel:
        proc = subprocess.Popen(qemu(args, linux=linux), stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                stderr=subprocess.STDOUT)
        sel.register(proc.stdout, selectors.EVENT_READ)

        def receive(pattern, seconds):
            deadline = time.monotonic() + seconds
            tail = b""
            while True:
                left = deadline - time.monotonic()
                if left <= 0 or not sel.select(left):
                    raise TimeoutError(f"timeout waiting for {pattern.pattern!r}")
                chunk = os.read(proc.stdout.fileno(), 65536)
                if not chunk:
                    raise RuntimeError("QEMU exited before the completion marker")
                out.write(chunk)
                out.flush()
                tail = tail[-256:] + chunk
                match = pattern.search(tail)
                if match:
                    return match

        try:
            if command is None:
                receive(re.compile(rb"MM_CLONE_REGRESSION pass"), args.timeout)
                return 0
            receive(re.compile(rb"/musl # " if linux else rb"# "), 60)
            # The guest echoes commands. Only the expanded numeric status matches.
            line = command + '; echo "__SUITE_STATUS_$?__"\n'
            for byte in line.encode("ascii"):
                proc.stdin.write(bytes([byte]))
                proc.stdin.flush()
                time.sleep(0.002)
            return int(receive(STATUS, args.timeout).group(1))
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()


def diagnostic(log):
    """Recognize explicit errors hidden by scripts whose final command is echo."""
    with log.open("rb") as stream:
        for line in stream:
            if re.search(rb"fopen failed|copy_file_range probing call: -1|testcase .* reject ", line):
                return line.strip().decode(errors="replace")
            values = re.search(rb"Expected (-?[0-9]+), got (-?[0-9]+)", line)
            if values and values[1] != values[2]:
                return line.strip().decode(errors="replace")
    return None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=("rv", "la"))
    parser.add_argument("image", type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--list", action="store_true")
    mode.add_argument("--regression", action="store_true")
    parser.add_argument("--libc", choices=("musl", "glibc", "both"), default="both")
    parser.add_argument("--suites", default="standard", help="standard, all, or comma-separated names")
    parser.add_argument("--timeout", type=int, default=600)
    parser.add_argument("--smp", type=int, default=2)
    parser.add_argument("--mem", default="2G")
    args = parser.parse_args()
    if not args.image.is_file() or args.image.suffix == ".gz":
        parser.error("specify an uncompressed raw disk image")
    if min(args.timeout, args.smp) <= 0:
        parser.error("timeout and smp must be positive")
    logs = Path("target/image-suites") / args.arch
    logs.mkdir(parents=True, exist_ok=True)
    if args.regression:
        log = logs / "regression.log"
        print(f"Running kernel regression, log in {log}", flush=True)
        run(args, None, log)
        output = log.read_bytes()
        for marker in (b"BLOCK_CACHE", b"SOCKET", b"IPC", b"MM_CLONE"):
            if marker + b"_REGRESSION pass" not in output:
                raise RuntimeError(f"missing {marker.decode()} result in {log}")
        print("Kernel regression passed")
        return 0
    discovery = logs / "discovery.log"
    print(f"Discovering tests on {args.image}, logs in {logs}", flush=True)
    if run(args, DISCOVER, discovery):
        raise RuntimeError(f"discovery failed, see {discovery}")
    found = sorted({(lib.decode(), name.decode()) for lib, name in
                    SCRIPT.findall(discovery.read_bytes())
                    if args.libc in ("both", lib.decode())})
    for lib, name in found:
        print(f"  /{lib}/{name}_testcode.sh")
    if not found:
        raise RuntimeError(f"no matching scripts, see {discovery}")
    if args.list:
        return 0
    names = args.suites.replace(",", " ").split()
    if args.suites == "standard":
        names = STANDARD
    elif args.suites == "all":
        names = sorted({name for _, name in found})
    if not names:
        parser.error("supply at least one suite name")
    failed = missing = completed = 0
    for name in dict.fromkeys(names):
        matches = [lib for lib, suite in found if suite == name]
        if not matches:
            print(f"MISSING {name}")
            missing += 1
        for lib in matches:
            log = logs / f"{lib}-{name}.log"
            print(f"RUN {lib}/{name} -> {log}", flush=True)
            try:
                code = run(args, f"cd /{lib} && PAGER=cat sh ./{name}_testcode.sh", log)
                print(f"EXIT {lib}/{name} {code}", flush=True)
                issue = diagnostic(log)
                if issue:
                    print(f"ERROR {lib}/{name} {issue}", flush=True)
                if code or issue:
                    failed += 1
                else:
                    completed += 1
            except (RuntimeError, OSError) as error:
                failed += 1
                print(f"ERROR {lib}/{name} {error}", flush=True)
    print(f"exit 0 without recognized errors={completed}, failures={failed}, missing suites={missing}")
    return int(bool(failed or missing))


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (RuntimeError, OSError) as exc:
        sys.exit(str(exc))
