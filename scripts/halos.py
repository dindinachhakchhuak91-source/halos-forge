"""Call a Halos tool from the command line, through halos-mcp (the same path any MCP
client uses). The open app is used when it's running; otherwise a headless project.

    python scripts/halos.py get_project
    python scripts/halos.py add_shape "{\"kind\":\"star\"}"
    python scripts/halos.py snapshot "{}" --png out.png

Prints the tool's JSON result; a snapshot's picture is written to --png (default
halos-snapshot.png in the temp folder) and its path printed.
"""

import base64
import json
import os
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
# HALOS_MCP picks another build (e.g. a newer one while the usual exe is in use).
EXE = os.environ.get("HALOS_MCP") or os.path.join(ROOT, "target", "release", "halos-mcp.exe" if os.name == "nt" else "halos-mcp")


def main():
    args = sys.argv[1:]
    png = os.path.join(tempfile.gettempdir(), "halos-snapshot.png")
    if "--png" in args:
        i = args.index("--png")
        png = os.path.abspath(args[i + 1])
        del args[i : i + 2]
    if not args:
        print(__doc__)
        return 2
    tool = args[0]
    arguments = json.loads(args[1]) if len(args) > 1 else {}
    msgs = [
        {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "halos.py", "version": "1"}}},
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
        {"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": tool, "arguments": arguments}},
    ]
    if tool == "list":
        msgs[2] = {"jsonrpc": "2.0", "id": 2, "method": "tools/list"}
    out = subprocess.run([EXE], input="\n".join(json.dumps(m) for m in msgs) + "\n", capture_output=True, text=True, encoding="utf-8", timeout=180).stdout
    for line in out.splitlines():
        m = json.loads(line)
        if m.get("id") != 2:
            continue
        r = m.get("result", {})
        if tool == "list":
            for t in r["tools"]:
                print(f"{t['name']}: {t['description']}")
            return 0
        for c in r.get("content", []):
            if c["type"] == "image":
                with open(png, "wb") as f:
                    f.write(base64.b64decode(c["data"]))
                print(f"PNG: {png}")
            else:
                print(c["text"])
        return 1 if r.get("isError") else 0
    print(out or "no answer from halos-mcp")
    return 1


if __name__ == "__main__":
    sys.exit(main())
