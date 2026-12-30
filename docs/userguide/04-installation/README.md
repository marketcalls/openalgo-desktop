# 04 - Installation

## Introduction

OpenAlgo Desktop installs like any other app: download one file, open it,
done. There is no Python, no `git clone`, no `.env` file and no server to
configure. This chapter covers each system, what you see when you open the app
the first time, where your data is kept, and how to run OpenAlgo Desktop next
to OpenAlgo web.

Coming from OpenAlgo web? Read
[Moving from OpenAlgo web](../../user/moving-from-openalgo-web.md) as well: it
lists what carries over and what you set up again.

## Download

Download the installer for your computer from the
[GitHub Releases page](https://github.com/marketcalls/openalgo-desktop/releases).

| Computer | File to download |
| --- | --- |
| Windows 10 or 11 (64-bit), Intel or AMD processor | ends in `_x64-setup.exe` |
| Windows 11 on ARM (ARM64), such as Snapdragon laptops | ends in `_arm64-setup.exe` |
| Mac with Apple Silicon (M1 and later) | ends in `_aarch64.dmg` |
| Mac with an Intel processor | ends in `_x64.dmg` |
| Linux, 64-bit PC (Ubuntu, Debian, Mint) | ends in `_amd64.deb` or `_amd64.AppImage` |
| Linux, 64-bit ARM (ARM64) | ends in `_arm64.deb` or `_aarch64.AppImage` |

Not sure which Mac you have? Open the Apple menu, then **About This Mac**.
"Chip: Apple M..." means Apple Silicon; "Processor: Intel" means Intel.

Not sure which Windows PC you have? Open **Settings**, **System**, **About**:
"System type" ends in "x64-based processor" or "ARM-based processor". Take
the `_arm64-setup.exe` only for an ARM-based processor: it does not run on an
x64 PC. The `_x64-setup.exe` also runs on a Windows 11 ARM PC, under Windows'
x64 emulation, but more slowly than the ARM64 app.

There is no Raspberry Pi installer. On a Pi, use
[OpenAlgo web](https://github.com/marketcalls/openalgo).

### Check the download (optional)

Each release lists a `SHA256SUMS.txt` file. Compare your file's checksum with
its line there:

| System | Command |
| --- | --- |
| Windows (PowerShell) | `Get-FileHash .\<file> -Algorithm SHA256` |
| macOS | `shasum -a 256 <file>` |
| Linux | `sha256sum <file>` |

## Install

### Windows

1. Run the `_x64-setup.exe` file (`_arm64-setup.exe` on a Windows on ARM PC).
2. It installs for your user only and does not need administrator rights.
3. If WebView2 is missing (some Windows 10 PCs), the setup downloads and
   installs it, which needs an internet connection.

A computer with no internet connection and no WebView2 cannot install from
the setup program alone: install Microsoft's WebView2 "Evergreen Standalone
Installer" first, then run the OpenAlgo setup.

### macOS

OpenAlgo Desktop needs macOS 13.3 (Ventura) or later. **About This Mac** in the
Apple menu shows yours. On macOS 13.0 to 13.2, install macOS's own updates
first. On an older macOS the app does not open: [what you can do](../../user/troubleshooting.md#mac-the-window-stays-blank-or-macos-does-not-open-the-app).

1. Open the `.dmg` file.
2. Drag **OpenAlgo Desktop** to **Applications**.

### Linux (x64 or ARM64)

**`.deb` (Ubuntu, Debian, Mint):**

```bash
sudo apt install ./<file>.deb
```

This also installs WebKitGTK 4.1 and GTK 3 if they are missing. Start the app
from your desktop's app menu, or run `openalgo-desktop` in a terminal.

**AppImage:**

```bash
chmod +x OpenAlgo*.AppImage
./OpenAlgo*.AppImage
```

If it says FUSE is missing, install it with `sudo apt install libfuse2` (on
Ubuntu 24.04 the package is `libfuse2t64`), or use the `.deb` instead.

## Opening the app the first time

Download only from the GitHub Releases page, and check the checksum if you
want to be sure the file is the one published.

**Windows.** The installer is not yet code-signed, so SmartScreen shows
"Windows protected your PC". This is expected. Choose **More info**, then
**Run anyway**.

**macOS.** The notes of each version on the Releases page say whether its Mac
app is signed. Versions 1.0.15 and earlier are not.

**A signed Mac app.** Apple has checked it. macOS asks once whether to open an
app downloaded from the internet: choose **Open**. If macOS says instead that
it cannot check the app, or that it is damaged, do not open it: delete the file
and download it again.

**A Mac app that is not signed.** macOS says the app "cannot be opened because
Apple cannot check it for malicious software", or that it is from an
unidentified developer. Either:

- In Finder, open **Applications**, right-click (or Control-click) **OpenAlgo
  Desktop**, choose **Open**, then **Open** again; or
- Try to open the app once, then go to **System Settings**, **Privacy &
  Security**, scroll to the message about OpenAlgo Desktop, choose **Open
  Anyway**, and confirm. On macOS 15 (Sequoia) and later this is the way that
  works.

You only do this once. If macOS says the app "is damaged and can't be
opened", it is the same check. In Terminal, run:

```bash
xattr -dr com.apple.quarantine "/Applications/OpenAlgo Desktop.app"
```

and open it again.

**Linux** shows no warning.

## Starting and quitting

| System | Start | Quit |
| --- | --- | --- |
| Windows | **Start** menu, then **OpenAlgo Desktop** (or the desktop shortcut) | Close the window, or right-click its taskbar icon and choose **Close window** |
| macOS | **Applications** or **Launchpad**, then **OpenAlgo Desktop** | **OpenAlgo Desktop** menu, then **Quit** (Cmd+Q). Closing the window also quits |
| Linux `.deb` | App menu, then **OpenAlgo Desktop**, or `openalgo-desktop` in a terminal | Close the window |
| Linux AppImage | `./OpenAlgo*.AppImage` from its folder | Close the window |

- **Only one copy runs at a time.** Both copies would need the same ports.
- **Quitting asks first** when something is running (strategies, OpenScript
  runs, scalping stops, open orders) or waiting for an alert or a schedule
  (webhook strategies, Chartink, active Flow workflows): **Quit** or **Keep
  OpenAlgo Open**.
  Quitting from the Dock, shutting down or a forced quit cannot ask.
- **The dashboard also opens in a browser** on the same computer, at
  `http://127.0.0.1:5000`, while the app runs.

## What you see the first time

1. The app opens on the OpenAlgo home page. Choose **Login**.
2. As there is no account on this computer yet, the **Initial Setup** page
   opens.
3. Create your account. [Chapter 05](../05-first-time-setup/README.md)
   continues from here.

## If port 5000 is already in use

If another program holds port 5000, the app opens on a page that says
"OpenAlgo could not start because port 5000 is already used by another
program", with a **Port** box and a **Try again** button.

- **On a Mac this is usually AirPlay Receiver.** Open **System Settings**,
  **General**, **AirDrop & Handoff**, turn off **AirPlay Receiver**, then
  choose **Try again**.
- **OpenAlgo web, or a second copy of OpenAlgo Desktop**, may be running.
  Close it and choose **Try again**.
- **Or use another port.** Type a free port (for example `5001`) in the
  **Port** box and choose **Try again**. OpenAlgo remembers it. Then use the
  new port in your broker app's redirect URL
  (`http://127.0.0.1:5001/<broker>/callback`), in your scripts' base URL and
  in your AI client's MCP configuration.

If port 8765 (market data) is taken, the app still opens, but live market
data for your SDK and trading platforms does not start. **Server Settings**
shows "Live market data is not running" with the reason. Close the other
program, or choose another **Market data port** there.

More in [Troubleshooting](../../user/troubleshooting.md#the-app-says-a-port-is-already-in-use).

## Running alongside OpenAlgo web

OpenAlgo web and OpenAlgo Desktop use the same default ports (5000 and 8765),
so only one of them can have them.

**Simplest: run one at a time.** Stop OpenAlgo web before you open OpenAlgo
Desktop, and the other way round. Your tools, broker redirect URLs and SDK
scripts then work with both unchanged, because both use the same addresses.

**Side by side:** give OpenAlgo Desktop its own ports.

1. Open OpenAlgo Desktop while OpenAlgo web runs. It opens on the port page.
   Type a free port, for example `5001`, and choose **Try again**.
2. Sign in, then open **System**, **Server Settings** in the side menu. Change
   **Market data port** to a free port, for example `8766`, and choose
   **Save**. Market data moves to the new port within a few seconds.
   (Before your first broker login there is no side menu yet: open
   `http://127.0.0.1:5001/settings/server` in a browser on the same computer
   and sign in there.)
3. Use the desktop's ports wherever a tool talks to the desktop:

   | Setting | For OpenAlgo Desktop |
   | --- | --- |
   | SDK `host` | `http://127.0.0.1:5001` |
   | SDK `ws_url` | `ws://127.0.0.1:8766` |
   | Broker app redirect URL | `http://127.0.0.1:5001/<broker>/callback` |
   | MCP `--url` | `http://127.0.0.1:5001` |

4. A broker app usually has one redirect URL. If OpenAlgo web uses the same
   broker app on port 5000, create a second app at your broker for the
   desktop, or go back to running one at a time.

| Server Settings field | Default | Takes effect |
| --- | --- | --- |
| **App port** | 5000 | When you restart OpenAlgo Desktop |
| **App address** | `127.0.0.1` | When you restart OpenAlgo Desktop |
| **Market data port** | 8765 | Within a few seconds; connected tools are disconnected and must reconnect |
| **Allow access from other devices** | Off | The app address after a restart; the market data address within a few seconds |

Ports must be between 1024 and 65535, and the app port and the market data
port must differ.

## Where your data lives

Everything OpenAlgo Desktop stores is in one folder:

| System | Folder |
| --- | --- |
| Windows | `%APPDATA%\com.openalgo.desktop` |
| macOS | `~/Library/Application Support/com.openalgo.desktop` |
| Linux (x64 or ARM64) | `~/.local/share/com.openalgo.desktop` |

Inside it:

| File | Holds |
| --- | --- |
| `openalgo.db` | Your account, settings, strategies, encrypted broker credentials, and the locked keys |
| `sandbox.db` | Analyzer mode (the sandbox), apart from live trading |
| `logs.db` | Order and API logs |
| `historify.duckdb` | Historify market data |
| OpenScript and indicator files | Your studies and custom chart indicators |

**To back up**, quit OpenAlgo Desktop and copy the whole folder. Restore it by
quitting and copying the folder back. A backup opens on any computer with the
password you had when you made it. More in the README:
[Where your data lives, and backups](../../../README.md#where-your-data-lives-and-backups).

## Updating

OpenAlgo Desktop checks for a newer version each time it starts. An upward
arrow at the top right, beside your initial, says one is out. To check yourself,
choose your initial, then **Check for Updates**. Nothing is downloaded until
you choose **Update**. A `.deb` install is updated by installing the new `.deb` over the
old one. Your data is kept either way. See
[Updating OpenAlgo Desktop](../../user/updating.md).

An update keeps the Windows app you installed: a copy from the
`_x64-setup.exe` on a Windows on ARM PC keeps updating to the x64 app. Only
if **Settings**, **System**, **About** says "ARM-based processor" under
System type, you can switch to the ARM64 app: quit OpenAlgo Desktop and run
the `_arm64-setup.exe`; if it offers to uninstall the old copy first, leave
**Delete the application data** unticked. Your account and data stay.

## Uninstalling

| System | How |
| --- | --- |
| Windows | **Settings**, **Apps** (**Installed apps** on Windows 11, **Apps & features** on Windows 10), **OpenAlgo Desktop**, **Uninstall** |
| macOS | Quit the app, then drag **OpenAlgo Desktop** from **Applications** to the Trash |
| Linux `.deb` | Remove it with your software manager or `apt` |
| Linux AppImage | Delete the `.AppImage` file |

Uninstalling removes the app. To remove your account and data too, delete
the data folder above (back it up first if you may come back).

## Troubleshooting installation

| Problem | Fix |
| --- | --- |
| Windows: "Windows protected your PC" | **More info**, then **Run anyway** |
| Windows: "This app can't run on your PC" after installing | The ARM64 app was installed on an x64 PC. Run the `_x64-setup.exe`; if it offers to uninstall the old copy first, leave **Delete the application data** unticked. Your account and data stay |
| macOS: "cannot be opened", "unidentified developer", or "is damaged and can't be opened" | The notes of each version on the Releases page say whether its Mac app is signed. Not signed: see [Opening the app the first time](#opening-the-app-the-first-time). Signed: the file is not the published one, so delete it and download it again |
| macOS says the app needs a newer version of macOS | OpenAlgo Desktop needs macOS 13.3 or later: [what you can do](../../user/troubleshooting.md#mac-the-window-stays-blank-or-macos-does-not-open-the-app) |
| Linux AppImage: FUSE missing | `sudo apt install libfuse2` (`libfuse2t64` on Ubuntu 24.04), or use the `.deb` |
| Linux: WebKitGTK 4.1 not found | Install the `.deb` with `apt`, which pulls it in; Ubuntu 20.04 and Debian 11 are too old |
| "Port 5000 is already used" | See [If port 5000 is already in use](#if-port-5000-is-already-in-use) |
| "OpenAlgo Desktop is already running" | Another OpenAlgo window is open. Close it, then start again |
| "Your OpenAlgo data was last opened by version X" | You started an older version after a newer one. See [Going back to an earlier version](../../user/updating.md#going-back-to-an-earlier-version) |

## Next steps

1. [05 - First-time setup](../05-first-time-setup/README.md): create your account.
2. [06 - Broker connection](../06-broker-connection/README.md): add your broker's keys and log in.

---

**Previous**: [03 - System requirements](../03-system-requirements/README.md)

**Next**: [05 - First-time setup](../05-first-time-setup/README.md)
