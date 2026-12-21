"""Build a shared, unprivileged ext4 test disk from this architecture's ELF list."""
import argparse
import hashlib
import os
import re
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

import build


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def runtime(arch, programs):
    """Resolve PT_INTERP and the transitive DT_NEEDED set using the target toolchain."""
    if build.LINK == "static":
        return {}
    files = {}
    pending = list(programs.values())
    gcc = build.TARGETS[arch][1] + "-gcc"
    while pending:
        elf = pending.pop()
        info = subprocess.check_output(["readelf", "-lWd", elf], text=True,
                                       env=dict(os.environ, LC_ALL="C"))
        paths = re.findall(r"Requesting program interpreter: ([^\]]+)", info)
        paths += ["/lib/" + name for name in re.findall(r"\(NEEDED\).*?\[(.+?)\]", info)]
        for dest in paths:
            if dest in files:
                continue
            if not re.fullmatch(r"/lib(?:64)?/[a-zA-Z0-9_+-][a-zA-Z0-9_.+-]*", dest):
                sys.exit(f"Unsupported library path {dest} in {elf}")
            name = Path(dest).name
            if build.LIBC == "musl":
                lib = Path("build/toolchains") / arch / "lib" / name
                if name.startswith("ld-musl-"):
                    lib = lib.with_name("libc.so")
            else:
                lib = Path(subprocess.check_output([gcc, "-print-file-name=" + name],
                                                    text=True).strip())
                if not lib.is_absolute():
                    sys.exit(f"{gcc} cannot resolve {name} for {elf}")
            if not lib.is_file():
                sys.exit(f"Missing {lib} required by {elf}")
            files[dest] = lib
            pending.append(lib)
    return files


def pack(arch, programs, seed, busybox, size):
    disk = build.output_dir(arch) / "tests.img"
    with tempfile.TemporaryDirectory(dir=disk.parent) as tmp:
        root = Path(tmp) / "root"
        for folder in ("musl", "bin", "dev", "proc", "sys", "tmp", "tests"):
            (root / folder).mkdir(parents=True)
        (root / "tmp").chmod(0o1777)
        bb = root / "musl/busybox"
        if busybox:
            shutil.copyfile(busybox, bb)
        else:
            if not seed.is_file():
                sys.exit(f"Missing {seed}. Set TEST_BUSYBOX to a static {arch} BusyBox.")
            subprocess.run(["debugfs", "-R", f"dump /musl/busybox {bb}", seed], check=True)
        bb.chmod(0o755)
        build.verify(bb, build.TARGETS[arch][2])
        for name in ("sh", "busybox"):
            (root / "bin" / name).symlink_to("/musl/busybox")

        # Compare the actual input bytes, so separate kernel runs reuse one disk.
        manifest = [f"{arch} {size} {digest(Path(__file__))}", f"{digest(bb)} /musl/busybox"]
        libraries = runtime(arch, programs)
        for dest, lib in sorted(libraries.items()):
            manifest.append(f"{digest(lib)} {dest}")
        for name, elf in programs.items():
            manifest.append(f"{digest(elf)} /tests/{name}")
        contents = "\n".join(manifest) + "\n"
        if disk.is_file() and disk.stat().st_size == size * 1024**2:
            old = subprocess.check_output(["debugfs", "-R", "cat /tests.manifest", disk],
                                          stderr=subprocess.DEVNULL, text=True)
            if old == contents:
                print(f"Reusing tests/{disk} ({len(programs)} programs)")
                return
        (root / "tests.manifest").write_text(contents)
        files = {f"/tests/{name}": elf for name, elf in programs.items()}
        for name, elf in (files | libraries).items():
            dest = root / name.lstrip("/")
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(elf, dest)
            dest.chmod(0o755)
        image = Path(tmp) / "disk"
        with image.open("wb") as f:
            f.truncate(size * 1024**2)
        subprocess.run(["mkfs.ext4", "-q", "-F", "-b", "4096", "-L", f"tests-{arch}",
                        "-d", root, image], check=True)
        image.replace(disk)
        print(f"Created tests/{disk} ({len(programs)} programs, {size} MiB)")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=build.TARGETS)
    parser.add_argument("seed", type=Path)
    parser.add_argument("--size", type=int, default=256)
    args = parser.parse_args()
    if args.size < 32:
        parser.error("TEST_IMAGE_MB must be at least 32")
    seed = args.seed.resolve()
    busybox = os.environ.get("TEST_BUSYBOX")
    busybox = Path(busybox).resolve() if busybox else None
    os.environ["PATH"] += ":/usr/sbin"
    os.environ.pop("TEST_CASE", None)
    try:
        programs = build.main(args.arch)
        pack(args.arch, programs, seed, busybox, args.size)
    except (OSError, subprocess.CalledProcessError) as exc:
        sys.exit(str(exc))
