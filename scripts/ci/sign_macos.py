#!/usr/bin/env python3
"""Sign CI's macOS app for Apple and put it back into its two downloads.

    python3 scripts/ci/sign_macos.py DIR [DIR ...] \\
        --entitlements src-tauri/entitlements.plist --identity "Developer ID Application: ..." \\
        --key-file AuthKey.p8 --key-id ID --issuer ID

macOS lets a trader open a downloaded app without a warning only when it
carries a Developer ID signature and Apple's notarization. CI builds and
tests the app without either; a release signs what CI tested instead of
building it again (.github/workflows/macos-sign.yml).

Each DIR is one unpacked bundles-macos-<arch> artifact: dmg/<installer>.dmg
and macos/<product>.app.tar.gz, both holding the same app. For each, on a
Mac:

1. the app is signed with the hardened runtime, a secure timestamp and the
   app's entitlements. Nothing in it changes but its signature;
2. Apple's notary service checks it, and its ticket is stapled to the app,
   so the first start needs no internet connection;
3. the signed app takes the old one's place in the installer (the window
   layout, icon and Applications link stay CI's) and in the update bundle;
4. the installer is signed, notarized and stapled too.

Both files keep their names. Anything unexpected stops the script before
the originals are replaced: a second program inside the app (it would need
its own signature first), two downloads with different apps, a refusal by
Apple (its log is printed), or a signature that does not verify.

The certificate must be in a keychain codesign can use. No key or password
is printed. Tests: scripts/ci/test_sign_macos.py.
"""

from __future__ import annotations

import argparse
import filecmp
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass

AUTHORITY = "Authority=Developer ID Application"
# Folders of an app that may hold programs of their own.
NESTED_CODE = ("Frameworks", "PlugIns", "Helpers", "XPCServices", "Library", "Extensions")
# Room for the signature and the ticket in the installer's disk image.
SPARE_BYTES = 32 << 20
# Seconds. Minutes as a rule; the first checks of a new team can take far longer.
NOTARY_WAIT = 90 * 60
NOTARY_POLL = 30
ATTEMPTS = 3
RETRY_SECONDS = 20


class Refused(Exception):
    pass


@dataclass(frozen=True)
class Apple:
    identity: str
    entitlements: str
    key_file: str
    key_id: str
    issuer: str

    @property
    def notary(self) -> list[str]:
        return ["--key", self.key_file, "--key-id", self.key_id, "--issuer", self.issuer]


def execute(cmd: list[str], env: dict | None = None) -> tuple[int, str, str]:
    r = subprocess.run(cmd, capture_output=True, text=True, env=env)
    return r.returncode, r.stdout, r.stderr


def tool(cmd: list[str]) -> str:
    """What was run, for a message: never its arguments, which name keys."""
    return " ".join(cmd[:3] if cmd[0] == "xcrun" else cmd[:2])


def run(cmd: list[str], attempts: int = 1, env: dict | None = None) -> str:
    """Run `cmd` and return all it wrote. Apple's timestamp and notary
    servers drop a request now and then, so a caller may ask again."""
    for left in reversed(range(attempts)):
        code, out, err = execute(cmd, env)
        if code == 0:
            return out + err
        if left:
            time.sleep(RETRY_SECONDS)
    raise Refused(f"{tool(cmd)} failed ({code}): {(err or out).strip()[-600:]}")


def the_one(folder: str, suffix: str) -> str:
    names = [n for n in os.listdir(folder) if n.endswith(suffix)] if os.path.isdir(folder) else []
    if len(names) != 1:
        raise Refused(f"expected one {suffix} in {folder}, found {sorted(names)}")
    return os.path.join(folder, names[0])


def program_of(app: str) -> str:
    """The app's one executable. codesign signs that and what the app
    contains; a program inside it would have to be signed first."""
    contents = os.path.join(app, "Contents")
    nested = [n for n in NESTED_CODE if os.path.exists(os.path.join(contents, n))]
    programs = sorted(os.listdir(os.path.join(contents, "MacOS")))
    if nested or len(programs) != 1:
        raise Refused(f"{os.path.basename(app)} holds more than one program ({nested + programs}): sign those first")
    return os.path.join(contents, "MacOS", programs[0])


def signed_by_developer_id(path: str) -> None:
    run(["codesign", "--verify", "--strict", path])
    shown = run(["codesign", "--display", "--verbose=2", path])
    if AUTHORITY not in shown or "Timestamp=" not in shown:
        raise Refused(f"{os.path.basename(path)} carries no timestamped Developer ID signature")


def sign_app(app: str, apple: Apple) -> None:
    program_of(app)
    sign = ["codesign", "--force", "--timestamp", "--options", "runtime"]
    run([*sign, "--entitlements", apple.entitlements, "--sign", apple.identity, app], ATTEMPTS)
    signed_by_developer_id(app)


def ask_notary(asked: list[str], apple: Apple) -> dict:
    said = run(["xcrun", "notarytool", *asked, *apple.notary, "--output-format", "json"], ATTEMPTS)
    try:
        return json.loads(said[said.index("{") : said.rindex("}") + 1])
    except ValueError:
        raise Refused("the notary service gave no answer that can be read") from None


def notarize(upload: str, apple: Apple) -> None:
    """Have Apple check `upload`; Refused, with Apple's log, unless accepted.
    It is sent once: a check that takes long is waited for, not sent again."""
    name = os.path.basename(upload)
    submission = str(ask_notary(["submit", upload], apple).get("id"))
    print(f"Sent {name} to Apple ({submission})", flush=True)
    status = "In Progress"
    for _ in range(NOTARY_WAIT // NOTARY_POLL):
        status = ask_notary(["info", submission], apple).get("status")
        if status != "In Progress":
            break
        time.sleep(NOTARY_POLL)
    if status == "In Progress":
        raise Refused(f"Apple has not finished checking {name} after {NOTARY_WAIT // 60} minutes: run this job again later")
    if status != "Accepted":
        code, out, err = execute(["xcrun", "notarytool", "log", submission, *apple.notary])
        log = (out if code == 0 else err).strip()[-4000:]
        raise Refused(f"Apple did not accept {name} ({status}): {log}")
    print(f"Apple accepted {name}", flush=True)


def staple(path: str) -> None:
    run(["xcrun", "stapler", "staple", path], ATTEMPTS)
    run(["xcrun", "stapler", "validate", path])


def unpack_update(bundle: str, into: str) -> str:
    run(["tar", "-xzf", bundle, "-C", into])
    return the_one(into, ".app")


def pack_update(app: str, bundle: str) -> None:
    """The .app.tar.gz an in-app update unpacks: the app alone, without the
    files macOS adds for extended attributes."""
    plain = {**os.environ, "COPYFILE_DISABLE": "1"}
    folder, name = os.path.split(app)
    run(["tar", "--format", "ustar", "-czf", bundle, "-C", folder, name], env=plain)


def detach(mount: str) -> None:
    run(["hdiutil", "detach", mount], ATTEMPTS)


def swap_app(image: str, app: str, original: str, mount: str) -> None:
    """Put `app` in the place of the installer's own copy, which must be the
    same program as `original`, the app before it was signed."""
    run(["hdiutil", "attach", "-nobrowse", "-noautoopen", "-mountpoint", mount, image])
    try:
        old = the_one(mount, ".app")
        if os.path.basename(old) != os.path.basename(app):
            raise Refused(f"the installer holds {os.path.basename(old)}, not {os.path.basename(app)}")
        if not filecmp.cmp(program_of(old), original, shallow=False):
            raise Refused("the installer and the update bundle hold different programs")
        shutil.rmtree(old)
        run(["ditto", app, old])
    finally:
        detach(mount)


def pack_installer(dmg: str, app: str, original: str, work: str) -> str:
    """The installer with the signed app in it, in the original's format."""
    writable, finished = os.path.join(work, "writable.dmg"), os.path.join(work, os.path.basename(dmg))
    run(["hdiutil", "convert", dmg, "-format", "UDRW", "-o", writable])
    size = os.path.getsize(writable) + SPARE_BYTES
    run(["hdiutil", "resize", "-size", f"{size // 1024}k", writable])
    mount = os.path.join(work, "installer")
    os.mkdir(mount)
    swap_app(writable, app, original, mount)
    run(["hdiutil", "convert", writable, "-format", "UDZO", "-imagekey", "zlib-level=9", "-o", finished])
    os.remove(writable)
    return finished


def sign_folder(folder: str, apple: Apple) -> None:
    dmg = the_one(os.path.join(folder, "dmg"), ".dmg")
    bundle = the_one(os.path.join(folder, "macos"), ".app.tar.gz")
    with tempfile.TemporaryDirectory() as work:
        unpacked = os.path.join(work, "app")
        os.mkdir(unpacked)
        app = unpack_update(bundle, unpacked)
        original = shutil.copyfile(program_of(app), os.path.join(work, "original"))
        sign_app(app, apple)
        upload = os.path.join(work, "app.zip")
        run(["ditto", "-c", "-k", "--keepParent", app, upload])
        notarize(upload, apple)
        staple(app)

        installer = pack_installer(dmg, app, original, work)
        run(["codesign", "--timestamp", "--sign", apple.identity, installer], ATTEMPTS)
        signed_by_developer_id(installer)
        notarize(installer, apple)
        staple(installer)
        update = os.path.join(work, "update.tar.gz")
        pack_update(app, update)

        shutil.copyfile(installer, dmg)
        shutil.copyfile(update, bundle)
    print(f"Signed and notarized: {os.path.basename(dmg)}, {os.path.basename(bundle)}")


def main(argv: list[str]) -> int:
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("folders", nargs="+", metavar="DIR")
    for name in ("entitlements", "identity", "key-file", "key-id", "issuer"):
        p.add_argument(f"--{name}", required=True)
    args = p.parse_args(argv)
    apple = Apple(args.identity, args.entitlements, args.key_file, args.key_id, args.issuer)
    try:
        for folder in args.folders:
            sign_folder(folder, apple)
    except Refused as e:
        print(f"::error title=macOS signing::{e}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
