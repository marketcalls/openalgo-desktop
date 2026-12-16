#!/usr/bin/env python3
"""The CI runner retry workflow holds a write token, so it stays inert.

    python3 scripts/ci/test_ci_runner_retry.py

workflow_run runs from the default branch with a token that can re-run
workflows (.github/workflows/ci-runner-retry.yml, copied from OpenAlgo web
#2742). These tests keep it from running code from the triggering branch,
from putting event text into a shell line and from gaining permissions, and
keep the guards that make a re-run safe: only jobs that never started for
want of a runner, never when a newer CI run exists, and at most up to the
third attempt. The apt step's one retry after a failed install is checked
too (.github/actions/apt-cached).

Read as text, so no YAML library is needed.
"""

from __future__ import annotations

import os
import re
import sys
import unittest

sys.dont_write_bytecode = True  # leave no __pycache__ in the checkout

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..")
RETRY = os.path.join(ROOT, ".github", "workflows", "ci-runner-retry.yml")
CI = os.path.join(ROOT, ".github", "workflows", "ci.yml")
APT = os.path.join(ROOT, ".github", "actions", "apt-cached", "action.yml")


def read(path: str) -> str:
    with open(path, encoding="utf-8") as f:
        return f.read()


def code(text: str) -> str:
    """The workflow without its comment lines."""
    return "\n".join(line for line in text.splitlines() if not line.lstrip().startswith("#"))


def script(text: str) -> str:
    """The one step's `run: |` block."""
    return text.split("        run: |\n", 1)[1]


class RunnerRetry(unittest.TestCase):
    def setUp(self):
        self.text = code(read(RETRY))

    def test_it_runs_only_when_a_ci_run_failed_before_its_third_attempt(self):
        ci_name = re.search(r"^name: (.+)$", read(CI), re.M).group(1)
        self.assertEqual(ci_name, "CI")
        self.assertIn("on:\n  workflow_run:\n    workflows: [CI]\n    types: [completed]\n", self.text)
        self.assertIn(
            "if: github.event.workflow_run.conclusion == 'failure' && github.event.workflow_run.run_attempt < 3",
            self.text,
        )

    def test_its_token_can_only_rerun_workflows_and_read_checks(self):
        self.assertRegex(self.text, r"\npermissions: \{\}\n")
        self.assertIn("    permissions:\n      actions: write\n      checks: read\n    env:\n", self.text)
        self.assertEqual(len(re.findall(r"permissions:", self.text)), 2)

    def test_it_checks_out_and_runs_nothing_from_the_triggering_branch(self):
        self.assertNotRegex(self.text, r"\buses:")
        self.assertEqual(self.text.count("      - name:"), 1)

    def test_event_values_reach_the_shell_only_as_numeric_ids_through_env(self):
        env = self.text.split("    env:\n", 1)[1].split("    steps:\n", 1)[0]
        self.assertEqual(
            [line.strip() for line in env.strip().splitlines()],
            [
                "GH_TOKEN: ${{ github.token }}",
                "RUN_ID: ${{ github.event.workflow_run.id }}",
                "ATTEMPT: ${{ github.event.workflow_run.run_attempt }}",
                "WORKFLOW_ID: ${{ github.event.workflow_run.workflow_id }}",
            ],
        )
        self.assertNotIn("${{", script(self.text))

    def test_only_jobs_that_never_started_for_want_of_a_runner_are_rerun(self):
        run = script(self.text)
        self.assertIn('if [ "$steps" -ne 0 ]; then', run)
        self.assertIn('select(contains("was not acquired by Runner"))', run)
        self.assertIn("rerun-failed-jobs", run)
        # Every refusal ends the script before the re-run.
        self.assertLess(run.index('if [ "$newer" != 0 ]'), run.index("rerun-failed-jobs"))

    def test_the_ci_gate_job_does_not_block_the_rerun(self):
        # ci.yml's gate job runs always() and fails when a job it needs was
        # not acquired. It has steps, so counting it would stop every re-run.
        ci = read(CI)
        gates = re.findall(r"^  ([\w-]+):\n    name: ([\w-]+)\n    if: always\(\)\n", ci, re.M)
        self.assertEqual(gates, [("ci-ok", "ci-ok")], "one always() gate job, named as the retry expects")
        self.assertEqual(len(re.findall(r"^    if: always\(\)", ci, re.M)), 1)
        run = script(self.text)
        self.assertIn('select(.name != "ci-ok")', run)
        self.assertLess(run.index('select(.name != "ci-ok")'), run.index('"\\(.id) \\((.steps // []) | length)"'))

    def test_a_newer_run_of_the_same_branch_blocks_the_rerun(self):
        # ci.yml cancels superseded PR runs: a re-run would cancel the newer one.
        self.assertRegex(read(CI), r"cancel-in-progress: \$\{\{ github.event_name == 'pull_request' \}\}")
        run = script(self.text)
        for same in (".event == $this.event", ".head_branch == $this.head_branch", ".head_repository.full_name"):
            self.assertIn(same, run)


class AptRetry(unittest.TestCase):
    def test_a_failed_install_reads_the_lists_again_and_installs_once_more(self):
        text = read(APT)
        retry = text.split("if ! apt_step sudo apt-get install", 1)[1].split("\n          fi\n", 1)[0]
        self.assertIn("apt_step sudo apt-get update", retry)
        self.assertEqual(retry.count("apt_step sudo apt-get install"), 1, "exactly one retry")


if __name__ == "__main__":
    unittest.main(verbosity=2)
