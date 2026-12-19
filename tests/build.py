"""Discover Linux ABI user programs and build one architecture at a time."""
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parent
TARGETS = {
    "rv": ("riscv64gc-unknown-linux-gnu", "riscv64-linux-gnu", "RISC-V"),
    "la": ("loongarch64-unknown-linux-gnu", "loongarch64-linux-gnu", "LoongArch"),
}


LIBC = os.environ.get("LIBC", "static")
if LIBC not in ("static", "musl", "glibc"):
    sys.exit("LIBC must be static, musl or glibc")


LINK = os.environ.get("LINK", "static" if LIBC == "static" else "dynamic")
if LINK not in ("static", "dynamic") or (LIBC == "static" and LINK != "static"):
    sys.exit("Use LIBC=musl or LIBC=glibc with LINK=static or LINK=dynamic")
VARIANT = LIBC if LINK == "dynamic" else ("musl-static" if LIBC == "musl" else "")


def output_dir(arch):
    return Path("build") / VARIANT / arch


def toolchain(arch, rust):
    triple, prefix, machine = TARGETS[arch]
    cc = prefix + "-gcc"
    flags = ["-C", "target-feature=" + ("+" if LINK == "static" else "-") + "crt-static"]
    if LIBC == "musl":
        triple = triple.replace("-gnu", "-musl")
        tool = ROOT / "build/toolchains" / arch
        wrapper = tool / "bin/musl-gcc"
        if (not wrapper.is_file() or not (tool / "lib/libc.so").is_file()
                or not (tool / "lib/libc.a").is_file()
                or str(tool) not in wrapper.read_text()
                or wrapper.stat().st_mtime < Path("setup-musl.sh").stat().st_mtime):
            subprocess.run(["sh", "setup-musl.sh", arch], check=True)
        cc = str(wrapper)
        if rust:
            # rustc requests -lunwind for static musl and -lgcc_s for dynamic
            # musl. Expose only the target LLVM unwinder, keeping our libc.
            libs = subprocess.check_output(["rustc", "--target", triple, "--print", "target-libdir"],
                                           text=True).strip()
            unwind = Path(libs) / "self-contained/libunwind.a"
            if not unwind.is_file():
                sys.exit(f"Missing {unwind}; run rustup target add {triple}")
            native = tool / "rust"
            native.mkdir(exist_ok=True)
            link = native / ("libunwind.a" if LINK == "static" else "libgcc_s.a")
            if link.resolve() != unwind.resolve():
                link.unlink(missing_ok=True)
                link.symlink_to(unwind)
            flags += ["-C", "link-self-contained=no", "-L", f"native={native}"]
    return triple, prefix, machine, cc, ["-C", f"linker={cc}", *flags]


RV_ONLY = {"benchmarks/dumpstats", "benchmarks/timeprobe"}


def discover():
    programs = {}
    for base in (Path("cases"), Path("benchmarks"), Path("external")):
        for directory, dirs, files in os.walk(base):
            folder = Path(directory)
            dirs[:] = [d for d in dirs if not d.startswith(".") and d != "target"]
            if "Cargo.toml" in files or "Makefile" in files:
                dirs.clear()
                kind = "Cargo" if "Cargo.toml" in files else "Make"
                entries = [(folder, kind)]
            else:
                entries = [(folder / f, "C" if f.endswith(".c") else "Rust")
                           for f in files if f.endswith((".c", ".rs"))]
            for path, kind in entries:
                name = path.relative_to(base)
                if base.name != "cases":
                    name = base / name
                if kind in ("C", "Rust"):
                    name = name.with_suffix("")
                key = str(name)
                if not re.fullmatch(r"[a-zA-Z0-9_-]+(/[a-zA-Z0-9_-]+)*", key):
                    sys.exit(f"Invalid case path: {path}")
                if key in programs:
                    sys.exit(f"Duplicate case {key}: {programs[key][0]} and {path}")
                programs[key] = (path, kind)
    for key in programs:
        if any(str(p) in programs for p in Path(key).parents):
            sys.exit(f"Case path conflicts with parent program: {key}")
    return programs


def project(path, kind, triple, prefix, cc, flags, out):
    if kind == "Cargo":
        work = Path("build/.work") / VARIANT / triple / path
        manifest = tomllib.loads((path / "Cargo.toml").read_text())
        package = manifest.get("package", {})
        binary = package.get("default-run") or package.get("name")
        if not binary:
            sys.exit(f"{path}: expected a Cargo package with a binary")
        env = dict(os.environ, RUSTFLAGS=" ".join(flags), CC=cc)
        subprocess.run(["cargo", "build", "--release", "--target", triple, "--bin", binary,
                        "--target-dir", work.absolute()], cwd=path, env=env, check=True)
        artifact = work / triple / "release" / binary
        shutil.copy2(artifact, out)
    else:
        # Isolate in-tree Make builds so object files cannot cross architectures.
        with tempfile.TemporaryDirectory(dir="build") as tmp:
            work = Path(tmp) / path.name
            shutil.copytree(path, work)
            ldflags = "-static" if LINK == "static" else ""
            subprocess.run(["make", f"CC={cc}", f"CROSS_COMPILE={prefix}-", f"LDFLAGS={ldflags}"],
                           cwd=work, check=True)
            artifact = work / path.name
            shutil.copy2(artifact, out)


def verify(elf, machine, libc="static"):
    if not elf.is_file() or not elf.stat().st_mode & 0o111:
        sys.exit(f"Missing executable: {elf}")
    info = subprocess.check_output(["readelf", "-hldW", elf], text=True,
                                   env=dict(os.environ, LC_ALL="C"))
    interp = re.search(r"Requesting program interpreter: ([^\]]+)", info)
    needed = re.findall(r"\(NEEDED\).*?\[(.+?)\]", info)
    if libc == "static":
        linked = "INTERP" not in info and not needed
    else:
        loader, soname = (("ld-musl-", "libc.so") if libc == "musl" else ("ld-linux-", "libc.so.6"))
        linked = interp and Path(interp[1]).name.startswith(loader) and soname in needed
    if not (re.search(r"Machine:\s+" + machine + r"\s", info)
            and re.search(r"Class:\s+ELF64", info)
            and re.search(r"Type:\s+(EXEC|DYN)", info)
            and linked
            and re.search(r"Entry point address:\s+0x[1-9a-f]", info)):
        sys.exit(f"{elf}: expected {libc} {machine} ELF64 executable")


def main(action):
    os.chdir(ROOT)
    programs = discover()
    selector = os.environ.get("TEST_CASE", "").rstrip("/")
    selected = sorted(k for k in programs if not selector or k == selector
                      or k.startswith(selector + "/"))
    if not selected:
        sys.exit(f"No matching tests for CASE={selector}")
    outputs = {}
    if action != "test-list":
        rust = any(programs[name][1] in ("Rust", "Cargo") for name in selected)
        triple, prefix, machine, cc, flags = toolchain(action, rust)
    for name in selected:
        path, kind = programs[name]
        if action == "test-list":
            arches = "rv" if name in RV_ONLY else "rv,la"
            print(f"{name:32} {kind:8} {arches:8} {path}")
            continue
        if action == "la" and name in RV_ONLY:
            if selector == name:
                sys.exit(f"{name} requires RISC-V")
            print(f"SKIP {name} (RISC-V only)")
            continue
        out = output_dir(action) / name
        out.parent.mkdir(parents=True, exist_ok=True)
        if kind in ("C", "Rust"):
            subprocess.run(["make", "--no-print-directory", "-f", "single.mk",
                            f"SRC={path}", f"OUT={out}", f"TRIPLE={triple}",
                            f"CC={cc}", "TEST_RUSTFLAGS=" + " ".join(flags), f"LIBC={LIBC}",
                            f"TEST_LINK={LINK}"], check=True)
        else:
            project(path, kind, triple, prefix, cc, flags, out)
        verify(out, machine, "static" if LINK == "static" else LIBC)
        outputs[name] = out
        print(f"OK {machine} tests/{out}", flush=True)
    return outputs


if __name__ == "__main__":
    try:
        main(sys.argv[1])
    except (OSError, subprocess.CalledProcessError, tomllib.TOMLDecodeError) as exc:
        sys.exit(str(exc))
