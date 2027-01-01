#!/usr/bin/env python3
"""No package runs code of its own while it is installed:

    python3 scripts/ci/test_npm_scripts.py

- Every `npm ci` or `npm install` in a workflow, a composite action or the
  Dockerfile carries `--ignore-scripts`, and the two .npmrc files say the
  same for an install by hand. An install script is how a package taken over
  by someone else runs on the machine that builds the release.
- No script in package.json has a `pre` or `post` script beside it: npm
  leaves those out as well, without a word.
"""

from __future__ import annotations

import glob
import json
import os
import re
import sys
import unittest

sys.dont_write_bytecode = True  # leave no __pycache__ in the checkout

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..")
PROJECTS = (".", "tools/react-doctor")
INSTALL = re.compile(
    r"\bnpm\s+(?:-\S+\s+(?:[\w./]+\s+)?)*(?:ci|clean-install|install-clean|i|in|ins|inst|install|add)\b[^\n;&|]*"
)


def read(path: str) -> str:
    with open(os.path.join(ROOT, path), encoding="utf-8") as f:
        return f.read()


def files() -> list[str]:
    found = ["Dockerfile"]
    for pattern in ("workflows/*.yml", "workflows/*.yaml", "actions/*/action.yml", "actions/*/action.yaml"):
        found += glob.glob(os.path.join(".github", pattern), root_dir=ROOT)
    return sorted(found)


def installs(text: str) -> list[str]:
    """Each npm install a step runs; comments and step names are not run."""
    said = re.sub(r"\\\n\s*", " ", text)
    lines = [re.sub(r"(^|\s)#.*$", "", line) for line in said.splitlines()]
    ran = [line for line in lines if not re.match(r"\s*(?:- )?name:", line)]
    return [m.group(0).strip() for line in ran for m in INSTALL.finditer(line)]


def runs_scripts(install: str) -> bool:
    return not re.search(r"(?:^|\s)--ignore-scripts(?:=true)?(?:\s|$)", install)


def beside(scripts: dict[str, str]) -> list[str]:
    return sorted(s for s in scripts for p in ("pre", "post") if s.startswith(p) and s[len(p) :] in scripts)


class NpmScripts(unittest.TestCase):
    def test_no_install_runs_a_package_s_script(self):
        seen = 0
        for name in files():
            found = installs(read(name))
            seen += len(found)
            self.assertEqual([i for i in found if runs_scripts(i)], [], name)
        self.assertGreater(seen, 10, "the installs were not found")

    def test_an_install_by_hand_runs_none_either(self):
        for project in PROJECTS:
            self.assertRegex(read(f"{project}/.npmrc"), r"(?m)^ignore-scripts=true$", project)

    def test_no_script_has_a_step_npm_leaves_out(self):
        for project in PROJECTS:
            self.assertEqual(beside(json.loads(read(f"{project}/package.json")).get("scripts", {})), [], project)

    def test_the_rules_find_what_breaks_them(self):
        for bad in (
            "      - run: npm ci\n",
            "      - run: npm ci --no-audit\n",
            "      - run: npm --prefix web ci\n",
            "      - run: npm ci --ignore-scripts=false\n",
            "      - run: npm install -g something\n",
            "          npm ci --ignore-scripts && npm i other\n",
            "RUN npm ci --no-audit \\\n    --no-fund\n",
        ):
            self.assertEqual(len([i for i in installs(bad) if runs_scripts(i)]), 1, bad)
        for good in (
            "      - run: npm ci --ignore-scripts\n",
            "      - run: npm ci --prefix tools/react-doctor --ignore-scripts\n",
            "RUN npm ci \\\n    --ignore-scripts\n",
            "      # npm ci runs later\n",
            "      - name: npm ci\n",
            "      - run: npm run build\n",
        ):
            self.assertEqual([i for i in installs(good) if runs_scripts(i)], [], good)
        self.assertEqual(beside({"build": "", "prebuild": "", "preview": "", "postinstall": ""}), ["prebuild"])


if __name__ == "__main__":
    unittest.main(verbosity=2)
