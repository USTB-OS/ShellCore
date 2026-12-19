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


def project(path, kind, arch, triple, prefix, machine, out):
    cc = prefix + "-gcc"
    if kind == "Cargo":
        work = Path("build/.work") / arch / path
        manifest = tomllib.loads((path / "Cargo.toml").read_text())
        package = manifest.get("package", {})
        binary = package.get("default-run") or package.get("name")
        if not binary:
            sys.exit(f"{path}: expected a Cargo package with a binary")
        env = dict(os.environ, RUSTFLAGS=f"-C linker={cc} -C target-feature=+crt-static")
        subprocess.run(["cargo", "build", "--release", "--target", triple, "--bin", binary,
                        "--target-dir", work.absolute()], cwd=path, env=env, check=True)
        artifact = work / triple / "release" / binary
        verify(artifact, machine)
        shutil.copy2(artifact, out)
    else:
        # Isolate in-tree Make builds so object files cannot cross architectures.
        with tempfile.TemporaryDirectory(dir="build") as tmp:
            work = Path(tmp) / path.name
            shutil.copytree(path, work)
            subprocess.run(["make", f"CC={cc}", f"CROSS_COMPILE={prefix}-", "LDFLAGS=-static"],
                           cwd=work, check=True)
            artifact = work / path.name
            verify(artifact, machine)
            shutil.copy2(artifact, out)


def verify(elf, machine):
    if not elf.is_file() or not elf.stat().st_mode & 0o111:
        sys.exit(f"Missing executable: {elf}")
    info = subprocess.check_output(["readelf", "-hldW", elf], text=True,
                                   env=dict(os.environ, LC_ALL="C"))
    if not (re.search(r"Machine:\s+" + machine + r"\s", info)
            and re.search(r"Class:\s+ELF64", info)
            and re.search(r"Type:\s+(EXEC|DYN)", info)
            and "INTERP" not in info and "(NEEDED)" not in info
            and re.search(r"Entry point address:\s+0x[1-9a-f]", info)):
        sys.exit(f"{elf}: expected a static {machine} ELF64 executable")


def main(action):
    os.chdir(ROOT)
    programs = discover()
    selector = os.environ.get("TEST_CASE", "").rstrip("/")
    selected = sorted(k for k in programs if not selector or k == selector
                      or k.startswith(selector + "/"))
    if not selected:
        sys.exit(f"No matching tests for CASE={selector}")
    outputs = {}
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
        triple, prefix, machine = TARGETS[action]
        out = Path("build") / action / name
        out.parent.mkdir(parents=True, exist_ok=True)
        if kind in ("C", "Rust"):
            subprocess.run(["make", "--no-print-directory", "-f", "single.mk",
                            f"SRC={path}", f"OUT={out}", f"TRIPLE={triple}",
                            f"CC={prefix}-gcc"], check=True)
            verify(out, machine)
        else:
            project(path, kind, action, triple, prefix, machine, out)
        outputs[name] = out
        print(f"OK {machine} tests/{out}", flush=True)
    return outputs


if __name__ == "__main__":
    try:
        main(sys.argv[1])
    except (OSError, subprocess.CalledProcessError, tomllib.TOMLDecodeError) as exc:
        sys.exit(str(exc))
