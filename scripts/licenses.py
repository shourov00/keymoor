#!/usr/bin/env python3
"""Collects the licences of everything that goes into the app: App/Resources/Licenses.txt."""
import json, pathlib, subprocess
root = pathlib.Path(__file__).parent.parent
meta = json.loads(subprocess.check_output(["cargo", "metadata", "--format-version=1", "--locked", "--filter-platform", "aarch64-apple-darwin"], cwd=root / "core"))
packages = {p["id"]: p for p in meta["packages"]}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
seen, todo = set(), [p["id"] for p in meta["packages"] if p["name"] == "core-ffi"]
while todo:
    i = todo.pop()
    if i in seen:
        continue
    seen.add(i)
    # Tools for building and testing do not end up in the app.
    todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
texts: dict[str, list[str]] = {}
missing = []
for p in sorted((packages[i] for i in seen if packages[i]["source"]), key=lambda p: p["name"]):
    folder = pathlib.Path(p["manifest_path"]).parent
    files = sorted(f for f in folder.iterdir() if f.is_file() and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "COPYRIGHT")))
    name = f"{p['name']} {p['version']} ({p['license'] or 'see below'})"
    if not files:
        missing.append(name)
    for f in files:
        texts.setdefault(f.read_text(errors="replace").strip(), []).append(name)
out = ["SwiftTerm (MIT)\n\n" + (root / "scripts/SwiftTerm-LICENSE.txt").read_text().strip()]
if missing:
    out.append("Without a licence file of their own; the licence is the one named:\n" + "\n".join(missing))
out += ["\n".join(dict.fromkeys(names)) + "\n\n" + text for text, names in texts.items()]
(root / "apple/App/Resources/Licenses.txt").write_text(("\n\n" + "=" * 80 + "\n\n").join(out) + "\n")
print(len(seen), "packages,", len(missing), "without a file")
print(sorted({packages[i]["license"] or "?" for i in seen}))
