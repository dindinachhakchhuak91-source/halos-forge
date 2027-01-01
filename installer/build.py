"""Builds HalosForge-<version>.zip (with setup.exe in it) in the project folder.

    python installer/build.py <halos.exe> [work folder] [folder for the zip]

Needs Pillow, and FFmpeg on the PATH: its two programs go in with the app. Build
halos.exe for other computers like this, so that it needs no Visual C++ runtime and
doesn't hold the paths of this one:

    RUSTFLAGS="-C target-feature=+crt-static --remap-path-prefix=<home>\\.cargo=cargo"
    cargo build --release -p halos-app -p halos-agent --target-dir <another folder>
"""
import ctypes, hashlib, io, re, shutil, struct, subprocess, sys, tempfile, zipfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from PIL import Image

import licenses

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
CSC = r"C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
PART = 64 << 20
CACHE = Path(tempfile.gettempdir()) / "halos-installer-parts"
cab = ctypes.WinDLL("cabinet", use_last_error=True)
VP, SZ = ctypes.c_void_p, ctypes.c_size_t
cab.CreateCompressor.argtypes = [ctypes.c_uint32, VP, ctypes.POINTER(VP)]
cab.SetCompressorInformation.argtypes = [VP, ctypes.c_int, VP, SZ]
cab.Compress.argtypes = [VP, VP, SZ, VP, SZ, ctypes.POINTER(SZ)]
cab.CloseCompressor.argtypes = [VP]


def pack(data: bytes) -> bytes:
    """Windows' own LZMS compression, which setup.exe can undo without extra code."""
    # Packing is slow and FFmpeg rarely changes: parts packed before are used again.
    kept = CACHE / hashlib.sha256(data).hexdigest()
    if kept.exists():
        return kept.read_bytes()
    h, n, block = VP(), SZ(), ctypes.c_uint32(PART)
    if not cab.CreateCompressor(5, None, ctypes.byref(h)):
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        cab.SetCompressorInformation(h, 1, ctypes.byref(block), 4)
        out = ctypes.create_string_buffer(len(data) + (1 << 20))
        if not cab.Compress(h, data, len(data), out, len(out), ctypes.byref(n)):
            raise ctypes.WinError(ctypes.get_last_error())
        packed = ctypes.string_at(out, n.value)
        CACHE.mkdir(parents=True, exist_ok=True)
        kept.write_bytes(packed)
        return packed
    finally:
        cab.CloseCompressor(h)


def compile_setup(out: Path, icon: Path, logo: Path, *extra: str):
    subprocess.run([CSC, "/nologo", "/target:winexe", "/platform:x64", "/optimize+", f"/out:{out}", f"/win32icon:{icon}", f"/win32manifest:{HERE / 'setup.manifest'}", f"/resource:{logo},logo.png", *extra, str(HERE / "Setup.cs")], check=True)


def main():
    # Raise the version for every build that is sent to somebody, in both files.
    version = re.search(r'"DisplayVersion", "([\d.]+)"', (HERE / "Setup.cs").read_text(encoding="utf-8"))[1]
    cargo = re.search(r'^version = "([\d.]+)"', (ROOT / "Cargo.toml").read_text(encoding="utf-8"), re.M)[1]
    if version != cargo:
        sys.exit(f"installer/Setup.cs says {version}, but Cargo.toml says {cargo}.")
    halos = Path(sys.argv[1]).resolve()
    work = Path(sys.argv[2] if len(sys.argv) > 2 else tempfile.mkdtemp()).resolve()
    work.mkdir(parents=True, exist_ok=True)
    pic = Image.open(ROOT / "crates/halos-app/assets/logo.png").convert("RGBA")
    pic.save(work / "halos.ico", sizes=[(s, s) for s in (16, 24, 32, 48, 64, 128, 256)])
    pic.resize((208, 208), Image.LANCZOS).save(work / "logo.png")
    compile_setup(work / "stub.exe", work / "halos.ico", work / "logo.png")

    # The licenses of the libraries and fonts inside the two programs.
    (work / "licenses.txt").write_text(licenses.collect(), encoding="utf-8-sig", newline="\r\n")

    ff = Path(shutil.which("ffmpeg")).resolve().parent
    files = {
        "halos.exe": halos,
        # Built beside it: what AI apps start to use Halos (MCP in the top menu).
        "halos-mcp.exe": halos.with_name("halos-mcp.exe"),
        "halos.ico": work / "halos.ico",
        "ffmpeg.exe": ff / "ffmpeg.exe",
        "ffprobe.exe": ff / "ffprobe.exe",
        "Third-party licenses.txt": work / "licenses.txt",
        # FFmpeg is GPL: its license and where its source is go along with it.
        "FFmpeg license.txt": ff.parent / "LICENSE",
        "FFmpeg readme.txt": ff.parent / "README.txt",
    }
    data = {n: p.read_bytes() for n, p in files.items()}
    # Build folders end up in error messages: blank out this computer's user folder.
    for home in {str(Path.home()), Path.home().as_posix()}:
        for exe in ("halos.exe", "halos-mcp.exe"):
            data[exe] = data[exe].replace(home.encode(), b"x" * len(home.encode()))
    body = io.BytesIO()
    body.write(struct.pack("<qi", sum(map(len, data.values())), len(data)))
    with ThreadPoolExecutor(4) as pool:
        jobs = {n: [(len(d[i:i + PART]), pool.submit(pack, d[i:i + PART])) for i in range(0, len(d), PART)] for n, d in data.items()}
        for n, d in data.items():
            name = n.encode()
            body.write(bytes([len(name)]) + name + hashlib.sha256(d).digest() + struct.pack("<i", len(jobs[n])))
            for raw, j in jobs[n]:
                body.write(struct.pack("<ii", raw, len(j.result())) + j.result())
    stub = (work / "stub.exe").read_bytes()
    setup = work / "setup.exe"
    # A signature starts at a multiple of 8, right after our last bytes: pad to that here, so
    # that signing adds nothing in between and setup.exe still finds its files.
    pad = b"\0" * (-(len(stub) + body.tell()) % 8)
    setup.write_bytes(stub + body.getvalue() + pad + struct.pack("<q", len(stub)) + b"HALOSPK1")
    out = Path(sys.argv[3] if len(sys.argv) > 3 else ROOT) / f"HalosForge-{version}.zip"
    with zipfile.ZipFile(out, "w", zipfile.ZIP_STORED) as z:
        z.write(setup, "setup.exe")
    print(f"{out}: {out.stat().st_size / 1e6:.0f} MB")


if __name__ == "__main__":
    main()
