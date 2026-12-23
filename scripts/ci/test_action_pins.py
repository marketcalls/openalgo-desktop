#!/usr/bin/env python3
"""Every workflow and composite action, read as text:

    python3 scripts/ci/test_action_pins.py

- Each action is pinned to a full commit SHA with its version in a comment,
  so a tag moved to other code (as trivy-action's were in 2026) changes
  nothing here. Dependabot moves the two together. dtolnay/rust-toolchain
  has no version for the form that takes `toolchain:`; its comment names the
  branch the commit is on.
- No checkout leaves its token in the job for later steps to read, except
  the one that pushes with it. The repository is public, so a later
  `git fetch` needs none.
"""

from __future__ import annotations

import glob
import os
import re
import sys
import unittest

sys.dont_write_bytecode = True  # leave no __pycache__ in the checkout

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..")
USES = re.compile(r"^\s*(?:- )?uses:\s*(\S+)[ \t]*(.*)$", re.M)
PINNED = re.compile(r"^[\w.-]+/[\w./-]+@[0-9a-f]{40}$")
NO_VERSIONS = {"dtolnay/rust-toolchain": "# master"}
# The checkouts whose token a later step pushes with.
PUSHES = {"download-stats.yml"}


def files() -> dict[str, str]:
    found = {}
    for pattern in ("workflows/*.yml", "workflows/*.yaml", "actions/*/action.yml", "actions/*/action.yaml"):
        for path in glob.glob(os.path.join(ROOT, ".github", pattern)):
            with open(path, encoding="utf-8") as f:
                found[os.path.relpath(path, os.path.join(ROOT, ".github"))] = f.read()
    return found


def unpinned(text: str) -> list[str]:
    bad = []
    for action, comment in USES.findall(text):
        if action.startswith("./"):
            continue
        name = action.split("@", 1)[0]
        said = comment.strip()
        version = said == NO_VERSIONS[name] if name in NO_VERSIONS else re.fullmatch(r"# v\d+\.\d+\.\d+", said)
        if not PINNED.match(action) or not version:
            bad.append(f"{action} {said}".strip())
    return bad


def checkouts(text: str) -> list[str]:
    """Each checkout step, from its `uses:` line to the next step or job."""
    steps = re.split(r"\n(?= *- (?:name|uses|if|id|run|env|shell|with|continue-on-error|timeout-minutes):)", text)
    return [s for s in steps if re.search(r"^\s*(?:- )?uses:\s*actions/checkout@", s, re.M)]


class ActionPins(unittest.TestCase):
    def test_every_action_is_a_commit_with_its_version(self):
        for name, text in files().items():
            self.assertEqual(unpinned(text), [], name)

    def test_one_version_of_an_action_everywhere(self):
        pins: dict[str, set[str]] = {}
        for text in files().values():
            for action, _ in USES.findall(text):
                if "@" in action:
                    name, sha = action.split("@", 1)
                    pins.setdefault("/".join(name.split("/")[:2]), set()).add(sha)
        self.assertEqual({n: s for n, s in pins.items() if len(s) > 1}, {})

    def test_no_checkout_leaves_its_token_unless_it_pushes(self):
        seen = 0
        for name, text in files().items():
            pushes = re.search(r"^\s*[^#\n]*\bgit push\b", text, re.M) is not None
            self.assertEqual(pushes, os.path.basename(name) in PUSHES, name)
            for step in checkouts(text):
                seen += 1
                if not pushes:
                    self.assertRegex(step, r"\n +persist-credentials: false(\n|$)", f"{name}: {step}")
        total = sum(len(re.findall(r"^\s*(?:- )?uses:\s*actions/checkout@", t, re.M)) for t in files().values())
        self.assertEqual(seen, total)

    def test_the_rules_find_what_breaks_them(self):
        sha = "0" * 40
        for bad in (
            "actions/checkout@v7",
            "actions/checkout@v7 # v7.0.1",
            f"actions/checkout@{sha}",
            f"actions/checkout@{sha} # v7",
            f"actions/checkout@{sha[:7]} # v7.0.1",
            "docker://alpine:3 # v3.0.0",
            "marketcalls/other/.github/workflows/x.yml@master # v1.0.0",
        ):
            self.assertEqual(len(unpinned(f"      - uses: {bad}\n")), 1, bad)
        self.assertEqual(unpinned(f"      - uses: a/b/c@{sha} # v1.2.3\n        uses: ./.github/actions/x\n"), [])


if __name__ == "__main__":
    unittest.main(verbosity=2)
