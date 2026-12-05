#!/usr/bin/env python3
"""Detect when upstream's precompiled core changes.

Upstream deleted its Rust sources and now ships `prebuilt/core/` binaries, so
there is nothing left to diff. The one signal that still says "the core moved"
is the binaries themselves: when upstream rebuilds the core, the blobs in
`prebuilt/core/` change.

This script records those blob ids and reports drift against the recording.
It is a **manual** tool, deliberately not wired into CI: it needs network
access and an upstream that may rewrite its history at any time, and neither
belongs in a build gate.

Usage::

    python scripts/check_upstream_core.py            # report drift
    python scripts/check_upstream_core.py --update   # record the current state

Requires `gh` on PATH and an authenticated session (`gh auth status`). Only the
GitHub contents API is read - no binary is downloaded, so a run costs one
request per directory listing plus one for the branch head.

Exit code 0 means "unchanged", 1 means "drift detected", 2 means "could not
check". A drift report is not a defect by itself: it means upstream shipped a
new core and the recorded expectation is stale. Read the report, decide whether
anything in it matters for this port, then re-record with --update.
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
STATE = ROOT / "scripts" / "upstream-core-state.json"
UPSTREAM_REPO = "ch6vip/novel-sound"
CORE_PATH = "prebuilt/core"
BRANCH = "master"


def gh(*args: str) -> str:
    proc = subprocess.run(
        ["gh", "api", *args],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    if proc.returncode != 0:
        raise SystemExit(f"gh api {' '.join(args)} failed: {proc.stderr.strip()}")
    return proc.stdout


def current_state() -> dict:
    listing = json.loads(gh(f"repos/{UPSTREAM_REPO}/contents/{CORE_PATH}?ref={BRANCH}"))
    files = {
        entry["path"]: {"blob": entry["sha"], "size": entry["size"]}
        for entry in listing
        if entry.get("type") == "file"
    }
    head = json.loads(gh(f"repos/{UPSTREAM_REPO}/commits/{BRANCH}"))["sha"]
    return {"upstream_repository": f"https://github.com/{UPSTREAM_REPO}", "branch": BRANCH,
            "head": head, "files": files}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--update", action="store_true", help="record the current upstream state")
    args = parser.parse_args()

    try:
        now = current_state()
    except SystemExit as exc:
        print(f"could not check upstream: {exc}")
        return 2

    if args.update or not STATE.is_file():
        STATE.write_text(json.dumps(now, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        print(f"recorded {len(now['files'])} file(s) from {UPSTREAM_REPO}@{now['head'][:8]}")
        return 0

    recorded = json.loads(STATE.read_text(encoding="utf-8"))
    old, new = recorded["files"], now["files"]

    added = sorted(set(new) - set(old))
    removed = sorted(set(old) - set(new))
    changed = sorted(p for p in set(old) & set(new) if old[p]["blob"] != new[p]["blob"])

    print(f"upstream        : {UPSTREAM_REPO}@{BRANCH}")
    print(f"recorded head   : {recorded['head'][:8]}")
    print(f"current head    : {now['head'][:8]}")
    print(f"recorded files  : {len(old)}")
    print(f"current files   : {len(new)}")

    if not (added or removed or changed):
        print("\nOK: upstream's precompiled core is unchanged since the recording")
        return 0

    print(f"\n{len(added) + len(removed) + len(changed)} change(s) in {CORE_PATH}/:")
    for path in added:
        print(f"  + {path}  ({new[path]['size']} bytes, blob {new[path]['blob'][:12]})")
    for path in removed:
        print(f"  - {path}  (was blob {old[path]['blob'][:12]})")
    for path in changed:
        print(
            f"  ~ {path}  blob {old[path]['blob'][:12]} -> {new[path]['blob'][:12]}"
            f"  ({old[path]['size']} -> {new[path]['size']} bytes)"
        )
    print("\nUpstream rebuilt or replaced its core. Nothing in this repository changed;")
    print("re-record with --update once you have decided the drift does not matter here.")
    return 1


if __name__ == "__main__":
    sys.exit(main())
