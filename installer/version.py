"""Gives Halos Forge its next version, everywhere it is written.

    python installer/version.py          raises the last number (0.1.6 -> 0.1.7)
    python installer/version.py 0.2.0    or the one you say

That is Cargo.toml (and Cargo.lock), installer/Setup.cs, and the download button in the
README (docs/download.svg). build.py stops if one of them was forgotten.
"""
import re, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
N = r"(\d+\.\d+\.\d+)"
PLACES = {
    "Cargo.toml": [rf'(?m)^version = "{N}"'],
    "installer/Setup.cs": [rf'AssemblyVersion\("{N}\.0"\)', rf'"DisplayVersion", "{N}"'],
    "docs/download.svg": [rf"Download for Windows, version {N}", rf">Version {N}<"],
}


def read(name: str) -> str:
    # As it is: line ends stay what they are.
    return (ROOT / name).read_bytes().decode("utf-8")


def versions() -> dict[str, str]:
    """What each place says."""
    found = {}
    for name, places in PLACES.items():
        for i, p in enumerate(places):
            m = re.search(p, read(name))
            found[f"{name} ({i + 1})" if len(places) > 1 else name] = m[1] if m else "nothing"
    return found


def current() -> str:
    """The version, if every place says the same."""
    found = versions()
    if len(set(found.values())) != 1:
        sys.exit("The version differs: " + ", ".join(f"{n} says {v}" for n, v in found.items()) + ".\nRun: python installer/version.py <version>")
    return next(iter(found.values()))


def main():
    old = versions()["Cargo.toml"]
    a, b, c = map(int, old.split("."))
    new = sys.argv[1].removeprefix("v") if len(sys.argv) > 1 else f"{a}.{b}.{c + 1}"
    if not re.fullmatch(N, new):
        sys.exit(f"{new} is not a version like 0.1.7.")
    for name, places in PLACES.items():
        text = read(name)
        for p in places:
            text, n = re.subn(p, lambda m: m[0].replace(m[1], new), text)
            if n != 1:
                sys.exit(f"{name}: found the version {n} times, not once ({p}).")
        (ROOT / name).write_bytes(text.encode("utf-8"))
    # Our own crates in Cargo.lock: those that come from nowhere else.
    lock = re.sub(rf'(name = "halos-[a-z]+"\r?\nversion = "){N}"', lambda m: f'{m[1]}{new}"', read("Cargo.lock"))
    (ROOT / "Cargo.lock").write_bytes(lock.encode("utf-8"))
    print(f"{old} -> {current()}")


if __name__ == "__main__":
    main()
