#!/usr/bin/env python3
"""Tests of the release workflow's wiring, read from the workflow files.

    python3 scripts/ci/test_release_workflow.py

- CI's E2E test build stays out of a release: the release build's binary
  is checked (scripts/ci/check_no_e2e_build.py --tauri-hook) inside the
  tauri-action build, as Tauri's beforeBundleCommand
  (src-tauri/release-checks.conf.json): after compiling and before
  bundling, so the binary checked is the one bundled, and a refused one
  stops the build before anything is bundled or uploaded. Right after
  tauri-action, a backstop compares the bundled binary with the digest the
  check recorded.
- The advisory scans: the release gate, the daily security.yml run and
  scripts/release/preflight.sh all run scripts/ci/advisory_scan.sh, which
  accepts exactly the advisories .github/deny.toml ignores.
- A tag push ships CI's tested bundles: CI's tauri-build makes them the way
  the release build did (the update bundles, unsigned; the check before
  bundling and its backstop), and release.yml's ci-bundles job signs and
  attaches them without building; the rebuild runs only by hand; the update
  key reaches only the steps that sign.
- With an Apple certificate, macos-sign.yml signs CI's macOS app and starts
  it before ci-bundles attaches it; without one, or with half of what it
  needs, nothing pretends to be signed; Apple's secrets reach only the
  steps that sign, and no other workflow.
- A release already published is never changed: create-release refuses its
  tag, so a run by hand of it replaces no file and removes no latest.json.
- The release header and docs say which shipped files CI never starts, and
  install-smoke.yml keeps that true.
- Every Windows setup a release ships goes through the same install smoke
  steps: the matrix picks only the runner, the bundle and the processor
  the check expects, and no step is skipped or allowed to fail.
- The server's image: a draft gives it the version's tag alone; `latest` and
  X.Y, which a server may follow, move when the release is published.
- Windows ARM64: CI's build makes the NSIS setup alone and saves no cache,
  and rust-test's copy on windows-11-arm runs rust-test's cargo steps word
  for word, the doc tests aside.

Read as text, so no YAML library is needed.
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import sys
import tempfile
import textwrap
import unittest

sys.dont_write_bytecode = True  # leave no __pycache__ in the checkout

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..")
RELEASE = os.path.join(ROOT, ".github", "workflows", "release.yml")
CI = os.path.join(ROOT, ".github", "workflows", "ci.yml")
SECURITY = os.path.join(ROOT, ".github", "workflows", "security.yml")
MACOS_SIGN = os.path.join(ROOT, ".github", "workflows", "macos-sign.yml")
SMOKE = os.path.join(ROOT, ".github", "workflows", "install-smoke.yml")
IMAGE_LATEST = os.path.join(ROOT, ".github", "workflows", "server-image-latest.yml")
RELEASE_DOC = os.path.join(ROOT, "docs", "release", "release-workflow.md")
PREFLIGHT = os.path.join(ROOT, "scripts", "release", "preflight.sh")
SCAN = os.path.join(ROOT, "scripts", "ci", "advisory_scan.sh")
DENY = os.path.join(ROOT, ".github", "deny.toml")
CHECKS = os.path.join(ROOT, "src-tauri", "release-checks.conf.json")
HOOK = "python scripts/ci/check_no_e2e_build.py --tauri-hook"


def read(path: str) -> str:
    with open(path, encoding="utf-8") as f:
        return f.read()


def job_text(text: str, job: str) -> str:
    """The whole of `job`, its header included."""
    start = text.index(f"\n  {job}:\n")
    end = re.search(r"\n  [a-z][a-z0-9_-]*:\n", text[start + 1 :])
    return text[start : start + 1 + end.start()] if end else text[start:]


def job_steps(text: str, job: str) -> list[str]:
    """The steps of `job`, each as its text, in order."""
    body = job_text(text, job)
    steps = body[body.index("\n    steps:\n") :]
    return re.split(r"\n      - ", steps)[1:]


def job_if(text: str, job: str) -> str:
    m = re.search(r"\n    if: (.+)", job_text(text, job))
    return m.group(1).strip() if m else ""


def script(step: str) -> str:
    """The `run: |` block of a step, unindented as YAML does (an inline
    Python program in it keeps its own indentation)."""
    return textwrap.dedent(step[step.index("run: |\n") + len("run: |\n") :])


def index(steps: list[str], pred) -> int:
    return next((i for i, s in enumerate(steps) if pred(s)), -1)


def run_line(step: str) -> str:
    """A one-line `run:` command of a step."""
    m = re.search(r"\n\s+run: (.+)", step)
    return m.group(1).strip() if m else ""


def run_command(step: str) -> str:
    """A step's `run:` as one line: a one-line command, or a `>-` block
    folded as YAML folds it; "" for a step without one or with a `|`
    script."""
    text = "\n" + step
    m = re.search(r"\n( +)run: (.*)", text)
    if not m:
        return ""
    indent, first = m.group(1), m.group(2).strip()
    if first != ">-":
        return "" if first.startswith("|") else first
    folded = []
    for line in text[m.end() :].split("\n")[1:]:
        if not line.startswith(indent + "  "):
            break
        folded.append(line.strip())
    return " ".join(folded)


def step_named(steps: list[str], name: str) -> str:
    """The one step whose `name:` is `name`."""
    found = [s for s in steps if re.match(rf"name: {re.escape(name)}\n", s)]
    if len(found) != 1:
        raise AssertionError(f"{len(found)} steps named {name!r}")
    return found[0]


def uploads(step: str) -> bool:
    return "tauri-apps/tauri-action@" in step or "gh release upload" in step or "upload_url" in step


class ReleaseBuild(unittest.TestCase):
    def setUp(self):
        with open(RELEASE, encoding="utf-8") as f:
            self.steps = job_steps(f.read(), "build")
        self.action = index(self.steps, lambda s: "tauri-apps/tauri-action@" in s)

    def test_the_only_upload_is_tauri_action_and_it_runs_the_check_before_bundling(self):
        self.assertGreaterEqual(self.action, 0)
        self.assertEqual(index(self.steps, uploads), self.action)
        args = re.search(r"\n\s+args: (.*)", self.steps[self.action]).group(1)
        self.assertIn("--config src-tauri/release-checks.conf.json", args)
        with open(CHECKS, encoding="utf-8") as f:
            self.assertEqual(json.load(f), {"build": {"beforeBundleCommand": HOOK}})

    def test_python_is_there_for_the_check(self):
        python = index(self.steps, lambda s: "actions/setup-python@" in s)
        self.assertGreaterEqual(python, 0)
        self.assertLess(python, self.action)

    def test_the_macos_rebuild_asks_for_the_app_so_its_update_bundle_is_made(self):
        # tauri-bundler 2.12 archives the .app into the .app.tar.gz only
        # when `app` is among the requested bundles.
        text = read(RELEASE)
        for name in ("macos-aarch64", "macos-x86_64"):
            entry = text[text.index(f"\n          - name: {name}\n") :]
            bundles = re.search(r"\n            bundles: (.+)", entry).group(1)
            self.assertIn("app", bundles.split(","), name)

    def test_the_backstop_runs_right_after_the_upload_on_every_target(self):
        backstop = self.steps[self.action + 1]
        self.assertIn("scripts/ci/check_no_e2e_build.py --same-as-checked", backstop)
        self.assertIn('"src-tauri/target/${TARGET}/release/openalgo-desktop${EXE}"', backstop)
        self.assertNotIn("\n        if:", backstop)

    GUARD = "This tag ships this platform"

    def guard(self, name: str) -> tuple[int, str]:
        """Run the guard step for matrix entry `name` against this
        checkout's release_bundles.py, as the tagged commit's."""
        step = step_named(self.steps, self.GUARD)
        with tempfile.TemporaryDirectory() as tmp:
            os.symlink(sys.executable, os.path.join(tmp, "python"))
            env = dict(os.environ, PATH=f"{tmp}{os.pathsep}{os.environ['PATH']}", NAME=name, TAG="v1.2.3", PYTHONDONTWRITEBYTECODE="1")
            r = subprocess.run(["bash", "-c", script(step)], env=env, cwd=ROOT, capture_output=True, text=True)
        return r.returncode, r.stdout + r.stderr

    def test_a_platform_the_tagged_commit_does_not_ship_stops_before_compiling(self):
        # The rebuild's matrix is master's; the build is of the tagged
        # commit, which may predate a platform (Windows ARM64 before 1.0.12).
        step = step_named(self.steps, self.GUARD)
        at = self.steps.index(step)
        self.assertLess(index(self.steps, lambda s: "actions/setup-python@" in s), at)
        self.assertLess(at, self.action)
        self.assertNotIn("\n        if:", step)
        self.assertNotIn("continue-on-error", step)
        self.assertIn("shell: bash", step)
        sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
        import release_bundles

        for platform in release_bundles.PLATFORMS:
            self.assertEqual(self.guard(platform.name), (0, f"v1.2.3 ships {platform.name}.\n"))
        code, log = self.guard("windows-riscv64")
        self.assertEqual(code, 1, log)
        self.assertIn("::error title=Release::v1.2.3 predates the windows-riscv64 build", log)


class CiBuildsWhatShips(unittest.TestCase):
    """CI's tauri-build makes the files a release ships, so it builds them as
    the release build did, with the same checks."""

    def setUp(self):
        self.text = read(CI)
        self.steps = job_steps(self.text, "tauri-build")
        self.action = index(self.steps, lambda s: "tauri-apps/tauri-action@" in s)

    def test_the_update_bundles_are_built_unsigned_with_the_check_before_bundling(self):
        args = re.search(r"\n\s+args: (.*)", self.steps[self.action]).group(1)
        for flag in (
            "--no-sign",
            "--config src-tauri/updater-artifacts.conf.json",
            "--config src-tauri/release-checks.conf.json",
        ):
            self.assertIn(flag, args)
        with open(os.path.join(ROOT, "src-tauri", "updater-artifacts.conf.json"), encoding="utf-8") as f:
            self.assertEqual(json.load(f), {"bundle": {"createUpdaterArtifacts": True}})
        self.assertGreaterEqual(index(self.steps, lambda s: "actions/setup-python@" in s), 0)
        self.assertLess(index(self.steps, lambda s: "actions/setup-python@" in s), self.action)

    def test_the_backstop_runs_right_after_the_build_on_every_target(self):
        backstop = self.steps[self.action + 1]
        self.assertIn("scripts/ci/check_no_e2e_build.py --same-as-checked", backstop)
        self.assertIn('"src-tauri/target/${TARGET}/release/openalgo-desktop${EXE}"', backstop)
        self.assertNotIn("\n        if:", backstop)

    def test_the_steps_a_release_requires_are_there_and_unconditional(self):
        sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
        import release_bundles

        for name in release_bundles.TAURI_BUILD_STEPS:
            step = step_named(self.steps, name)
            self.assertNotIn("\n        if:", step, name)
            self.assertNotIn("continue-on-error", step, name)

    def test_the_macos_update_bundle_is_uploaded(self):
        upload = step_named(self.steps, "Upload bundles")
        self.assertIn("src-tauri/target/${{ matrix.target }}/release/bundle/macos/*.app.tar.gz", upload)

    def test_ci_never_holds_the_update_key(self):
        self.assertNotIn("TAURI_SIGNING_PRIVATE_KEY", self.text)

    def test_windows_arm64_builds_the_nsis_setup_alone_and_saves_no_cache(self):
        # A release ships no MSI, and the runner image has no WiX; the
        # other targets build what tauri.conf.json asks for, as before.
        build = job_text(self.text, "tauri-build")
        entry = build[build.index("\n          - name: windows-aarch64\n") + 1 :]
        entry = entry[: entry.index("\n          - name: ")]
        self.assertIn("\n            os: windows-11-arm", entry)
        self.assertIn("\n            target: aarch64-pc-windows-msvc", entry)
        self.assertIn("\n            bundles: nsis", entry)
        self.assertEqual(build.count("\n            bundles: "), 1)
        args = re.search(r"\n\s+args: (.*)", self.steps[self.action]).group(1)
        self.assertTrue(args.endswith(" ${{ matrix.bundles && format('--bundles {0}', matrix.bundles) || '' }}"), args)
        self.assertIn("save-if: ${{ github.ref == 'refs/heads/master' && matrix.name != 'windows-aarch64' }}", build)


class RustTestOnWindowsArm(unittest.TestCase):
    """rust-test-windows-arm is rust-test on windows-11-arm, a job of its own
    so tauri-build does not wait for it. Its cargo steps are copies of
    rust-test's and must not drift: each is rust-test's step word for word,
    in rust-test's order, and only the doc tests are left out (they do not
    depend on the processor, and rust-test runs them)."""

    EXCLUDED_ON_ARM = ("cargo test --locked --doc",)

    def setUp(self):
        self.text = read(CI)

    def cargo_steps(self, job: str) -> dict[str, str]:
        """The job's steps that run cargo, by their command, in order."""
        steps = {}
        for step in job_steps(self.text, job):
            command = run_command(step)
            if command.startswith("cargo "):
                steps[command] = step
        return steps

    def test_the_cargo_steps_are_rust_tests_word_for_word(self):
        x64, arm = self.cargo_steps("rust-test"), self.cargo_steps("rust-test-windows-arm")
        for excluded in self.EXCLUDED_ON_ARM:
            self.assertIn(excluded, x64)
        self.assertEqual(list(arm), [c for c in x64 if c not in self.EXCLUDED_ON_ARM])
        for command, step in arm.items():
            self.assertEqual(step, x64[command], command)

    def test_every_part_of_a_systems_tests_runs(self):
        job = job_text(self.text, "rust-test")
        entries = re.findall(r"- \{ os: (\S+), part: (\d+), parts: (\d+) \}", job)
        systems = {os_name for os_name, _, _ in entries}
        self.assertEqual(systems, {"ubuntu-22.04", "ubuntu-22.04-arm", "macos-latest", "windows-latest"})
        for system in systems:
            mine = [(int(part), int(parts)) for os_name, part, parts in entries if os_name == system]
            self.assertEqual(sorted(mine), [(n + 1, len(mine)) for n in range(len(mine))], system)
        arm = job_text(self.text, "rust-test-windows-arm")
        halves = ["- { part: 1, parts: 2 }", "- { part: 2, parts: 2 }"]
        self.assertEqual(re.findall(r"- \{ part: .+\}", arm), halves)
        for one in (job, arm):
            self.assertIn("--partition count:${{ matrix.part }}/${{ matrix.parts }} ", one)
            self.assertIn("\n      fail-fast: false\n", one)

    def test_the_toolchain_and_test_runner_are_rust_tests(self):
        def lines(job, pinned):
            return [line.strip() for line in job_text(self.text, job).splitlines() if pinned in line]

        for pinned in ("dtolnay/rust-toolchain@", "toolchain: ", "taiki-e/install-action@", "tool: "):
            self.assertEqual(lines("rust-test-windows-arm", pinned), lines("rust-test", pinned), pinned)

    def test_ci_ok_needs_it_and_no_build_waits_for_it(self):
        job = job_text(self.text, "rust-test-windows-arm")
        name = "rust-test (windows-11-arm, part ${{ matrix.part }} of ${{ matrix.parts }})"
        self.assertIn(f"\n    name: {name}\n", job)
        self.assertIn("\n    needs: rust-lint\n", job)
        self.assertIn("\n    runs-on: windows-11-arm\n", job)
        self.assertNotIn("Swatinem/rust-cache", job)
        self.assertIn("\n    needs: [rust-lint, rust-test, frontend, frontend-test]\n", job_text(self.text, "tauri-build"))
        self.assertIn("\n      - rust-test-windows-arm\n", job_text(self.text, "ci-ok"))


class ReleaseShipsWhatCiTested(unittest.TestCase):
    def setUp(self):
        self.text = read(RELEASE)

    def mode(self, event, build="", ref="refs/heads/master", tag="v1.2.3", without_server=""):
        """Run the gate's first step as the workflow would."""
        step = step_named(job_steps(self.text, "verify"), "The tag name is a release tag, and what this run does")
        with tempfile.NamedTemporaryFile("r", suffix=".out") as out:
            env = dict(
                os.environ,
                TAG=tag,
                EVENT=event,
                BUILD=build,
                WITHOUT_SERVER=without_server,
                GITHUB_REF=ref,
                GITHUB_OUTPUT=out.name,
            )
            r = subprocess.run(["bash", "-c", script(step)], env=env, capture_output=True, text=True)
            return r.returncode, dict(line.split("=", 1) for line in out.read().split())

    def test_a_tag_push_ships_ci_bundles_and_a_run_by_hand_does_what_it_says(self):
        self.assertEqual(self.mode("push", ref="refs/tags/v1.2.3"), (0, {"tag": "v1.2.3", "mode": "ci-bundles"}))
        self.assertEqual(self.mode("workflow_dispatch", "none")[1]["mode"], "none")
        self.assertEqual(self.mode("workflow_dispatch", "rebuild", without_server="true")[1]["mode"], "rebuild")
        self.assertEqual(self.mode("workflow_dispatch", "ci-bundles")[1]["mode"], "ci-bundles")
        # A gate-only run may come from any branch; a release only from master.
        self.assertEqual(self.mode("workflow_dispatch", "none", ref="refs/heads/x")[0], 0)
        for build in ("ci-bundles", "rebuild"):
            code = self.mode("workflow_dispatch", build, ref="refs/heads/x", without_server="true")[0]
            self.assertEqual(code, 1, build)
        self.assertEqual(self.mode("workflow_dispatch", "nonsense")[0], 1)
        self.assertEqual(self.mode("push", tag="1.2.3")[0], 1)

    def test_a_release_without_the_server_packages_is_refused_unless_asked_for(self):
        # The gate refuses the rebuild, which makes none, before it builds.
        for without_server in ("", "false"):
            self.assertEqual(self.mode("workflow_dispatch", "rebuild", without_server=without_server), (1, {}))
        checksums = job_text(self.text, "checksums")
        self.assertIn("(needs.server.result == 'success' || needs.server.result == 'skipped')", checksums)
        step = job_steps(self.text, "checksums")[0]
        self.assertIn("SERVER: ${{ needs.server.result }}", step)
        gate = step_named(job_steps(self.text, "verify"), "The tag name is a release tag, and what this run does")
        for reads in (gate, step):
            self.assertIn("WITHOUT_SERVER: ${{ inputs.without_server }}", reads)
        for server, without_server, code in (
            ("success", "", 0),
            ("success", "false", 0),
            ("skipped", "", 1),
            ("skipped", "false", 1),
            ("skipped", "true", 0),
        ):
            env = dict(os.environ, SERVER=server, WITHOUT_SERVER=without_server)
            r = subprocess.run(["bash", "-c", script(step)], env=env, capture_output=True, text=True)
            self.assertEqual(r.returncode, code, (server, without_server, r.stdout + r.stderr))

    def test_each_path_runs_only_in_its_mode(self):
        self.assertEqual(job_if(self.text, "create-release"), "needs.verify.outputs.mode != 'none'")
        self.assertEqual(job_if(self.text, "server"), "needs.verify.outputs.mode == 'ci-bundles'")
        self.assertIn("needs.verify.outputs.mode == 'ci-bundles' && needs.create-release.result == 'success' &&", job_text(self.text, "ci-bundles"))
        self.assertEqual(job_if(self.text, "build"), "needs.verify.outputs.mode == 'rebuild'")
        checksums = job_text(self.text, "checksums")
        self.assertIn("needs: [verify, create-release, ci-bundles, build, server]", checksums)
        self.assertIn("needs.ci-bundles.result == 'success' || needs.build.result == 'success'", checksums)
        self.assertIn("--minisign minisign", checksums)

    def test_the_gate_checks_ci_bundles_unless_rebuilding(self):
        steps = job_steps(self.text, "verify")
        bundles = step_named(steps, "CI's tested bundles of this commit are there to sign")
        self.assertIn('run: python3 scripts/ci/release_bundles.py check "$SHA"', bundles)
        self.assertIn("if: steps.mode.outputs.mode != 'rebuild'", bundles)
        self.assertNotIn("continue-on-error", bundles)
        signing = step_named(steps, MacosSigning.GATE)
        self.assertIn("if: steps.mode.outputs.mode != 'rebuild'", signing)
        self.assertLess(
            index(steps, lambda s: "scripts/ci/smoke_gate.py release" in s), steps.index(bundles)
        )

    def test_the_fast_path_never_builds_and_ships_the_gated_run(self):
        job = job_text(self.text, "ci-bundles")
        for building in ("tauri-apps/tauri-action@", "tauri build", "cargo ", "linux-tauri-deps"):
            self.assertNotIn(building, job)
        steps = job_steps(self.text, "ci-bundles")
        download = step_named(steps, "Download the bundles of the CI run the gate approved")
        self.assertIn('release_bundles.py download "$SHA" --run "$RUN_ID" --attempt "$RUN_ATTEMPT"', download)
        self.assertIn("RUN_ID: ${{ needs.verify.outputs.ci_run_id }}", job)
        self.assertIn("RUN_ATTEMPT: ${{ needs.verify.outputs.ci_run_attempt }}", job)
        self.assertIn("SHA: ${{ needs.verify.outputs.sha }}", job)
        sign = step_named(steps, "Sign the update bundles with the update key")
        self.assertIn('tauri signer sign --app-version "${TAG#v}" "$bundle" < /dev/null', sign)
        self.assertLess(steps.index(download), steps.index(sign))
        self.assertLess(index(steps, lambda s: "npm ci --ignore-scripts" in s), steps.index(sign))

    def test_every_job_after_the_gate_checks_out_the_gated_commit(self):
        for job in ("ci-bundles", "build", "checksums"):
            checkout = next(s for s in job_steps(self.text, job) if s.startswith("uses: actions/checkout@"))
            self.assertIn("ref: ${{ needs.verify.outputs.sha }}", checkout, job)

    def test_the_update_key_reaches_only_the_steps_that_sign(self):
        allowed = {
            ("verify", "The update signing key is configured"),
            ("build", "Export configured signing secrets"),
            ("ci-bundles", "Sign the update bundles with the update key"),
        }
        found = set()
        for job in ("verify", "create-release", "ci-bundles", "build", "checksums"):
            self.assertNotRegex(job_text(self.text, job).split("\n    steps:\n")[0], "TAURI_SIGNING", job)
            for step in job_steps(self.text, job):
                if "secrets.TAURI_SIGNING" in step:
                    found.add((job, re.match(r"(?:name: |uses: )(.+)", step).group(1)))
        self.assertEqual(found, allowed)


class MacosSigning(unittest.TestCase):
    """Apple's signature on the macOS app CI tested (macos-sign.yml)."""

    GATE = "The code signing that is configured can be done to CI's installers"

    def setUp(self):
        self.text = read(RELEASE)
        self.signing = read(MACOS_SIGN)
        self.steps = job_steps(self.signing, "sign")

    def gate(self, apple: str, all_apple: str, windows: str = "false") -> tuple[int, str]:
        step = step_named(job_steps(self.text, "verify"), self.GATE)
        with tempfile.NamedTemporaryFile("r", suffix=".out") as out:
            env = dict(os.environ, HAS_APPLE=apple, HAS_ALL_APPLE=all_apple, HAS_WINDOWS=windows, GITHUB_OUTPUT=out.name)
            r = subprocess.run(["bash", "-c", script(step)], env=env, capture_output=True, text=True)
            return r.returncode, out.read()

    def test_the_gate_signs_with_everything_set_and_refuses_half_of_it(self):
        self.assertEqual(self.gate("true", "true"), (0, "macos=true\n"))
        self.assertEqual(self.gate("false", "false"), (0, "macos=false\n"))
        self.assertEqual(self.gate("true", "false"), (1, ""))
        self.assertEqual(self.gate("true", "true", windows="true"), (1, ""))

    def test_nothing_is_attached_unsigned_once_signing_is_configured(self):
        self.assertEqual(
            job_if(self.text, "sign-macos"),
            "needs.verify.outputs.mode == 'ci-bundles' && needs.verify.outputs.sign_macos == 'true'",
        )
        job = job_text(self.text, "ci-bundles")
        self.assertIn("needs: [verify, create-release, sign-macos]", job)
        # Skipped is right only without a certificate; a failure never is.
        self.assertIn("needs.sign-macos.result == (needs.verify.outputs.sign_macos == 'true' && 'success' || 'skipped')", job)
        steps = job_steps(self.text, "ci-bundles")
        swap = index(steps, lambda s: s.startswith("name: Put them in the place of CI's unsigned ones"))
        self.assertLess(swap, index(steps, lambda s: "release_bundles.py stage" in s))

    def swap(self, signed: dict[str, str]) -> tuple[int, dict[str, str]]:
        """Run the step that puts the signed files in place."""
        step = step_named(job_steps(self.text, "ci-bundles"), "Put them in the place of CI's unsigned ones")
        ci = {f"{p}/{f}": "unsigned" for p in ("macos-aarch64", "macos-x86_64") for f in ("dmg/a b.dmg", "macos/a.app.tar.gz")}
        with tempfile.TemporaryDirectory() as tmp:
            for root, files in (("ci-bundles", ci), ("macos-signed", signed)):
                for name, content in files.items():
                    path = os.path.join(tmp, root, name)
                    os.makedirs(os.path.dirname(path), exist_ok=True)
                    with open(path, "w", encoding="utf-8") as f:
                        f.write(content)
            r = subprocess.run(["bash", "-c", script(step)], env=dict(os.environ, RUNNER_TEMP=tmp), capture_output=True, text=True)
            return r.returncode, {name: read(os.path.join(tmp, "ci-bundles", name)) for name in ci} if r.returncode == 0 else {}

    def test_all_four_signed_files_replace_cis_or_the_release_stops(self):
        signed = {f"{p}/{f}": "signed" for p in ("macos-aarch64", "macos-x86_64") for f in ("dmg/a b.dmg", "macos/a.app.tar.gz")}
        self.assertEqual(self.swap(signed), (0, signed))
        for name in signed:
            self.assertEqual(self.swap({k: v for k, v in signed.items() if k != name})[0], 1, name)
        self.assertEqual(self.swap({**signed, "macos-x86_64/dmg/other.dmg": "signed"})[0], 1)

    def test_the_signed_app_is_checked_and_started_before_it_is_uploaded(self):
        order = [
            index(self.steps, lambda s, part=part: part in s)
            for part in (
                "release_bundles.py download",
                "scripts/ci/sign_macos.py",
                "security delete-keychain",
                "-R=notarized --check-notarization",
                "launch_smoke.py --first-sign-in --real-home --window --mcp-bridge",
                "mcp_stdio_smoke.py",
                "actions/upload-artifact@",
            )
        ]
        self.assertNotIn(-1, order)
        self.assertEqual(order, sorted(order))
        self.assertNotIn("continue-on-error", self.signing)
        self.assertIn('release_bundles.py download "$SHA" --run "$RUN_ID" --attempt "$RUN_ATTEMPT"', self.steps[order[0]])
        smoke = job_steps(read(SMOKE), "macos")
        for part in ("launch_smoke.py", "mcp_stdio_smoke.py"):
            ours, ci = (run_line(next(s for s in steps if part in s)) for steps in (self.steps, smoke))
            self.assertEqual(ours, ci)

    def test_apples_secrets_reach_only_the_steps_that_sign(self):
        holding = [re.match(r"name: (.+)", s).group(1) for s in self.steps if "secrets.APPLE_" in s]
        self.assertEqual(
            holding, ["Put the certificate in a keychain of its own", "Sign, notarize and staple the app in both downloads"]
        )
        self.assertNotIn("pull_request", self.signing)
        workflows = os.path.dirname(RELEASE)
        named = {name for name in os.listdir(workflows) if "secrets.APPLE_" in read(os.path.join(workflows, name))}
        self.assertEqual(named, {"release.yml", "macos-sign.yml"})


class SigningNotes(unittest.TestCase):
    """The release notes say, per platform, what code signing the installer
    carries. Both lists that name the platforms (the record for CI's
    installers and the notes' rows) name every platform a release ships."""

    def test_both_lists_name_every_shipped_platform(self):
        sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
        import release_bundles

        text = read(RELEASE)
        shipped = sorted(p.name for p in release_bundles.PLATFORMS)
        record = script(step_named(job_steps(text, "ci-bundles"), "Record the code signature of each installer"))
        recorded = " ".join(re.findall(r"for name in ([^;]+); do", record)).split()
        self.assertEqual(sorted(recorded), shipped)
        notes = script(step_named(job_steps(text, "checksums"), "State the code signing of each installer in the release notes"))
        rows = re.findall(r'"([a-z0-9_-]+)\|[^"]+"', notes)
        self.assertEqual(sorted(rows), shipped)
        # A signed Windows installer, of either processor, needs no warning.
        self.assertIn("windows-*:signed | ", notes)


class CreateRelease(unittest.TestCase):
    """create-release fills only a draft. A run by hand (ci-bundles or
    rebuild) of a tag whose release is published stops there, before any of
    its files is replaced or its latest.json removed."""

    def create(self, releases):
        """Run the step with a `gh` that lists `releases` and creates release
        900: its exit code, log and outputs, and whether it created one."""
        step = step_named(job_steps(read(RELEASE), "create-release"), "Create or reuse the draft release for this tag")
        with tempfile.TemporaryDirectory() as tmp:
            listing, calls, out = (os.path.join(tmp, n) for n in ("releases.json", "calls", "output"))
            with open(listing, "w", encoding="utf-8") as f:
                json.dump(releases, f)
            with open(out, "w", encoding="utf-8"):
                pass
            gh = os.path.join(tmp, "gh")
            with open(gh, "w", encoding="utf-8") as f:
                f.write('#!/bin/bash\nprintf "%s\\n" "$*" >> "$CALLS"\n')
                f.write('case " $* " in *" -X POST "*) echo 900 ;; *) cat "$LISTING" ;; esac\n')
            os.chmod(gh, 0o755)
            env = dict(
                os.environ,
                PATH=f"{tmp}{os.pathsep}{os.environ['PATH']}",
                TAG="v1.0.1",
                GITHUB_REPOSITORY="marketcalls/openalgo-desktop",
                GITHUB_OUTPUT=out,
                CALLS=calls,
                LISTING=listing,
            )
            r = subprocess.run(["bash", "-c", script(step)], env=env, capture_output=True, text=True)
            outputs = dict(line.split("=", 1) for line in read(out).split())
            created = os.path.exists(calls) and "-X POST" in read(calls)
        return r.returncode, r.stdout + r.stderr, outputs, created

    def test_creates_a_draft_for_a_tag_without_a_release(self):
        code, log, outputs, created = self.create([{"id": 11, "tag_name": "v1.0.0", "draft": False}])
        self.assertEqual((code, outputs, created), (0, {"release_id": "900"}, True), log)

    def test_reuses_the_draft_of_the_tag(self):
        releases = [{"id": 11, "tag_name": "v1.0.0", "draft": False}, {"id": 12, "tag_name": "v1.0.1", "draft": True}]
        code, log, outputs, created = self.create(releases)
        self.assertEqual((code, outputs, created), (0, {"release_id": "12"}, False), log)

    def test_refuses_a_published_release_of_the_tag(self):
        for releases in (
            [{"id": 11, "tag_name": "v1.0.0", "draft": False}, {"id": 12, "tag_name": "v1.0.1", "draft": False}],
            # A draft of the same tag, listed first, does not hide it.
            [{"id": 13, "tag_name": "v1.0.1", "draft": True}, {"id": 12, "tag_name": "v1.0.1", "draft": False}],
        ):
            code, log, outputs, created = self.create(releases)
            self.assertEqual(code, 1, log)
            self.assertIn("Release 12 of v1.0.1 is published", log)
            self.assertEqual((outputs, created), ({}, False), log)

    def test_nothing_that_attaches_runs_after_a_refusal(self):
        # An `if:` without a status function waits for every need to succeed.
        text = read(RELEASE)
        self.assertIn("needs: [verify, create-release]", job_text(text, "build"))
        self.assertNotRegex(job_if(text, "build"), r"always\(\)|failure\(\)|!cancelled\(\)")
        # These two have one, so each names what must have succeeded.
        for job in ("ci-bundles", "checksums"):
            self.assertIn("needs.create-release.result == 'success' &&", job_text(text, job), job)


class StillDraft(unittest.TestCase):
    """A re-run of failed jobs reuses create-release's earlier release id
    without asking again. Each job that writes to the release checks, before
    its first write, that the release is still a draft."""

    NAME = "The release is still a draft"

    def run_check(self, draft: str) -> tuple[int, str]:
        step = step_named(job_steps(read(RELEASE), "checksums"), self.NAME)
        with tempfile.TemporaryDirectory() as tmp:
            gh = os.path.join(tmp, "gh")
            with open(gh, "w", encoding="utf-8") as f:
                f.write(f'#!/bin/bash\necho {draft}\n')
            os.chmod(gh, 0o755)
            env = dict(
                os.environ,
                PATH=f"{tmp}{os.pathsep}{os.environ['PATH']}",
                GITHUB_REPOSITORY="marketcalls/openalgo-desktop",
                RELEASE_ID="12",
            )
            r = subprocess.run(["bash", "-c", script(step)], env=env, capture_output=True, text=True)
        return r.returncode, r.stdout + r.stderr

    def test_every_job_that_writes_checks_first(self):
        text = read(RELEASE)
        for job in ("ci-bundles", "build", "checksums"):
            steps = job_steps(text, job)
            check = index(steps, lambda s: s.startswith(f"name: {self.NAME}\n"))
            first_write = index(steps, uploads)
            self.assertGreaterEqual(first_write, 0, job)
            self.assertTrue(0 <= check < first_write, job)
            # The rebuild runs on Windows too, whose default shell is not bash.
            self.assertIn("shell: bash", steps[check], job)
        steps = [step_named(job_steps(text, job), self.NAME) for job in ("ci-bundles", "build", "checksums")]
        self.assertEqual(len(set(steps)), 1)

    def test_a_published_release_stops_the_job(self):
        self.assertEqual(self.run_check("true")[0], 0)
        code, log = self.run_check("false")
        self.assertEqual(code, 1, log)
        self.assertIn("Release 12 is no longer a draft", log)


class ServerImageTags(unittest.TestCase):
    """Which tags each workflow puts on the server's image, by running its
    step with a `docker` that writes down what it is asked and a `cosign`
    that answers `signed`."""

    IMAGE = "ghcr.io/marketcalls/openalgo-server"

    def tags(self, step: str, tag: str, signed: bool = True) -> tuple[int, list[str]]:
        with tempfile.TemporaryDirectory() as tmp:
            calls = os.path.join(tmp, "calls")
            open(calls, "w", encoding="utf-8").close()
            label = json.dumps({"config": {"Labels": {"org.opencontainers.image.version": tag[1:]}}})
            answers = {
                "docker": f"""case "$*" in
                    *.Manifest*) echo '{{"digest": "sha256:abc"}}' ;;
                    *.Image*) echo '{{"linux/amd64": {label}, "linux/arm64": {label}}}' ;;
                    *create*) echo "$*" >> "$CALLS" ;;
                esac""",
                "cosign": "exit 0" if signed else "exit 1",
            }
            for name, body in answers.items():
                path = os.path.join(tmp, name)
                with open(path, "w", encoding="utf-8") as f:
                    f.write(f"#!/bin/bash\n{body}\n")
                os.chmod(path, 0o755)
            env = dict(
                os.environ,
                PATH=f"{tmp}{os.pathsep}{os.environ['PATH']}",
                IMAGE=self.IMAGE,
                TAG=tag,
                SHA="0123456789abcdef",
                RUNNER_TEMP=tmp,
                GITHUB_STEP_SUMMARY=os.path.join(tmp, "summary"),
                CALLS=calls,
            )
            # What follows the tagging only writes the release's notes.
            r = subprocess.run(["bash", "-c", script(step)], env=env, capture_output=True, text=True)
            made = [w.split(":", 1)[1] for c in read(calls).splitlines() for w in re.findall(r"-t (\S+)", c)]
        return r.returncode, made

    def draft(self) -> str:
        steps = job_steps(read(RELEASE), "server")
        return step_named(steps, "Tag the image CI built and signed for this commit")

    def published(self) -> str:
        return step_named(job_steps(read(IMAGE_LATEST), "latest"), "Verify the version's image and tag it latest and X.Y")

    def test_a_draft_tags_the_version_alone(self):
        for tag in ("v1.0.15", "v1.1.0-rc.1"):
            self.assertEqual(self.tags(self.draft(), tag), (0, [tag[1:]]))

    def test_publishing_moves_latest_and_the_minor_line(self):
        text = read(IMAGE_LATEST)
        self.assertIn("\n  release:\n    types: [published]\n", text)
        self.assertIn("!github.event.release.prerelease", job_if(text, "latest"))
        self.assertEqual(self.tags(self.published(), "v1.0.15"), (0, ["latest", "1.0"]))
        self.assertEqual(self.tags(self.published(), "v1.12.3"), (0, ["latest", "1.12"]))

    def test_an_image_without_our_signature_gets_no_tag(self):
        for step in (self.draft(), self.published()):
            code, made = self.tags(step, "v1.0.15", signed=False)
            self.assertNotEqual(code, 0)
            self.assertEqual(made, [])


class WhatCiStarted(unittest.TestCase):
    """A release ships every file byte for byte as CI built it, but CI did
    not start every one. release.yml's header and the release docs say which
    it never started, and that stays true of install-smoke.yml; a job that
    starts one of them means rewording both."""

    NEVER_STARTED = (
        r"macOS `?\.app\.tar\.gz`?[^\n]*never unpacked or started",
        r"macOS Intel[^\n]*never started",
        r"AppImage[^\n]*started only",
    )

    def test_the_release_says_which_files_ci_never_started(self):
        for name, text in (("release.yml", read(RELEASE).split("\non:\n", 1)[0]), ("release-workflow.md", read(RELEASE_DOC))):
            for said in self.NEVER_STARTED:
                self.assertRegex(text, re.compile(said, re.IGNORECASE), name)

    def test_the_install_smoke_still_never_starts_them(self):
        smoke = read(SMOKE)
        self.assertNotIn(".app.tar.gz", smoke)
        intel = [step for step in job_steps(smoke, "macos") if "bundles-x64" in step]
        self.assertTrue(intel)
        for step in intel:
            self.assertNotIn("launch_smoke", step)
        appimage = script(step_named(job_steps(smoke, "linux"), "Launch the AppImage"))
        self.assertIn("launch_smoke.py", appimage)
        self.assertNotIn("--first-sign-in", appimage)


class WindowsSmokeIsTheSameForEveryBuild(unittest.TestCase):
    """The x64 and ARM64 setups are installed, started and signed in by one
    job, so the ARM64 smoke cannot be weakened under its own job name: the
    matrix chooses only the runner, the bundle and the processor the check
    expects, no step runs for one build and not the other, and none may
    fail while the job passes."""

    MATRIX_USES = (
        "name: windows (${{ matrix.os }})",
        "runs-on: ${{ matrix.os }}",
        "name: bundles-windows-${{ matrix.arch }}",
        "ARCH: ${{ matrix.arch }}",
    )
    LAUNCH = 'python scripts/ci/launch_smoke.py --first-sign-in --real-home --window --mcp-bridge "$APP_EXE"'

    def setUp(self):
        self.text = read(SMOKE)
        self.job = job_text(self.text, "windows")

    def test_no_step_is_conditional_or_allowed_to_fail(self):
        self.assertNotRegex(self.job, r"\n\s+if:")
        self.assertNotIn("continue-on-error", self.job)

    def test_the_matrix_chooses_only_the_runner_the_bundle_and_the_processor(self):
        uses = [line.strip() for line in self.job.splitlines() if "matrix." in line and not line.strip().startswith("#")]
        self.assertEqual(sorted(uses), sorted(self.MATRIX_USES))

    def test_every_build_is_started_with_its_window_and_signed_in(self):
        launch = step_named(job_steps(self.text, "windows"), "Launch the installed app, create the account and sign in")
        self.assertEqual(run_line(launch), self.LAUNCH)


class AdvisoryScans(unittest.TestCase):
    """One script runs the three scans for the gate, the daily scan and the
    preflight, so none of them can pass what another fails."""

    GATE = {
        "No unaccepted advisory, license or source (cargo-deny, today's database)": "cargo-deny",
        "No unaccepted vulnerability (cargo-audit, today's database)": "cargo-audit",
        "No high or critical advisory in the shipped JavaScript (npm audit)": "npm-audit",
    }
    DAILY = {
        "cargo-audit": ("Fail on vulnerabilities (ignores come from .github/deny.toml)", "cargo-audit"),
        "cargo-deny": ("Check advisories, bans, licenses, sources", "cargo-deny"),
        "npm-audit": ("Fail on high or critical", "npm-audit"),
    }

    def test_the_release_gate_runs_the_script(self):
        steps = job_steps(read(RELEASE), "verify")
        for name, scan in self.GATE.items():
            self.assertEqual(run_line(step_named(steps, name)), f"scripts/ci/advisory_scan.sh {scan}")

    def test_the_daily_scan_runs_the_script_every_day(self):
        text = read(SECURITY)
        self.assertRegex(text, r'\n    - cron: "0 2 \* \* \*"')
        for job, (name, scan) in self.DAILY.items():
            self.assertEqual(run_line(step_named(job_steps(text, job), name)), f"scripts/ci/advisory_scan.sh {scan}")

    def test_the_preflight_runs_the_script(self):
        self.assertIn('check "advisories" scripts/ci/advisory_scan.sh all\n', read(PREFLIGHT))

    def test_no_workflow_gates_on_its_own_copy_of_a_scan(self):
        # Only report steps (JSON or SARIF, never failing) call the tools
        # directly; a gating command lives in the script alone.
        for path in (RELEASE, SECURITY):
            # Continued lines joined, names and comments left out.
            for line in read(path).replace("\\\n", " ").splitlines():
                command = line.strip()
                if re.match(r"(- )?name:|#", command):
                    continue
                if re.search(r"\b(cargo (deny|audit)|npm audit)\b", command):
                    self.assertRegex(command, r"--json|--format sarif", f"{os.path.basename(path)}: {command}")

    def test_the_accepted_advisories_are_deny_toml_ignores(self):
        out = subprocess.run(["bash", SCAN, "accepted"], capture_output=True, text=True, check=True).stdout
        ignore = read(DENY).split("\n[advisories]\n", 1)[1].split("\n[", 1)[0]
        ids = re.findall(r'\{ id = "(RUSTSEC-\d{4}-\d{4})"', ignore)
        self.assertTrue(ids)
        self.assertEqual(out.split(), sorted(set(ids)))


if __name__ == "__main__":
    unittest.main(verbosity=2)
