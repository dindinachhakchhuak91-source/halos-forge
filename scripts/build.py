"""Builds halos.exe and halos-mcp.exe for release, in target/release.

    python scripts/build.py

Works while they are running: Windows doesn't let a running program be replaced, but it can be
renamed. It goes on as it was; whoever starts it next gets the new one. So there is never a
reason to build into another folder, which takes up to 10 GB each.
"""
import os, subprocess, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "target" / "release"
# Cargo makes each in deps, and links it to where it is used.
PROGRAMS = [OUT / f for f in ("halos.exe", "halos-mcp.exe", "deps/halos.exe", "deps/halos_mcp.exe")]


def running(exe: Path) -> bool:
    try:
        with open(exe, "r+b"):
            return False
    except FileNotFoundError:
        return False
    except PermissionError:
        return True


def main():
    # Those put aside before and closed since.
    for old in [*OUT.glob("*.in-use-*"), *OUT.glob("deps/*.in-use-*")]:
        try:
            old.unlink()
        except OSError:
            pass
    aside = []
    for exe in PROGRAMS:
        if running(exe):
            to = next(p for n in range(1000) if not (p := exe.with_name(f"{exe.name}.in-use-{n}")).exists())
            exe.rename(to)
            aside.append((exe, to))
    code = 1
    try:
        code = subprocess.run(["cargo", "build", "--release", "-p", "halos-app", "-p", "halos-agent", *sys.argv[1:]], cwd=ROOT).returncode
    finally:
        for exe, to in aside:
            # It didn't work: as it was.
            if not exe.exists():
                to.rename(exe)
    size = sum(os.path.getsize(os.path.join(d, f)) for d, _, files in os.walk(ROOT / "target") for f in files) / 1e9
    print(f"target: {size:.1f} GB" + (". Much of it is from older versions: `cargo clean --profile dev` makes room" if size > 25 else ""))
    sys.exit(code)


if __name__ == "__main__":
    main()
