"""Tests for live_probe.py.

The probe itself talks to a real upstream, which no test may do. What is tested
here is everything around that: the shape hashing (which must never leak a
value), id resolution, classification, drift comparison, and the whole flow
against a canned local server.
"""

from __future__ import annotations

import io
import json
import threading
import unittest
from contextlib import redirect_stdout
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse

import live_probe

TOKEN = "secret-token-value"

CANNED = {
    "/healthz": {"status": "ok", "devices": 3},
    "/readyz": {"status": "ok", "devices": 3},
    "/api/v1/search": {
        "code": 0,
        "message": "",
        "data": {"books": [{"book_id": "111", "title": "a novel title"}], "total": 1},
    },
    "/api/v1/books/111": {"code": 0, "data": {"book_id": "111", "name": "another title"}},
    "/api/v1/books/111/directory": {
        "code": 0,
        "data": {"chapters": [{"item_id": "222", "title": "chapter one"}]},
    },
    "/api/v1/chapters/222": {"code": 0, "data": {"content": "the body text", "item_id": "222"}},
    "/api/v1/recommend/homepage": {"code": 0, "data": {"items": [], "page": 1}},
    "/api/v1/videos/333": {"code": 0, "data": {"video_url": "https://cdn/x", "key_hex": "ab"}},
    "/api/v1/manga/444": {"code": 0, "data": {"images": [], "next": None}},
    "/api/v1/comments/555/replies": {"code": 0, "data": {"reply_list": [], "total": 0}},
}


class _Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):  # keep the test output clean
        pass

    def do_GET(self):
        path = urlparse(self.path).path
        body = CANNED.get(path)
        if body is None:
            self.send_response(404)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(b'{"code":404,"message":"not found"}')
            return
        payload = json.dumps(body).encode("utf-8")
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


class ShapeTests(unittest.TestCase):
    def test_lists_collapse_to_the_first_element(self):
        self.assertEqual(
            live_probe.shape_of({"items": [{"a": 1}, {"a": 2}, {"a": 3}]}),
            {"items": [{"a": "number"}]},
        )
        self.assertEqual(live_probe.shape_of({"items": []}), {"items": []})

    def test_a_shape_never_contains_a_value(self):
        shape = live_probe.shape_of(
            {"title": "a novel title", "count": 7, "flag": True, "missing": None}
        )
        rendered = json.dumps(shape)
        for value in ("a novel title", "7", "true", "null"):
            self.assertNotIn(value, rendered.replace('"null"', ""))
        self.assertEqual(
            shape,
            {"count": "number", "flag": "bool", "missing": "null", "title": "string"},
        )

    def test_the_digest_changes_when_a_field_is_renamed(self):
        before = live_probe.shape_digest(live_probe.shape_of({"video_url": "x"}))
        after = live_probe.shape_digest(live_probe.shape_of({"videoUrl": "x"}))
        self.assertNotEqual(before, after)

    def test_the_digest_ignores_the_values(self):
        before = live_probe.shape_digest(live_probe.shape_of({"video_url": "x"}))
        after = live_probe.shape_digest(live_probe.shape_of({"video_url": "y"}))
        self.assertEqual(before, after)


class FindIdTests(unittest.TestCase):
    def test_finds_a_nested_id(self):
        body = {"code": 0, "data": {"books": [{"book_id": "111"}]}}
        self.assertEqual(live_probe.find_id(body, "book_id"), "111")

    def test_ignores_an_empty_value(self):
        self.assertIsNone(live_probe.find_id({"data": {"book_id": ""}}, "book_id"))
        self.assertIsNone(live_probe.find_id({"data": {}}, "book_id"))

    def test_accepts_an_integer_id(self):
        self.assertEqual(live_probe.find_id({"item_id": 222}, "item_id"), "222")


class ClassifyTests(unittest.TestCase):
    def test_a_clean_envelope_is_ok(self):
        self.assertEqual(live_probe.classify(200, {"code": 0, "data": {}}), "ok")
        self.assertEqual(live_probe.classify(200, {"code": 200, "data": {}}), "ok")

    def test_a_business_error_is_an_upstream_refusal(self):
        self.assertEqual(
            live_probe.classify(200, {"code": 101114, "data": {}}), "upstream_refused"
        )

    def test_a_health_probe_without_an_envelope_is_ok(self):
        # `/healthz` and `/readyz` answer `{"status":"ok","devices":N}` with no
        # `code` field. Treating that as a missing code made the probe report
        # its own health checks as failures.
        self.assertEqual(live_probe.classify(200, {"status": "ok", "devices": 3}), "ok")

    def test_auth_and_rate_limits_are_refusals(self):
        for status in (401, 403, 429):
            self.assertEqual(live_probe.classify(status, None), "upstream_refused")

    def test_server_errors_and_a_non_json_body_are_errors(self):
        self.assertEqual(live_probe.classify(500, {"code": 0}), "error")
        self.assertEqual(live_probe.classify(200, None), "error")


class CompareTests(unittest.TestCase):
    def _entry(self, **overrides):
        entry = {
            "name": "search", "status": 200, "code": 0,
            "shape_sha256": "aaa", "latency_ms": 100,
        }
        entry.update(overrides)
        return entry

    def test_no_drift_when_nothing_changed(self):
        report = {"probes": [self._entry()]}
        self.assertEqual(live_probe.compare(report, report), [])

    def test_reports_status_code_and_shape_changes(self):
        previous = {"probes": [self._entry()]}
        current = {"probes": [self._entry(status=403, code=101114, shape_sha256="bbb")]}
        drift = live_probe.compare(current, previous)
        self.assertEqual(len(drift), 3)
        self.assertTrue(any("status 200 -> 403" in line for line in drift))
        self.assertTrue(any("shape_sha256 aaa -> bbb" in line for line in drift))

    def test_reports_a_doubled_latency_but_not_a_small_change(self):
        previous = {"probes": [self._entry(latency_ms=100)]}
        self.assertEqual(live_probe.compare({"probes": [self._entry(latency_ms=150)]}, previous), [])
        drift = live_probe.compare({"probes": [self._entry(latency_ms=250)]}, previous)
        self.assertTrue(any("2.5x" in line for line in drift))

    def test_a_new_probe_is_reported(self):
        previous = {"probes": []}
        drift = live_probe.compare({"probes": [self._entry()]}, previous)
        self.assertEqual(drift, ["search: new probe"])


class EndToEndTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.server = ThreadingHTTPServer(("127.0.0.1", 0), _Handler)
        cls.thread = threading.Thread(target=cls.server.serve_forever, daemon=True)
        cls.thread.start()
        cls.base_url = f"http://127.0.0.1:{cls.server.server_address[1]}"

    @classmethod
    def tearDownClass(cls):
        cls.server.shutdown()
        cls.server.server_close()

    def _run(self, *extra):
        buffer = io.StringIO()
        with redirect_stdout(buffer):
            code = live_probe.main([
                "--base-url", self.base_url, "--token", TOKEN,
                "--query", "都市", "--video-id", "333", "--manga-id", "444",
                "--comment-id", "555", "--group-id", "111", *extra,
            ])
        return code, buffer.getvalue()

    def test_every_probe_answers_and_ids_resolve(self):
        code, output = self._run()
        self.assertEqual(code, 0, output)
        self.assertIn("pool devices: 3", output)
        names = {line.split()[1] for line in output.splitlines() if line.startswith("ok")}
        self.assertEqual(
            names,
            {"healthz", "readyz", "search", "book", "directory", "chapter",
             "homepage", "video_stream", "manga", "comment_replies"},
        )

    def test_the_report_carries_no_token_and_no_body_value(self):
        import tempfile
        from pathlib import Path

        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory) / "probe.json"
            code, _ = self._run("--out", str(out))
            self.assertEqual(code, 0)
            report = json.loads(out.read_text(encoding="utf-8"))

        rendered = json.dumps(report, ensure_ascii=False)
        self.assertNotIn(TOKEN, rendered)
        for leaked in ("a novel title", "another title", "chapter one", "the body text",
                       "https://cdn/x"):
            self.assertNotIn(leaked, rendered)

    def test_resolved_ids_are_recorded(self):
        import tempfile
        from pathlib import Path

        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory) / "probe.json"
            self._run("--out", str(out))
            report = json.loads(out.read_text(encoding="utf-8"))

        resolved = {entry["name"]: entry["resolved"] for entry in report["probes"]}
        self.assertEqual(resolved["book"], {"book_id": "111"})
        self.assertEqual(resolved["chapter"], {"item_id": "222"})
        self.assertEqual(resolved["video_stream"], {"video_id": "333"})

    def test_comparing_against_a_mutated_baseline_reports_drift(self):
        import tempfile
        from pathlib import Path

        with tempfile.TemporaryDirectory() as directory:
            baseline = Path(directory) / "baseline.json"
            self._run("--out", str(baseline))
            report = json.loads(baseline.read_text(encoding="utf-8"))
            for entry in report["probes"]:
                if entry["name"] == "search":
                    entry["shape_sha256"] = "0" * 64
            baseline.write_text(json.dumps(report), encoding="utf-8")

            code, output = self._run("--compare", str(baseline))
        self.assertEqual(code, 1)
        self.assertIn("search: shape_sha256", output)


if __name__ == "__main__":
    unittest.main()
