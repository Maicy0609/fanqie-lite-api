#!/usr/bin/env python3
"""Manual, read-only live probe against a server that reaches the real upstream.

CI is offline on purpose. This script is the opposite: run it by hand against a
running server with a real device pool, to learn whether the upstream contract
still holds before a user reports it.

Per probe it records:

* the HTTP status;
* the envelope's business ``code``;
* a hash **and** a tree of the response *shape* (keys and value types, never
  values), so a renamed or dropped field shows up without the report carrying
  content;
* the latency in milliseconds;
* the ids it resolved - public identifiers, needed to reproduce a run.

It never writes a response body, the bearer token, or a probe query string
into the report or the terminal. The report does record the supplied base URL,
so do not put credentials or a query string in `--base-url`.

Usage::

    python live_probe.py --token "$FQAPI_TOKEN" --out probe.json
    python live_probe.py --token "$FQAPI_TOKEN" --compare probe.json

Exit codes: 0 when every probe answered cleanly and nothing drifted against
``--compare``; 1 when a probe was refused or failed, or a shape/code changed;
2 when the script could not run at all.

A refused probe is not automatically a defect: `/api/v1/videos/{id}?mode=stream`
is known to answer `HTTP 200` with an empty body when upstream's risk control
turns the door off (`docs/PORTING-ANALYSIS.md` §9.2). The point is to see it
early and to have a recorded baseline to compare against.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from dataclasses import dataclass, field
from typing import Any, Dict, List, Optional, Tuple

DEFAULT_BASE_URL = "http://127.0.0.1:18921"
DEFAULT_TIMEOUT = 30.0
OK_CODES = (0, 200)


@dataclass
class Probe:
    name: str
    template: str
    actual: str
    params: Dict[str, Any] = field(default_factory=dict)
    needs_token: bool = True
    resolved: Dict[str, str] = field(default_factory=dict)

    def url(self, base_url: str) -> str:
        pairs = [(k, v) for k, v in self.params.items() if v is not None and v != ""]
        query = urllib.parse.urlencode(pairs)
        return f"{base_url}{self.actual}" + (f"?{query}" if query else "")


def shape_of(value: Any) -> Any:
    """Keys and value types only - never a value.

    Lists collapse to the shape of their first element, so a longer or shorter
    result set does not read as a contract change.
    """
    if isinstance(value, dict):
        return {key: shape_of(value[key]) for key in sorted(value)}
    if isinstance(value, list):
        return [shape_of(value[0])] if value else []
    if value is None:
        return "null"
    if isinstance(value, bool):
        return "bool"
    if isinstance(value, (int, float)):
        return "number"
    return "string"


def shape_digest(shape: Any) -> str:
    canonical = json.dumps(shape, sort_keys=True, separators=(",", ":"))
    return hashlib.sha256(canonical.encode("utf-8")).hexdigest()


def find_id(body: Any, key: str) -> Optional[str]:
    """First value stored under `key`, anywhere in the payload.

    Shape-agnostic on purpose: the upstream response layout is exactly what this
    probe is measuring, so hard-coding a path would make the probe fail for the
    same reason the contract did.
    """
    if isinstance(body, dict):
        if key in body and isinstance(body[key], (str, int)) and str(body[key]):
            return str(body[key])
        for value in body.values():
            found = find_id(value, key)
            if found:
                return found
    elif isinstance(body, list):
        for value in body:
            found = find_id(value, key)
            if found:
                return found
    return None


def fetch(url: str, token: Optional[str], timeout: float) -> Tuple[int, Optional[Any], Optional[int]]:
    headers = {"Authorization": f"Bearer {token}"} if token else {}
    request = urllib.request.Request(url, headers=headers)
    started = time.monotonic()
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            payload = response.read()
            status = response.status
    except urllib.error.HTTPError as exc:
        payload = exc.read()
        status = exc.code
    except urllib.error.URLError as exc:
        raise RuntimeError(f"connection failed: {exc.reason}") from None
    latency_ms = round((time.monotonic() - started) * 1000)
    try:
        body = json.loads(payload or b"{}")
    except json.JSONDecodeError:
        body = None
    return status, body, latency_ms


def classify(status: int, body: Optional[Any]) -> str:
    """`/healthz` and `/readyz` answer without an envelope, so a 2xx body with no
    `code` field is a clean answer, not a missing one. Only a non-JSON body is an
    error at 2xx.
    """
    if status in (401, 403, 429):
        return "upstream_refused"
    if status >= 500 or status == 0:
        return "error"
    if body is None:
        return "error"
    if isinstance(body, dict) and "code" in body:
        return "ok" if body["code"] in OK_CODES else "upstream_refused"
    return "ok"


class Runner:
    def __init__(self, base_url: str, token: str, timeout: float) -> None:
        self.base_url = base_url.rstrip("/")
        self.token = token
        self.timeout = timeout
        self.probes: List[Dict[str, Any]] = []
        self.skipped: List[Dict[str, str]] = []

    def run(self, probe: Probe) -> Optional[Any]:
        """Run one probe, record it, and return the parsed body for id extraction.

        The body is handed back only so a later probe can resolve an id; it is
        never stored in the report.
        """
        record: Dict[str, Any] = {
            "name": probe.name,
            "path": probe.template,
            "resolved": probe.resolved,
        }
        try:
            status, body, latency_ms = fetch(
                probe.url(self.base_url),
                self.token if probe.needs_token else None,
                self.timeout,
            )
        except RuntimeError as exc:
            record.update({
                "status": 0, "code": None, "result": "error", "note": str(exc),
                "latency_ms": None, "shape_sha256": None, "shape": None,
            })
            self.probes.append(record)
            return None

        code = body.get("code") if isinstance(body, dict) else None
        # An envelope carries `data`; `/healthz` and `/readyz` do not, so their
        # whole body is the shape.
        data = body.get("data", body) if isinstance(body, dict) else body
        shape = shape_of(data)
        record.update({
            "status": status,
            "code": code,
            "result": classify(status, body),
            "latency_ms": latency_ms,
            "shape_sha256": shape_digest(shape),
            "shape": shape,
            "note": None,
        })
        self.probes.append(record)
        return body

    def skip(self, name: str, reason: str) -> None:
        self.skipped.append({"name": name, "reason": reason})


def compare(report: Dict[str, Any], previous: Dict[str, Any]) -> List[str]:
    drift: List[str] = []
    old = {entry["name"]: entry for entry in previous.get("probes", [])}
    for entry in report["probes"]:
        before = old.get(entry["name"])
        if before is None:
            drift.append(f"{entry['name']}: new probe")
            continue
        for field_name in ("status", "code", "shape_sha256"):
            if before.get(field_name) != entry.get(field_name):
                drift.append(
                    f"{entry['name']}: {field_name} {before.get(field_name)} -> {entry.get(field_name)}"
                )
        if before.get("latency_ms") and entry.get("latency_ms"):
            ratio = entry["latency_ms"] / max(before["latency_ms"], 1)
            if ratio >= 2:
                drift.append(
                    f"{entry['name']}: latency {before['latency_ms']}ms -> "
                    f"{entry['latency_ms']}ms ({ratio:.1f}x)"
                )
    return drift


def main(argv: List[str]) -> int:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("--base-url", default=DEFAULT_BASE_URL)
    parser.add_argument("--token", required=True,
                        help="bearer token; never written to the report")
    parser.add_argument("--timeout", type=float, default=DEFAULT_TIMEOUT)
    parser.add_argument("--query", default="都市", help="search term used to resolve ids")
    parser.add_argument("--video-id", help="probe /api/v1/videos/{id}?mode=stream")
    parser.add_argument("--manga-id", help="probe /api/v1/manga/{id}")
    parser.add_argument("--comment-id", help="probe /api/v1/comments/{id}/replies")
    parser.add_argument("--group-id", help="required with --comment-id")
    parser.add_argument("--out", help="write the report here")
    parser.add_argument("--compare", help="compare against a previous report")
    args = parser.parse_args(argv)

    runner = Runner(args.base_url, args.token, args.timeout)

    # Health first: an empty pool explains every later failure.
    runner.run(Probe("healthz", "/healthz", "/healthz", needs_token=False))
    ready_body = runner.run(Probe("readyz", "/readyz", "/readyz", needs_token=False))
    pool_devices = ready_body.get("devices") if isinstance(ready_body, dict) else None

    search_body = runner.run(
        Probe("search", "/api/v1/search", "/api/v1/search", {"query": args.query})
    )
    book_id = find_id(search_body, "book_id")
    if book_id:
        runner.run(Probe("book", "/api/v1/books/{book_id}",
                         f"/api/v1/books/{book_id}", resolved={"book_id": book_id}))
        directory_body = runner.run(
            Probe("directory", "/api/v1/books/{book_id}/directory",
                  f"/api/v1/books/{book_id}/directory", resolved={"book_id": book_id})
        )
        item_id = find_id(directory_body, "item_id")
        if item_id:
            runner.run(Probe("chapter", "/api/v1/chapters/{item_id}",
                             f"/api/v1/chapters/{item_id}", resolved={"item_id": item_id}))
        else:
            runner.skip("chapter", "no item_id in the directory response")
    else:
        runner.skip("book/directory/chapter", "no book_id in the search response")

    runner.run(Probe("homepage", "/api/v1/recommend/homepage",
                     "/api/v1/recommend/homepage"))

    if args.video_id:
        runner.run(Probe("video_stream", "/api/v1/videos/{video_id}",
                         f"/api/v1/videos/{args.video_id}", {"mode": "stream"},
                         resolved={"video_id": args.video_id}))
    else:
        runner.skip("video_stream", "pass --video-id")

    if args.manga_id:
        runner.run(Probe("manga", "/api/v1/manga/{manga_id}",
                         f"/api/v1/manga/{args.manga_id}", resolved={"manga_id": args.manga_id}))
    else:
        runner.skip("manga", "pass --manga-id")

    if args.comment_id and args.group_id:
        runner.run(Probe("comment_replies", "/api/v1/comments/{comment_id}/replies",
                         f"/api/v1/comments/{args.comment_id}/replies",
                         {"group_id": args.group_id, "book_id": args.group_id},
                         resolved={"comment_id": args.comment_id, "group_id": args.group_id}))
    else:
        runner.skip("comment_replies", "pass --comment-id and --group-id")

    report = {
        "probed_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "base_url": runner.base_url,
        "pool_devices": pool_devices,
        "probes": runner.probes,
        "skipped": runner.skipped,
    }

    for entry in report["probes"]:
        print(f"{entry['result']:<17} {entry['name']:<16} status={entry['status']} "
              f"code={entry['code']} {entry['latency_ms']}ms")
    for entry in report["skipped"]:
        print(f"{'skipped':<17} {entry['name']:<16} {entry['reason']}")
    if pool_devices is not None:
        print(f"pool devices: {pool_devices}")

    if args.out:
        with open(args.out, "w", encoding="utf-8") as handle:
            json.dump(report, handle, ensure_ascii=False, indent=2, sort_keys=True)
            handle.write("\n")
        print(f"wrote {args.out}")

    failures = [entry["name"] for entry in report["probes"] if entry["result"] != "ok"]

    drift: List[str] = []
    if args.compare:
        try:
            with open(args.compare, encoding="utf-8") as handle:
                previous = json.load(handle)
        except (OSError, json.JSONDecodeError) as exc:
            print(f"could not read {args.compare}: {exc}")
            return 2
        drift = compare(report, previous)
        if drift:
            print(f"\ndrift against {args.compare}:")
            for line in drift:
                print(f"  {line}")
        else:
            print(f"\nno drift against {args.compare}")

    if failures:
        print(f"\n{len(failures)} probe(s) not ok: {', '.join(failures)}")
    return 1 if (failures or drift) else 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except KeyboardInterrupt:
        sys.exit(2)
