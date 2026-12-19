"""Execute user programs from the same ext4 disk on either or both kernels."""
import argparse
import os
from pathlib import Path
import re
import shlex
import subprocess
import sys

from image_suites import run, STATUS


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=("rv", "la"))
    parser.add_argument("mode", choices=("run", "linux", "both"))
    parser.add_argument("--base", type=Path)
    parser.add_argument("--la-efi")
    parser.add_argument("--timeout", type=int, default=600)
    parser.add_argument("--mem", default="2G")
    parser.add_argument("--smp", type=int, default=2)
    args = parser.parse_args()
    if min(args.timeout, args.smp) < 1:
        parser.error("timeout and smp must be positive")
    base = args.base or Path("tests/build") / args.arch
    args.image = base / "tests.img"
    os.environ["PATH"] += ":/usr/sbin"
    manifest = subprocess.check_output(["debugfs", "-R", "cat /tests.manifest", args.image],
                                       stderr=subprocess.DEVNULL, text=True)
    selector = os.environ.get("CASE", "").rstrip("/")
    names = re.findall(r"^[a-f0-9]{64} /tests/([a-zA-Z0-9_/-]+)$", manifest, re.M)
    selected = [name for name in names if not selector or name == selector
                or name.startswith(selector + "/")]
    if not selected:
        parser.error(f"no programs in {args.image} matching CASE={selector}")
    extra = shlex.split(os.environ.get("TEST_ARGS", ""))
    if extra and len(selected) != 1:
        parser.error("TEST_ARGS requires one program")
    kernels = {"run": ["shellcore"], "linux": ["linux"], "both": ["shellcore", "linux"]}
    failed = False
    for name in selected:
        command = "cd / && " + shlex.join([f"/tests/{name}", *extra])
        if not command.isascii() or not command.isprintable():
            parser.error("serial commands require printable ASCII")
        for kernel in kernels[args.mode]:
            log = base / "logs" / kernel / (name + ".log")
            log.parent.mkdir(parents=True, exist_ok=True)
            print(f"RUN {kernel} {name} ({args.image}) -> {log}", flush=True)
            try:
                code = run(args, command, log, linux=kernel == "linux")
                data = log.read_bytes()
                body = data.partition(b'echo "__SUITE_STATUS_$?__"')[2]
                print(STATUS.split(body)[0].decode(errors="replace").strip())
                print(f"EXIT {kernel} {name} {code}", flush=True)
                failed |= code != 0
            except (RuntimeError, OSError) as exc:
                print(f"ERROR {kernel} {name} {exc}", flush=True)
                failed = True
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
