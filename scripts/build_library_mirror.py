#!/usr/bin/env python3
# Copyright (C) 2026 jango-blockchained (hoox-sh)
# SPDX-License-Identifier: AGPL-3.0-or-later OR LicenseRef-Commercial
"""Build a symlink-only library search path tree for the local pine corpus.

The pyne evaluator resolves `import <Ns>/<Name>/<version>` against
`<path>/<Ns>/<Name>/<version>.pine` (first match wins, no network). The
corpus on disk is flat per set (`<corpus-root>/<set>/libraries/<file>.pine`)
and its MANIFEST.json carries no published library version, so this tool
reconstructs the `<Ns>/<Name>/<version>.pine` layout as symlinks only.

Usage:
    python3 scripts/build_library_mirror.py [--corpus-root DIR] [--out DIR] SEED.pine [SEED.pine ...]

SEED files are scanned for `import` lines; each imported library is resolved
by manifest title (exactly one match across all sets, else the tool exits
non-zero and lists the searched paths) and symlinked to
`<out>/<Ns>/<Name>/<version>.pine`. Resolved libraries are scanned
recursively for their own imports. Existing symlinks are replaced; real
files are never overwritten. No file contents are copied and nothing is
fetched from the network.
"""

import argparse
import json
import os
import re
import sys
from pathlib import Path

IMPORT_RE = re.compile(r"^\s*import\s+([A-Za-z0-9_.\-]+)/([A-Za-z0-9_]+)/([0-9]+)\b")


def load_libraries(corpus_root: Path):
    """Index corpus libraries by title: title -> list of (set, abs source path)."""
    by_title = {}
    manifests = sorted(corpus_root.glob("*/MANIFEST.json"))
    if not manifests:
        raise SystemExit(f"error: no MANIFEST.json found under {corpus_root}")
    for manifest in manifests:
        data = json.loads(manifest.read_text())
        set_name = manifest.parent.name
        for row in data.get("scripts", []):
            if row.get("kind") != "library":
                continue
            src = manifest.parent / row["file"]
            by_title.setdefault(row["title"], []).append((set_name, src))
    return by_title


def resolve(name, by_title, corpus_root):
    matches = by_title.get(name, [])
    if len(matches) == 1:
        return matches[0][1]
    searched = f"{corpus_root}/*/MANIFEST.json (libraries[kind=library], title={name!r})"
    if not matches:
        raise SystemExit(f"error: library {name!r} not found in local corpus; searched: {searched}")
    listing = ", ".join(f"{s}:{p}" for s, p in matches)
    raise SystemExit(f"error: library {name!r} is ambiguous in local corpus ({listing}); refusing to guess")


def scan_imports(path: Path):
    try:
        text = path.read_text(errors="replace")
    except OSError as exc:
        raise SystemExit(f"error: cannot read {path}: {exc}")
    for line in text.splitlines():
        m = IMPORT_RE.match(line)
        if m:
            yield m.group(1), m.group(2), int(m.group(3))


def main():
    repo = Path(__file__).resolve().parent.parent
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--corpus-root", type=Path, default=repo.parent / "pynescript" / "tests" / "data")
    ap.add_argument("--out", type=Path, default=Path("/tmp/pyne-libs"))
    ap.add_argument("seeds", nargs="+", type=Path, help=".pine files to scan for imports")
    args = ap.parse_args()

    corpus_root = args.corpus_root.resolve()
    if not corpus_root.is_dir():
        raise SystemExit(f"error: corpus root not found: {corpus_root}")
    by_title = load_libraries(corpus_root)

    seen = set()
    queue = []
    for seed in args.seeds:
        queue.extend(scan_imports(seed.resolve() if seed.is_absolute() else (Path.cwd() / seed).resolve()))

    planned = []
    while queue:
        ns, name, version = queue.pop(0)
        key = (ns, name, version)
        if key in seen:
            continue
        seen.add(key)
        src = resolve(name, by_title, corpus_root)
        planned.append((ns, name, version, src))
        queue.extend(scan_imports(src))

    for ns, name, version, src in planned:
        link = args.out / ns / name / f"{version}.pine"
        if link.is_symlink() or link.exists():
            if not link.is_symlink():
                raise SystemExit(f"error: refusing to overwrite real file: {link}")
            link.unlink()
        link.parent.mkdir(parents=True, exist_ok=True)
        link.symlink_to(src)
        print(f"{link} -> {src}")
    print(f"ok: {len(planned)} symlink(s) under {args.out}")


if __name__ == "__main__":
    main()
