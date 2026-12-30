"""Prints the licences of every library that is a part of EngineX. Cargo has their files, so nothing is written by hand."""
import json
import pathlib
import subprocess
import sys

sys.stdout.reconfigure(encoding="utf-8", newline="\n")
meta = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked"], check=True, capture_output=True, encoding="utf-8").stdout)
root = meta["resolve"]["root"]
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
used, todo = set(), [root]
while todo:
    one = todo.pop()
    if one in used:
        continue
    used.add(one)
    # Tools that only help to build it are not a part of the program.
    todo += [d["pkg"] for d in nodes[one]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
print("EngineX is made with these libraries, unchanged. Each one keeps its own licence, and its source is at the address below its name.\n")
for p in sorted((p for p in meta["packages"] if p["id"] in used - {root}), key=lambda p: p["name"]):
    print("=" * 100)
    print(f"{p['name']} {p['version']}   {p['license'] or 'see below'}\n{p['repository'] or 'https://crates.io/crates/' + p['name']}\n")
    for f in sorted(pathlib.Path(p["manifest_path"]).parent.iterdir()):
        if f.is_file() and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "COPYRIGHT")):
            print(f.read_text(encoding="utf-8", errors="replace").strip() + "\n")
