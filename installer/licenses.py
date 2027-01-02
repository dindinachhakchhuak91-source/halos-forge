"""Writes the licenses of everything built into halos.exe and halos-mcp.exe to one text file.

    python installer/licenses.py <file>

build.py puts it in the installer. Stops with an error if a library has a license this
can't find the text of, so that nothing is left out unnoticed.
"""
import json, re, subprocess, sys
from html.parser import HTMLParser
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = "x86_64-pc-windows-msvc"
NAMES = re.compile(r"licen[sc]e|copying|copyright|notice|^OFL|^UFL", re.I)
# Some libraries name their license but don't include its text: the same text from another
# library here is used. The first one that the library offers is taken.
STANDARD = {"Apache-2.0": ("Apache License", "Version 2.0, January 2004", "END OF TERMS AND CONDITIONS"), "BSL-1.0": ("Boost Software License - Version 1.0",)}


def run(*cmd: str) -> str:
    return subprocess.run(cmd, cwd=ROOT, check=True, capture_output=True, encoding="utf-8").stdout


def read(path: Path) -> str:
    text = path.read_text(encoding="utf-8-sig", errors="replace")
    return "\n".join(line.rstrip() for line in text.splitlines()).strip("\n")


def shipped() -> list[dict]:
    """The libraries that end up in the two programs, not those for tests or other systems."""
    tree = run("cargo", "tree", "--locked", "-p", "halos-app", "-p", "halos-agent", "-e", "normal", "--target", TARGET, "--prefix", "none", "-f", "{p}")
    used = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
    meta = json.loads(run("cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", TARGET))
    return sorted((p for p in meta["packages"] if p["source"] and (p["name"], "v" + p["version"]) in used), key=lambda p: (p["name"], p["version"]))


def files(package: dict) -> list[Path]:
    folder = Path(package["manifest_path"]).parent
    found = [f for f in folder.rglob("*") if f.is_file() and NAMES.search(f.name) and f.suffix not in (".rs", ".py", ".html") and "tests" not in f.relative_to(folder).parts]
    if package["name"] == "epaint_default_fonts":
        found += [f for f in (folder / "fonts").glob("*.txt") if f not in found]
    return sorted(found)


class Text(HTMLParser):
    """The words of a web page, without its tags."""

    def __init__(self):
        super().__init__()
        self.out, self.skip = [], False

    def handle_starttag(self, tag, attrs):
        self.skip = tag in ("style", "script")
        if tag in ("p", "li", "h1", "h2", "h3", "h4", "pre", "br", "div", "summary"):
            self.out.append("\n")

    def handle_endtag(self, tag):
        self.skip = False

    def handle_data(self, data):
        if not self.skip:
            self.out.append(data)


def rust_library() -> str:
    page = Path(run("rustc", "--print", "sysroot").strip()) / "share/doc/rust/COPYRIGHT-library.html"
    text = Text()
    text.feed(page.read_text(encoding="utf-8"))
    return re.sub(r"\n\s*\n\s*\n+", "\n\n", "".join(text.out)).strip()


# Halos Encore: the AI models, and what is made from them inside the programs. The big files are
# downloaded by the user; the graphs and the small pitch model are built in.
MODELS = [
    ("Advance Voice Changer: RVC (Retrieval-based Voice Conversion WebUI)", "https://github.com/RVC-Project/Retrieval-based-Voice-Conversion-WebUI", "MIT", "Copyright (c) 2023 liujing04\nCopyright (c) 2023 源文雨\nCopyright (c) 2023 Ftps"),
    ("Advance Voice Changer: VITS, which RVC is built on", "https://github.com/jaywalnut310/vits", "MIT", "Copyright (c) 2021 Jaehyeon Kim"),
    ("Advance Voice Changer: HiFi-GAN, which VITS is built on", "https://github.com/jik876/hifi-gan", "MIT", "Copyright (c) 2020 Jungil Kong"),
    ("Advance Voice Changer: ContentVec", "https://github.com/auspicious3000/contentvec", "MIT", "Copyright (c) 2019"),
    ("Advance Voice Changer: SwiftF0", "https://github.com/lars76/swift-f0", "MIT", "Copyright (c) 2025-2026 Lars Nieradzik"),
]
VCTK = """The voices of the Advance Voice Changer are mixtures of speakers that RVC learned from the
CSTR VCTK Corpus by Junichi Yamagishi, Christophe Veaux and Kirsten MacDonald, University of
Edinburgh, The Centre for Speech Technology Research (https://doi.org/10.7488/ds/2645),
licensed under CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/). Changed: learned by
a model, and mixed."""
MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""


def collect() -> str:
    packages = shipped()
    texts: dict[str, tuple[str, list[str]]] = {}
    without = []

    def add(text: str, name: str):
        # The same text with other spacing counts as the same.
        users = texts.setdefault(" ".join(text.split()), (text, []))[1]
        if name not in users:
            users.append(name)

    for p in packages:
        found = files(p)
        for f in found:
            add(read(f), f"{p['name']} {p['version']}")
        if not found:
            without.append(p)
    for p in without:
        offered = re.split(r"\s+OR\s+|/", p["license"] or "")
        for name, marks in STANDARD.items():
            same = [t for t, _ in texts.values() if all(m in t for m in marks)]
            if name in offered and same:
                # Without what follows the terms: that is the other library's copyright line.
                text = min(same, key=len)
                end = text.find(marks[-1]) + len(marks[-1]) if name == "Apache-2.0" else None
                add(text[:end], f"{p['name']} {p['version']}")
                break
        else:
            sys.exit(f"No license text for {p['name']} {p['version']} ({p['license']}): see installer/licenses.py")

    line = "=" * 80
    out = ["Halos Forge is under the MIT License:", "", read(ROOT / "LICENSE"), "", line, "",
           "It is built with the software and fonts below, each under its own license.",
           "FFmpeg is a separate program: see \"FFmpeg license.txt\".", ""]
    for p in packages:
        out.append(f"{p['name']} {p['version']}: {p['license'] or 'see below'}")
        if p["authors"]:
            out.append("    by " + ", ".join(re.sub(r"\s*<[^>]*>", "", a) for a in p["authors"]))
        if p["repository"]:
            out.append("    " + p["repository"])
    for text, users in texts.values():
        out += ["", line, "Used by: " + ", ".join(users), line, "", text]
    out += ["", line, "AI models (Halos Encore)", line, ""]
    for name, where, kind, who in MODELS:
        out += [f"{name}: {kind}", "    " + where, *("    " + w for w in who.splitlines())]
    out += ["", VCTK, "", "The MIT License of the models above:", "", MIT]
    out += ["", line, "The Rust standard library", line, "", rust_library(), ""]
    return "\n".join(out)


if __name__ == "__main__":
    Path(sys.argv[1]).write_text(collect(), encoding="utf-8-sig", newline="\r\n")
