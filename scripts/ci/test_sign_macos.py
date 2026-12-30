#!/usr/bin/env python3
"""Tests of scripts/ci/sign_macos.py, with Apple's tools played by a fake.

    python3 scripts/ci/test_sign_macos.py

The fake keeps a disk image as a folder and an app's signature as a file, so
the order of the steps, what ends up in each download and every refusal are
tested on any system. The real tools run in macos-sign.yml.
"""

from __future__ import annotations

import io
import json
import os
import shutil
import sys
import tempfile
import unittest
from contextlib import redirect_stdout

sys.dont_write_bytecode = True  # leave no __pycache__ in the checkout
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import sign_macos  # noqa: E402

APP = "OpenAlgo Desktop.app"
IDENTITY = "Developer ID Application: Test (TEAM)"


class FakeMac:
    """The tools the script runs. A disk image is a folder beside its file."""

    def __init__(self, root: str):
        self.images = os.path.join(root, "images")
        self.calls: list[list[str]] = []
        self.verdicts: list[str] = []
        self.sent = 0
        self.failures: dict[str, int] = {}
        self.authority = "Authority=Developer ID Application: Test (TEAM)"

    def image(self, path: str) -> str:
        with open(path, encoding="utf-8") as f:
            return os.path.join(self.images, f.read())

    def make_image(self, path: str, content: str) -> None:
        name = str(len(os.listdir(self.images)) if os.path.isdir(self.images) else 0)
        shutil.copytree(content, os.path.join(self.images, name), symlinks=True)
        with open(path, "w", encoding="utf-8") as f:
            f.write(name)

    def __call__(self, cmd: list[str], env: dict | None = None) -> tuple[int, str, str]:
        self.calls.append(cmd)
        name = cmd[1] if cmd[0] == "xcrun" else cmd[0]
        if self.failures.get(name, 0) > 0:
            self.failures[name] -= 1
            return 1, "", f"{name}: the service is unavailable"
        return 0, getattr(self, name)(cmd[2:] if cmd[0] == "xcrun" else cmd[1:], env) or "", ""

    def codesign(self, args, _env):
        if "--display" in args:
            return f"{self.authority}\nTimestamp=30 Dec 2026"
        if "--sign" in args and os.path.isdir(args[-1]):
            with open(os.path.join(args[-1], "Contents", "signature"), "w", encoding="utf-8") as f:
                f.write(args[args.index("--sign") + 1])
        return ""

    def notarytool(self, args, _env):
        if args[0] == "log":
            return '{"issues": [{"message": "The signature is invalid."}]}'
        if args[0] == "submit":
            self.sent += 1
            return "Uploading\n" + json.dumps({"id": str(self.sent), "message": "Successfully uploaded file"})
        assert args[:2] == ["info", str(self.sent)], args
        return json.dumps({"id": args[1], "status": self.verdicts.pop(0) if self.verdicts else "Accepted"})

    def stapler(self, args, _env):
        if args[0] == "staple" and os.path.isdir(args[1]):
            with open(os.path.join(args[1], "Contents", "ticket"), "w", encoding="utf-8") as f:
                f.write("Apple")

    def ditto(self, args, _env):
        if args[0] == "-c":
            open(args[-1], "w").close()
        else:
            shutil.copytree(args[0], args[1])

    def tar(self, args, _env):
        if args[0] == "-xzf":
            shutil.copytree(self.image(args[1]), args[3], dirs_exist_ok=True)
            return
        folder, app = args[-2], args[-1]
        with tempfile.TemporaryDirectory() as tmp:
            shutil.copytree(os.path.join(folder, app), os.path.join(tmp, app))
            self.make_image(args[args.index("-czf") + 1], tmp)

    def hdiutil(self, args, _env):
        if args[0] == "convert":
            self.make_image(args[args.index("-o") + 1], self.image(args[1]))
        elif args[0] == "attach":
            mount, self.mounted = args[args.index("-mountpoint") + 1], self.image(args[-1])
            shutil.copytree(self.mounted, mount, dirs_exist_ok=True)
        elif args[0] == "detach":
            shutil.rmtree(self.mounted)
            shutil.copytree(args[1], self.mounted)


class SignMacos(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = tmp.name
        self.mac = FakeMac(self.root)
        for name, value in (("execute", self.mac), ("RETRY_SECONDS", 0), ("NOTARY_WAIT", 4), ("NOTARY_POLL", 1)):
            self.addCleanup(setattr, sign_macos, name, getattr(sign_macos, name))
            setattr(sign_macos, name, value)
        self.addCleanup(setattr, sign_macos.time, "sleep", sign_macos.time.sleep)
        sign_macos.time.sleep = lambda _seconds: None
        self.folder = os.path.join(self.root, "macos-aarch64")
        self.dmg = os.path.join(self.folder, "dmg", "OpenAlgo Desktop_1.2.3_aarch64.dmg")
        self.bundle = os.path.join(self.folder, "macos", "OpenAlgo Desktop.app.tar.gz")
        for path in (self.dmg, self.bundle):
            os.makedirs(os.path.dirname(path))
            self.pack(path, "program")

    def pack(self, path: str, program: str, extra: str | None = None) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            macos = os.path.join(tmp, APP, "Contents", "MacOS")
            os.makedirs(macos)
            for name in filter(None, ("openalgo-desktop", extra)):
                with open(os.path.join(macos, name), "w", encoding="utf-8") as f:
                    f.write(program)
            if path == self.dmg:
                open(os.path.join(tmp, ".DS_Store"), "w").close()
            self.mac.make_image(path, tmp)

    def sign(self) -> tuple[int, str]:
        out = io.StringIO()
        with redirect_stdout(out):
            code = sign_macos.main(
                [self.folder, "--entitlements", "e.plist", "--identity", IDENTITY]
                + ["--key-file", "/secret/key.p8", "--key-id", "KEYID", "--issuer", "ISSUER"]
            )
        return code, out.getvalue()

    def originals(self) -> list[str]:
        return [self.mac.image(p) for p in (self.dmg, self.bundle)]

    def refused(self, why: str) -> str:
        before = self.originals()
        code, said = self.sign()
        self.assertEqual(code, 1, said)
        self.assertIn(why, said)
        self.assertEqual(self.originals(), before, "a refusal leaves CI's files as they were")
        return said

    def test_both_downloads_end_up_with_the_signed_and_stapled_app(self):
        code, said = self.sign()
        self.assertEqual(code, 0, said)
        for path in (self.dmg, self.bundle):
            contents = os.path.join(self.mac.image(path), APP, "Contents")
            with open(os.path.join(contents, "signature"), encoding="utf-8") as f:
                self.assertEqual(f.read(), IDENTITY)
            self.assertTrue(os.path.exists(os.path.join(contents, "ticket")))
        self.assertTrue(os.path.exists(os.path.join(self.mac.image(self.dmg), ".DS_Store")), "the window layout stays")

    def test_the_app_is_signed_with_the_hardened_runtime_and_its_entitlements(self):
        self.sign()
        signed = [c for c in self.mac.calls if c[0] == "codesign" and "--sign" in c]
        self.assertEqual(len(signed), 2, "the app and the installer")
        for option in ("runtime", "--timestamp", "e.plist"):
            self.assertIn(option, signed[0])
        self.assertIn("--timestamp", signed[1])
        self.assertTrue(signed[1][-1].endswith(".dmg"))

    def test_a_refusal_by_apple_stops_with_its_reason(self):
        for verdicts in (["Invalid"], ["Accepted", "Invalid"]):
            self.mac.verdicts = list(verdicts)
            self.refused("The signature is invalid.")

    def test_a_slow_check_is_waited_for_and_not_sent_again(self):
        self.mac.verdicts = ["In Progress", "In Progress", "Accepted"]
        self.assertEqual(self.sign()[0], 0)
        self.assertEqual(self.mac.sent, 2, "the app and the installer, once each")
        self.mac.verdicts = ["In Progress"] * 10
        self.refused("has not finished checking app.zip")

    def test_a_signature_that_is_not_a_developer_id_is_refused(self):
        self.mac.authority = "Signature=adhoc"
        self.refused("carries no timestamped Developer ID signature")

    def test_a_dropped_request_is_sent_again_but_not_for_ever(self):
        self.mac.failures = {"notarytool": sign_macos.ATTEMPTS - 1}
        self.assertEqual(self.sign()[0], 0)
        self.mac.failures = {"notarytool": sign_macos.ATTEMPTS}
        said = self.refused("the service is unavailable")
        for secret in ("/secret/key.p8", "KEYID", "ISSUER"):
            self.assertNotIn(secret, said)

    def test_two_different_apps_or_a_second_program_are_refused(self):
        self.pack(self.dmg, "another program")
        self.refused("hold different programs")
        self.pack(self.bundle, "program", extra="helper")
        self.refused("holds more than one program")

    def test_a_missing_or_doubled_download_is_refused(self):
        shutil.copy(self.dmg, os.path.join(self.folder, "dmg", "other.dmg"))
        self.refused("expected one .dmg")


if __name__ == "__main__":
    unittest.main()
