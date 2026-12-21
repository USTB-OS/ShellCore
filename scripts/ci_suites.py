"""Run the selected preliminary suites on ShellCore, locally or in a CI matrix."""
import argparse
import os
from pathlib import Path
import re
import subprocess
import sys
import time
import xml.etree.ElementTree as ET

from image_suites import STANDARD, diagnostic, run


def selected(path):
    names = []
    for number, line in enumerate(path.read_text().splitlines(), 1):
        name = line.partition("#")[0].strip()
        if not name:
            continue
        if name not in STANDARD:
            sys.exit(f"{path}:{number}: unknown preliminary suite {name!r}")
        if name not in names:
            names.append(name)
    return names


def check(log, suite, libc):
    # A successful final echo is insufficient evidence that the workload ran.
    output = log.read_text(errors="replace").replace("\r", "")
    tag = f"{suite}-{libc} ####"
    _, start, body = output.partition("#### OS COMP TEST GROUP START " + tag)
    body, end, _ = body.partition("#### OS COMP TEST GROUP END " + tag)
    if not start or not end:
        return "missing test group start or end"
    if suite == "ltp":
        # The script uses FAIL as a prefix even on exit 0. TCONF (32) is a skip.
        started = re.findall(r"^RUN LTP CASE (.+)$", body, re.M)
        results = re.findall(r"^FAIL LTP CASE (.+) : (\d+)$", body, re.M)
        if not started or started != [name for name, _ in results]:
            return "missing LTP case results"
        return next((f"{name} exit {code}" for name, code in results
                     if code not in ("0", "32")), None)
    failure = re.search(r"^.*(?:Permission denied|: not found|Assert Fatal|Segmentation fault|"
                        r"testcase .* (?:fail|reject)\b|end: fail|kill hackbench: fail|"
                        r"^FAIL |\bFail!|\b(?:ret|return): -\d+).*$", body, re.M)
    if failure:
        return failure[0].strip()[:250]
    if suite == "basic":
        starts = re.findall(r"^=+ START (test_\w+) =+", body, re.M)
        ends = re.findall(r"^=+ END (\w+) =+", body, re.M)
        expected = ["main" if name == "test_execve" else name for name in starts]
        if len(starts) != 32 or len(set(starts)) != 32 or ends != expected:
            return f"incomplete basic results ({len(starts)} starts, {len(ends)} ends)"
    elif suite == "libctest":
        entries = re.findall(r"^=+ START (entry-\S+ .+?) =+", body, re.M)
        if (not entries or entries != re.findall(r"^=+ END (entry-\S+ .+?) =+", body, re.M)
                or body.count("Pass!") != len(entries)):
            return "failed or incomplete libctest cases"
    else:
        evidence = {
            "busybox": r"testcase busybox .+ success", "lua": r"testcase lua .+ success",
            "libcbench": r"time: [\d.]+", "iozone": r"iozone test complete",
            "lmbench": r"Simple syscall:", "unixbench": r"Unixbench \S+ test\(",
            "cyclictest": r"cyclictest \S+ end: success",
            "iperf": r"iperf \S+ end: success", "netperf": r"netperf \S+ end: success",
        }
        if not re.search(evidence[suite], body):
            return "missing workload output"
    return diagnostic(log)


def measure(args, names, libc):
    directory = Path("target/ci") / f"{args.arch}-{libc}"
    directory.mkdir(parents=True, exist_ok=True)
    report = ET.Element("testsuite", name=directory.name)
    failures = 0
    for name in names:
        log = directory / f"{name}.log"
        print(f"RUN {directory.name}/{name} -> {log}", flush=True)
        before = time.monotonic()
        try:
            code = run(args, f"cd /{libc} && PAGER=cat sh ./{name}_testcode.sh", log)
            issue = f"exit {code}" if code else check(log, name, libc)
        except (OSError, RuntimeError) as error:
            issue = str(error)
        case = ET.SubElement(report, "testcase", classname=directory.name, name=name,
                             time=f"{time.monotonic() - before:.3f}")
        if issue:
            failures += 1
            message = "".join(ch for ch in issue if ch.isprintable())
            ET.SubElement(case, "failure", message=message)
        print(f"{'FAIL' if issue else 'PASS'} {directory.name}/{name} {issue or ''}".rstrip(), flush=True)
        report.set("tests", str(len(report)))
        report.set("failures", str(failures))
        ET.ElementTree(report).write(directory / "junit.xml", encoding="utf-8", xml_declaration=True)
    return failures


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--arch", choices=("rv", "la"))
    parser.add_argument("--libc", choices=("musl", "glibc"))
    parser.add_argument("--config", type=Path, default=Path("configs/ci-suites"))
    parser.add_argument("--list", action="store_true")
    parser.add_argument("--timeout", type=int, default=600)
    parser.add_argument("--mem", default="2G")
    parser.add_argument("--smp", type=int, default=2)
    args = parser.parse_args()
    names = selected(args.config)
    if not names:
        print("SKIP: no preliminary suites selected")
        return 0
    if min(args.smp, args.timeout) < 1:
        parser.error("timeout and smp must be positive")
    failures = 0
    for arch in ([args.arch] if args.arch else ["rv", "la"]):
        args.arch = arch
        libs = [args.libc] if args.libc else ["musl", "glibc"]
        if args.list:
            for libc in libs:
                print(f"{arch}-{libc}: {' '.join(names)}")
            continue
        filename = f"sdcard-{arch}.img"
        default = Path("images") / filename
        if not default.exists() and Path(filename).exists():
            default = Path(filename)
        args.image = Path(os.environ.get(arch.upper() + "_IMAGE", default))
        if not args.image.is_file():
            print(f"Missing raw image: {args.image}", file=sys.stderr)
            failures += 1
            continue
        if subprocess.call(["make", f"suite-kernel-{arch}", "SUITE_INIT=sh"]):
            failures += 1
            continue
        for libc in libs:
            failures += measure(args, names, libc)
    return int(bool(failures))


if __name__ == "__main__":
    sys.exit(main())
