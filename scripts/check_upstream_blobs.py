#!/usr/bin/env python3
"""Prove the port has not drifted from the pinned upstream baseline.

Upstream deleted its Rust sources, so `scripts/upstream-baseline.json` is the
only remaining external anchor: it records, by git blob hash, which files of
`crates/fqapi-core` must stay byte-identical to the last upstream commit that
still carried them (`11f463a9`). This script re-checks that claim from the
working tree alone - no network, no upstream checkout, no git history.

It fails when:

* a file that must be identical has changed or disappeared;
* a file on the "never port" list has appeared;
* a file that must exist (deviation or local-only) is gone;
* a file exists under `src/`, `tests/` or `testdata/` that the baseline does
  not mention at all - a new file has to be classified on purpose, otherwise
  the anchor quietly stops being an anchor.

Run it in CI next to the doc contract check.
"""

from __future__ import annotations

import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CORE = ROOT / "crates" / "fqapi-core"
BASELINE = ROOT / "scripts" / "upstream-baseline.json"


def hash_object(path: Path) -> str:
    # `--no-filters` is deliberate: without it `git hash-object` runs the clean
    # filter from .gitattributes, so a working tree that came out CRLF would
    # hash to the same id as the pinned LF blob and the drift would slip
    # through. Every path in scope is pinned to LF, so raw bytes are the
    # contract.
    proc = subprocess.run(
        ["git", "hash-object", "--no-filters", str(path)],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        cwd=ROOT,
    )
    if proc.returncode != 0:
        raise SystemExit(f"git hash-object failed for {path}: {proc.stderr.strip()}")
    return proc.stdout.strip()


def main() -> int:
    if not BASELINE.is_file():
        print(f"missing baseline: {BASELINE.relative_to(ROOT)}")
        return 1

    baseline = json.loads(BASELINE.read_text(encoding="utf-8"))
    identical: dict[str, str] = baseline["identical"]
    deviates: list[str] = baseline["deviates"]
    not_ported: list[str] = baseline["not_ported"]
    local_only: list[str] = baseline["local_only"]
    scopes: list[str] = baseline["scope"]

    problems: list[str] = []

    for rel, expected in sorted(identical.items()):
        local = CORE / rel
        if not local.is_file():
            problems.append(f"{rel}: must stay identical to upstream but is missing")
            continue
        actual = hash_object(local)
        if actual != expected:
            problems.append(
                f"{rel}: drifted from upstream (baseline {expected[:12]}, working tree {actual[:12]})"
            )

    for rel in deviates:
        if not (CORE / rel).is_file():
            problems.append(f"{rel}: registered deviation disappeared")

    for rel in not_ported:
        if (CORE / rel).is_file():
            problems.append(f"{rel}: on the never-port list but present locally")

    for rel in local_only:
        if not (CORE / rel).is_file():
            problems.append(f"{rel}: local-only file disappeared")

    known = set(identical) | set(deviates) | set(not_ported) | set(local_only)
    for scope in scopes:
        base = CORE / scope
        if not base.is_dir():
            continue
        for path in sorted(base.rglob("*")):
            if not path.is_file():
                continue
            rel = path.relative_to(CORE).as_posix()
            if rel not in known:
                problems.append(
                    f"{rel}: not in the baseline - classify it (identical / deviates / "
                    f"not_ported / local_only) and regenerate scripts/upstream-baseline.json"
                )

    print(f"upstream commit  : {baseline['upstream_commit'][:8]}")
    print(f"identical        : {len(identical)}")
    print(f"deviates         : {len(deviates)}")
    print(f"not ported       : {len(not_ported)}")
    print(f"local only       : {len(local_only)}")

    if problems:
        print(f"\n{len(problems)} problem(s):")
        for problem in problems:
            print(f"  - {problem}")
        return 1

    print("\nOK: crates/fqapi-core still matches the pinned upstream baseline")
    return 0


if __name__ == "__main__":
    sys.exit(main())
