"""The comparison of a published site with its package, against a local server."""
from __future__ import annotations

import contextlib
import functools
import http.server
import io
import sys
import tempfile
import threading
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import pages_live_check  # noqa: E402


class QuietHandler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *_args):
        pass


class LiveCheckTests(unittest.TestCase):
    def setUp(self):
        self.site, self.live = (Path(self.enterContext(tempfile.TemporaryDirectory())) for _ in range(2))
        for root in (self.site, self.live):
            for name, text in (("index.html", "home"), ("docs/a b.html", "page")):
                (root / name).parent.mkdir(exist_ok=True)
                (root / name).write_text(text)
        (self.site / "CNAME").write_text("example.invalid")
        (self.site / ".nojekyll").write_text("")
        server = self.enterContext(http.server.ThreadingHTTPServer(
            ("127.0.0.1", 0), functools.partial(QuietHandler, directory=str(self.live))))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.shutdown)
        self.address = f"http://127.0.0.1:{server.server_port}/"

    def check(self, address=None):
        with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(out):
            return pages_live_check.main([str(self.site), address or self.address]), out.getvalue()

    def test_equal_files_pass_and_host_files_are_not_compared(self):
        self.assertEqual(self.check(), (0, "2 of 2 files are live as packed\n"))

    def test_an_old_a_missing_and_an_unreachable_page_fail_by_name(self):
        (self.live / "index.html").write_text("previous version")
        code, out = self.check()
        self.assertEqual(code, 1)
        self.assertIn("differs or is missing: index.html", out)
        (self.live / "docs/a b.html").unlink()
        self.assertIn("differs or is missing: docs/a b.html", self.check()[1])
        self.assertEqual(self.check("http://127.0.0.1:1")[0], 1)

    def test_a_reply_cut_off_halfway_counts_as_different(self):
        with mock.patch.object(QuietHandler, "copyfile", lambda _self, _source, out: out.write(b"h")):
            code, out = self.check()
        self.assertEqual(code, 1)
        self.assertIn("0 of 2 files are live", out)

    def test_the_last_pause_ends_at_the_deadline(self):
        (self.live / "index.html").write_text("previous version")
        with (contextlib.redirect_stdout(io.StringIO()), mock.patch("pages_live_check.time.sleep") as sleep,
              mock.patch("pages_live_check.time.monotonic", side_effect=[0, 0, 0, 20])):
            self.assertEqual(pages_live_check.main([str(self.site), self.address, "--wait", "1"]), 1)
        sleep.assert_called_once_with(1)

    def test_an_empty_site_is_never_a_pass(self):
        (self.site / "index.html").unlink()
        (self.site / "docs/a b.html").unlink()
        self.assertEqual(self.check()[0], 2)


if __name__ == "__main__":
    unittest.main()
