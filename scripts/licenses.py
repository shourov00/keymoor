#!/usr/bin/env python3
"""Collects the licences of everything that goes into the apps: apple/App/Resources/Licenses.txt. Needs `npm ci` in web/ before."""
import json, pathlib, subprocess
root = pathlib.Path(__file__).parent.parent
seen = {}
for folder, target, names in [
    ("core", "aarch64-apple-darwin", ["core-ffi"]), ("core", "wasm32-unknown-unknown", ["core-web"]), ("core", "x86_64-unknown-linux-musl", ["hub"]),
    ("desktop", "x86_64-pc-windows-gnu", ["kodescape-shell"]), ("desktop", "x86_64-unknown-linux-gnu", ["kodescape-shell"]), ("android/native", "aarch64-linux-android", ["kodescape-android"]),
]:
    meta = json.loads(subprocess.check_output(["cargo", "metadata", "--format-version=1", "--locked", "--filter-platform", target], cwd=root / folder))
    of = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    todo, done = [p["id"] for p in meta["packages"] if p["name"] in names], set()
    assert todo, names
    while todo:
        i = todo.pop()
        if i in done:
            continue
        done.add(i)
        # Tools for building and testing do not end up in the app, but C code that is compiled in does.
        todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"]) or of[d["pkg"]]["name"].endswith("-src")]
        if of[i]["source"]:
            seen[i] = (of[i]["name"], of[i]["version"], of[i]["license"], pathlib.Path(of[i]["manifest_path"]).parent)
lock = json.loads((root / "web/package-lock.json").read_text())["packages"]
for path, p in lock.items():
    if path and not p.get("dev") and not p.get("optional") and (root / "web" / path).is_dir():
        seen[path] = (path.split("node_modules/")[-1], p["version"], p.get("license"), root / "web" / path)
texts: dict[str, list[str]] = {}
missing = []
for n, version, license, folder in sorted(set(seen.values()), key=lambda s: (s[0].lower(), s[1])):
    files = sorted(f for f in [*folder.iterdir(), *folder.glob("*/*")] if f.is_file() and "node_modules" not in f.parts[len(folder.parts):] and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "COPYRIGHT")))
    name = f"{n} {version} ({license or 'see below'})"
    if not files:
        missing.append(name)
    for f in files:
        texts.setdefault(f.read_text(errors="replace").strip(), []).append(name)
out = ["SwiftTerm (MIT)\n\n" + (root / "scripts/SwiftTerm-LICENSE.txt").read_text().strip()]
out.append("Microsoft Edge WebView2 Loader (BSD-3-Clause), in the Windows app\n\n" + (root / "scripts/WebView2-LICENSE.txt").read_text().strip())
if missing:
    out.append("Without a licence file of their own; the licence is the one named:\n" + "\n".join(missing))
out += ["\n".join(dict.fromkeys(names)) + "\n\n" + text for text, names in texts.items()]
(root / "apple/App/Resources/Licenses.txt").write_text(("\n\n" + "=" * 80 + "\n\n").join(out) + "\n")
print(len(seen), "packages,", len(missing), "without a file")
print(sorted({s[2] or "?" for s in seen.values()}))
