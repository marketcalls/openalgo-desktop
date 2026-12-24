#!/usr/bin/env python3
"""Tests of scripts/ci/check_macos_min.py.

    python3 scripts/ci/test_check_macos_min.py

The check runs on app bundles made here, with otool and lipo answered by the
test, so it runs on any system. The document tests hold the README and the
user guide to the macOS that tauri.conf.json asks for: a trader on an older
one is told before the download, not by a blank window (issue #260).
"""

from __future__ import annotations

import io
import os
import plistlib
import re
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from unittest import mock

sys.dont_write_bytecode = True  # leave no __pycache__ in the checkout
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import check_macos_min as check  # noqa: E402

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..")
# The first macOS that can show the page. The script it starts with has a class
# static block, which the web engine reads from Safari 16.4 on: macOS 13.0 to
# 13.2 stay blank as macOS 12 does.
FIRST_WITH_A_PAGE = "13.3"
# Pages a trader reads to learn whether this Mac can run the app.
SYSTEM_PAGES = (
    "README.md",
    "docs/user/troubleshooting.md",
    "docs/user/updating.md",
    "docs/userguide/03-system-requirements/README.md",
    "docs/userguide/04-installation/README.md",
    "docs/userguide/30-faqs/README.md",
    "src/pages/Faq.tsx",
)


def read(path: str) -> str:
    with open(os.path.join(ROOT, path), encoding="utf-8") as f:
        return f.read()


class TheClaim(unittest.TestCase):
    def test_no_macos_that_shows_a_blank_window_is_claimed(self):
        self.assertGreaterEqual(check.version(check.claim()), check.version(FIRST_WITH_A_PAGE))

    def test_the_pages_a_trader_reads_name_the_claim(self):
        claim = check.version(check.claim())
        for page in SYSTEM_PAGES:
            with self.subTest(page):
                named = re.findall(r"macOS (\d+(?:\.\d+)*)(?: \(\w+\))? or later", read(page))
                self.assertTrue(named, "no 'macOS <version> or later'")
                self.assertEqual({check.version(n) for n in named}, {claim})


class TheApps(unittest.TestCase):
    """An app bundle with the given Info.plist version and slices."""

    def problems(self, declared: str, slices: dict[str, str], wanted: str = "13.0") -> list[str]:
        def tool(cmd, **_kwargs):
            if cmd[0] == "lipo":
                out = " ".join(slices)
            else:
                minos = slices[cmd[cmd.index("-arch") + 1]]
                out = f"Load command 9\n      cmd LC_BUILD_VERSION\n  cmdsize 32\n platform 1\n    minos {minos}\n"
            return subprocess.CompletedProcess(cmd, 0, stdout=out, stderr="")

        with tempfile.TemporaryDirectory() as app:
            os.makedirs(os.path.join(app, "Contents"))
            with open(os.path.join(app, "Contents", "Info.plist"), "wb") as f:
                plistlib.dump({"CFBundleExecutable": "openalgo", "LSMinimumSystemVersion": declared}, f)
            with mock.patch.object(check.subprocess, "run", tool), redirect_stdout(io.StringIO()):
                return check.check(app, wanted)

    def test_an_app_that_asks_for_the_claim_or_less_passes(self):
        self.assertEqual(self.problems("13.0", {"arm64": "13.0"}), [])
        self.assertEqual(self.problems("13.0", {"x86_64": "10.15", "arm64": "11.0"}), [])

    def test_13_and_13_0_are_the_same_version(self):
        self.assertEqual(self.problems("13", {"arm64": "13.0"}, wanted="13"), [])

    def test_an_info_plist_that_lets_an_older_macos_in_is_refused(self):
        self.assertIn("Info.plist says macOS 10.15", self.problems("10.15", {"arm64": "13.0"})[0])

    def test_a_slice_that_needs_a_newer_macos_is_refused_on_either_processor(self):
        for arch in ("x86_64", "arm64"):
            with self.subTest(arch):
                found = self.problems("13.0", {arch: "13.3"})
                self.assertEqual(len(found), 1)
                self.assertIn("needs macOS 13.3, newer than the 13.0", found[0])


if __name__ == "__main__":
    unittest.main()
