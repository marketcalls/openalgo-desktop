# Platform qualification

README "Supported systems" is the contract. CI proves part of it on every
change; the rest needs a real machine and a person, and is recorded here.
This page is the checklist for that person (the maintainer, or a tester
the maintainer names), and the record of what was run.

## What CI already proves on every change

Each pull request and each push to `master` (`.github/workflows/ci.yml`,
required by `ci-ok`, and by the release gate on the tagged commit):

| Check | Systems | Where |
| --- | --- | --- |
| Rust tests, Rust coverage floors, frontend tests and coverage thresholds | Ubuntu 22.04 x64 and ARM64, macOS (Apple Silicon), Windows Server 2025; Rust tests (without the doc tests) also on Windows 11 ARM64 | `rust-test`, `rust-test (windows-11-arm)`, `rust-coverage`, `frontend-test` |
| Installers built | Windows x64 and ARM64 NSIS, macOS Apple Silicon and Intel `.dmg`, Linux x64 and ARM64 `.deb` and AppImage | `tauri-build` |
| Install on a fresh machine, first start, account created, signed in, a wrong password refused, keys locked until the sign-in (KEY-01), the app's own window loaded its page | `.deb` on Ubuntu 22.04 x64 and ARM64; x64 setup program on Windows Server 2022 and 2025; ARM64 setup program on Windows 11 ARM64; `.dmg` on Apple Silicon macOS | `install-smoke` (`launch_smoke.py --first-sign-in --window`) |
| Each Windows app is built for its setup's processor (Windows on ARM would run an x64 app under emulation) and needs no DLL that Windows does not ship | Windows Server 2022 and 2025 (x64), Windows 11 ARM64 | `install-smoke` (`check_windows_dlls.py --machine`) |
| AppImage starts (FUSE absent: extract-and-run) | Ubuntu 22.04 x64 and ARM64 | `install-smoke` |
| `.deb` depends on everything the binary links | Ubuntu 22.04 x64 and ARM64 | `install-smoke` (`check_deb.sh`) |
| Both Mac apps ask for no newer macOS than claimed (13.3) | Apple Silicon and Intel apps, checked on the Apple Silicon runner | `install-smoke` (`check_macos_min.py`) |
| The data folder and every file in it are closed to Everyone, Users and the other broad groups | Windows Server 2022 and 2025, Windows 11 ARM64 | `install-smoke` (`check_windows_acl.ps1`) |
| Packaged `mcp` subcommand over piped stdio, alone and against the running app | every installed app above | `install-smoke` (`mcp_stdio_smoke.py`) |
| The installed app driven through its window: account, wrong password, sign-in, signed-in shell, sign-out | `.deb` on Ubuntu 22.04 x64 (WebKitGTK) | `native-e2e` |

What CI cannot show: a computer other than GitHub's build machines, an
Intel Mac or the oldest macOS actually running the app, Windows 10 and 11
on a real PC (an x64 one or a Windows on ARM one), the ARM64 setup run over
an x64 install, WebView2 provisioning without internet or under policy, other Linux
distributions and desktops, a real broker sign-in in a browser, sleep and
wake, and signed installers. That is this checklist.

## Before each release

On the release's draft installers (the draft release's assets, checked
against its `SHA256SUMS.txt`), in sandbox mode, never placing a live order:

1. **Fresh install, first run.** As a standard (not administrator) user:
   install, start, create the account, sign in, connect a broker you use
   (its sign-in opens in the system browser and comes back to
   `http://127.0.0.1:5000/<broker>/callback`), see quotes stream, place and
   cancel one sandbox order, quit. Start again: signed out, keys locked;
   sign in: the broker session resumes (before 03:00 IST).
2. **Update from the previous release** (once one exists): once in the app
   (Check for Updates, then Update; on a `.deb`, the link to the release
   page) and once by installing over it by hand. Account, settings, broker
   keys, API key, strategies and sandbox data are kept; you sign in again.
   Then start the previous version on the updated data: it must refuse,
   name the newer version and change nothing (README, "Updating OpenAlgo
   Desktop").
3. **Backup and restore.** Close the app, copy the data folder (README,
   "Where your data lives, and backups"), restore it on another computer or
   user account, sign in with the same password: everything opens. A wrong
   password must not.
4. **Forgotten password.** Forgot password on the sign-in page sets a new
   password: account, settings, strategies and history stay; broker keys,
   the API key in your tools and two-factor login are set up again. Reset
   account, on the same page, removes the account and its keys.
5. **Quit, sleep and wake** (ARCH-03, PLATFORM-05). With a sandbox
   strategy or scalping stop running: Quit asks first and names what stops;
   close the lid or sleep for 10 minutes across a scheduled time, wake: the
   feed reconnects, the order books refresh, the scheduled action runs once.
   On Windows over Remote Desktop: disconnecting keeps the app running;
   signing out stops it.
6. **MCP with real clients** (version-bump skill): Claude Desktop and
   Claude Code with a read token: tool list and one quote.
7. **Signed installers** (PLATFORM-06, once the certificates exist): the
   release notes say each installer was found signed; on a clean machine the
   first open shows no Gatekeeper or SmartScreen warning for an unknown
   developer. Never qualify by turning those protections off.

## Once per system before calling it Supported

| System | Also check |
| --- | --- |
| Windows 11 x64 | Per-user install without administrator rights; the data folder's ACL (`icacls "%APPDATA%\com.openalgo.desktop"` lists only you, SYSTEM and Administrators; also on a redirected or roaming profile if you use one) |
| Windows 11 on ARM64 | As Windows 11 x64, on a real ARM PC (such as a Snapdragon laptop). Then the move from x64: with the x64 app installed, signed in and holding a broker key, double-click the `_arm64-setup.exe` and take the setup's default on its "already installed" page, leaving **Delete the application data** unticked if it offers to uninstall: the account, broker keys and data are kept and the installed app is the ARM64 one (Task Manager's Architecture column says ARM64). The reverse: the ARM64 setup run on an x64 PC fails with "This app can't run on your PC", and the `_x64-setup.exe` run over it gives back a working app with the data kept. Expected from the installer, not yet tried on a device. In-app update of an ARM64 install from 1.0.13 |
| Windows 10 on ARM | Stays "Not tested" until one full run of this checklist with the ARM64 setup |
| Windows 10 x64 | As 11, plus WebView2 three ways: already present; missing with internet (the setup downloads it); missing offline (install Microsoft's Evergreen Standalone Installer first, as the README says) and under an enterprise policy that manages WebView2 |
| Windows Server 2022 / 2025 with Desktop Experience | CI installs, starts and signs in; by hand: a Remote Desktop session, disconnect versus sign-out, a reboot |
| Windows Server 2019 with Desktop Experience | Stays "Not tested" until one full run of this checklist |
| macOS on Apple Silicon | Opening the downloaded app the first time: macOS asks once and shows no other warning (README "Opening the app the first time"); dragged to Applications, not run from the `.dmg` |
| macOS on Intel | The Intel `.dmg` on an Intel Mac (CI builds and checks it but no Intel Mac runs it) |
| macOS 13.3 | One first run, the oldest macOS claimed. The page needs the Safari 16.4 engine that came with it. If the window is blank there, raise `minimumSystemVersion` and the pages `test_check_macos_min.py` names |
| macOS 12, or 13.0 to 13.2 | 1.0.15 is refused by macOS with its own message (Finder and `open`); 1.0.14 beside Chrome, as in `docs/user/troubleshooting.md` |
| Ubuntu 22.04 / 24.04, Debian 12, Linux Mint 21 (x64) | `.deb` with `sudo apt install ./<file>.deb`; the AppImage with FUSE 2 installed and without (README); an X11 and a Wayland session |
| Ubuntu or Debian on ARM64 | As x64, on an ARM laptop, desktop or virtual machine (not a Raspberry Pi: out of scope) |

## Results

One row per run. "Pass" means every step of the section passed; otherwise
name the step and the issue filed.

| Date | Version and commit | System (build) | Machine | Section | Result | By |
| --- | --- | --- | --- | --- | --- | --- |
| | | | | | | |
