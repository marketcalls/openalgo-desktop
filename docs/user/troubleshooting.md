# Troubleshooting

- [Windows: "MSVCP140.dll was not found"](#windows-msvcp140dll-was-not-found)
- [Windows: "This app can't run on your PC"](#windows-this-app-cant-run-on-your-pc)
- [Mac: the window stays blank, or macOS does not open the app](#mac-the-window-stays-blank-or-macos-does-not-open-the-app)
- [Mac: an exported file is not in Downloads](#mac-an-exported-file-is-not-in-downloads)
- [The app says a port is already in use](#the-app-says-a-port-is-already-in-use)
- [Broker sign-in fails](#broker-sign-in-fails)
- [Master contract errors](#master-contract-errors)
- [Historify says some changes could not be recovered](#historify-says-some-changes-could-not-be-recovered)
- [A Historify download left some days out](#a-historify-download-left-some-days-out)
- [Another device, a firewall, or a tunnel](#another-device-a-firewall-or-a-tunnel)
- [Your API client says the API key is invalid](#your-api-client-says-the-api-key-is-invalid)
- [OpenAlgo could not open your data](#openalgo-could-not-open-your-data)
- [On your own server](#on-your-own-server): locked after a restart, a port
  in use, a strategy stopped for memory or a slow bar, the certificate,
  Cloudflare 521, an image the installer refused

## Windows: "MSVCP140.dll was not found"

OpenAlgo 1.0.0 needs Microsoft's Visual C++ runtime, which many Windows PCs
have because another program installed it, but a new or freshly installed
PC may not. Without it, 1.0.0 stops before its window opens with "The code
execution cannot proceed because MSVCP140.dll was not found". Version 1.0.1
and later carry that runtime inside the app.

- Download the setup program of the latest release from the
  [release page](https://github.com/marketcalls/openalgo-desktop/releases/latest)
  and run it. It installs over 1.0.0 and keeps your data; a 1.0.0 that does
  not start cannot offer the update itself.
- To keep 1.0.0, install Microsoft's
  [Visual C++ Redistributable for x64](https://aka.ms/vs/17/release/vc_redist.x64.exe)
  (from Microsoft; it asks for an administrator's permission), then start
  OpenAlgo again.

## Windows: "This app can't run on your PC"

The ARM64 app (from the `_arm64-setup.exe`) was installed on a PC with an
Intel or AMD (x64) processor, which cannot run it. **Settings**, **System**,
**About** shows "x64-based processor" under System type on such a PC.

- Download the `_x64-setup.exe` from the
  [release page](https://github.com/marketcalls/openalgo-desktop/releases/latest)
  and run it. If it offers to uninstall the old copy first, leave **Delete
  the application data** unticked. Your account, settings and data stay.

## Mac: the window stays blank, or macOS does not open the app

OpenAlgo Desktop needs macOS 13.3 (Ventura) or later. Its window is drawn by
the web engine that is part of macOS, and an older engine cannot read
OpenAlgo's pages. The Apple menu, **About This Mac**, shows your version.

- **On macOS 13.0 to 13.2**, install macOS's own updates: **System Settings**,
  **General**, **Software Update**. Then start OpenAlgo again.
- **On macOS 12 or older, macOS does not open OpenAlgo 1.0.15** or later, and
  while the app is not running it cannot be opened in Chrome either. Update
  the Mac to macOS 13.3 or later, if it can run it, or use
  [OpenAlgo web](https://github.com/marketcalls/openalgo).
- **OpenAlgo 1.0.14 opens there, with a blank window.** Leave that window open
  and open `http://127.0.0.1:5000` in Chrome on the same Mac: OpenAlgo itself
  runs without its window. A trader on macOS 12.7.6 reported that this works.
  We have not tested it ourselves, and 1.0.14 gets no more fixes.
- **Stay on 1.0.14 there.** It still tells you about newer versions, because
  its check does not look at your macOS version. Choose **Later**. "Open
  OpenAlgo Desktop on this computer to install it" is not for you: 1.0.14 goes
  on working in Chrome without the update.
- **If you have installed 1.0.15 over it**, download 1.0.14 from the
  [releases page](https://github.com/marketcalls/openalgo-desktop/releases/tag/v1.0.14)
  and install it over the new one. Your data is as 1.0.14 left it, as long as
  1.0.15 never opened it.

## Mac: an exported file is not in Downloads

Up to version 1.0.16 no file you exported in the OpenAlgo window was saved on a
Mac: the Order Book, Trade Book and Positions as CSV, a chart as a picture, a
Flow workflow or a watchlist. The page said "Downloaded", but nothing was in the
folder. From 2.0.0 the file is in your **Downloads** folder. Until you update,
open `http://127.0.0.1:5000` in your browser, sign in and export there.

The first time, macOS can ask whether OpenAlgo Desktop may use your Downloads
folder. Choose **Allow**. If you chose Don't Allow, OpenAlgo says that the file
could not be saved:

1. Open **System Settings**, **Privacy & Security**, **Files and Folders**.
2. Turn on **Downloads Folder** under OpenAlgo Desktop.
3. Export the file again.

## The app says a port is already in use

OpenAlgo Desktop needs port 5000 for the app, the API and broker redirects, and
port 8765 for the market data WebSocket.

**Port 5000 (the app).** If another program holds it, the app opens on a page
that says "OpenAlgo could not start because port 5000 is already used by
another program", with a **Port** box and a **Try again** button.

- **On a Mac it is almost always AirPlay Receiver.** Open **System Settings**,
  **General**, **AirDrop & Handoff**, turn off **AirPlay Receiver**, then
  choose **Try again**.
- If OpenAlgo web, or a second copy of OpenAlgo Desktop, is running on this
  computer, close it and choose **Try again**.
- Or enter a free port (for example 5001) in the **Port** box and choose **Try
  again**. OpenAlgo remembers it. Then update:
  - the redirect URL in your broker's developer portal, to
    `http://127.0.0.1:5001/<broker>/callback`;
  - the base URL in your Python scripts, Amibroker, Excel and other tools, to
    `http://127.0.0.1:5001`;
  - the `--url` in your AI client's MCP configuration.

**Windows: "Windows has reserved port 5000".** Windows keeps some ranges of
ports for itself (Hyper-V, WSL, Docker and the Windows NAT service reserve
them), and the ranges can change after a Windows update or a restart, so a
port that worked yesterday can be refused today. No other program is using
the port, so closing programs does not help; the broker login can also keep
returning you to the login page. To check, open **Command Prompt** and run:

```
netsh interface ipv4 show excludedportrange protocol=tcp
```

If 5000 lies between a **Start Port** and an **End Port** in the list, Windows
has reserved it. Enter a port outside every listed range (for example 5001)
in the **Port** box, choose **Try again**, and update the redirect URL in your
broker's developer portal and your tools as above.

**Port 8765 (market data).** If another program holds it, the app still opens
but the market data WebSocket for your SDK and trading platforms does not start
until the port is free; OpenAlgo keeps trying in the background. Close the
other program, or open **System**, **Server Settings**, choose another
**Market data port** and **Save**. The feed moves within a few seconds, without
a restart. Then update `ws_url` in your scripts.

To run OpenAlgo web and OpenAlgo Desktop on the same computer, give one of them
different ports. In the desktop, change **App port** and **Market data port**
in **System**, **Server Settings**, and restart for the app port.

Server Settings is in the side menu. Before your first broker login there is no
side menu yet: open `http://127.0.0.1:5000/settings/server` (with your app port)
in a browser on the same computer and sign in there.

## Broker sign-in fails

Check these in order:

1. **Keys saved for the right broker.** On **Broker Configuration**, choose
   your broker: the badge says **Configured** and each saved key shows a
   masked value. If a key is missing, enter it and save.
2. **Redirect URL matches exactly.** The redirect URL in your broker's
   developer portal must be the one Broker Configuration shows for that
   broker, usually `http://127.0.0.1:5000/<broker>/callback`. `localhost`
   instead of `127.0.0.1`, `https` instead of `http`, a different port or a
   trailing slash all count as different.
3. **Start from OpenAlgo.** "This broker sign-in was not started from OpenAlgo
   or has expired" means the broker sent you back after the sign-in timed out,
   or to a sign-in OpenAlgo did not start. On **Select Broker**, choose
   **Login with** again, and finish the broker's login within a few minutes.
   A failed login's reason shows on that broker's card.
4. **Client ID.** A message asking you to add your client ID (or User ID) on
   the Broker Configuration page means your broker needs the account OpenAlgo
   checks the sign-in against. See
   [Brokers bound to your client ID](brokers.md#brokers-bound-to-your-client-id).
5. **Same account.** "This sign-in is for a different account than the one set
   up in OpenAlgo" means you logged in to the broker with another account.
   Log in with the configured account, or, to switch accounts, save the new
   account's keys and client ID on **Broker Configuration** in place of the old
   ones, then log in. If that broker is logged in, OpenAlgo asks first: choose
   **End session and save**. You do not need to log out.
6. **TOTP rejected.** Wait for a fresh code and make sure your computer's clock
   is set automatically; a clock that is off by a minute makes every code
   wrong.
7. **Too many attempts.** After repeated failures OpenAlgo pauses sign-in
   attempts for a while. Wait and try again.
8. **Subscriptions and IP.** Zerodha needs a Kite Connect subscription and Dhan
   a Data API subscription for market data. Samco checks that your internet
   address is the static IP registered with Samco.
9. **Signed in, but the session did not load.** "Signed in, but OpenAlgo could
   not load the session, so orders stay disabled" means the broker accepted
   the login but the page could not read the session that carries your API
   key. Reload the page to finish; you stay signed in with the broker.

If it still fails, ask on Discord or GitHub, and include the full reason the
broker's card shows. Never send your keys.

## Master contract errors

The master contract is your broker's list of tradable symbols. It downloads
after you connect to the broker. Until it has loaded, symbol search, option
chains and orders by symbol do not work.

- Open **Data**, **Master Contract** in the side menu to see its status, the
  number of symbols per exchange and when it was last downloaded.
- "The master contract is downloading right now" means a download is already
  running. Wait for it to finish.
- If the status shows an error, or symbols are missing, choose **Force
  Download**. If it keeps failing, log in to the broker again (an expired
  broker session is the usual cause) and download again: open **System**,
  **Profile**, the **Broker** tab, and choose **Select Broker**.
- **Reload Cache** reloads the symbols already downloaded into memory, without
  downloading again.
- Normally OpenAlgo downloads once a day. If a download is skipped, the page
  says why.

## Fyers: "Quantity 1 is not a whole number of lots"

OpenAlgo counts every quantity in units, with every broker: one lot of GOLD is
100, one of NATURALGAS 1250, one of USDINR 1000. Fyers counts commodity (MCX)
and currency (CDS) orders in lots, and OpenAlgo converts for you, in orders,
GTTs, margins and all the books. A quantity that is not a whole number of lots
is not sent. The message says what one lot is: send that number, or a multiple
of it. A script can read it as `lotsize` from the
[Symbol API](../api/symbol-services/symbol.md).

**1.0.15 and earlier sent the units to Fyers as if they were lots**: an order for
100 GOLD was 100 lots. If you trade commodities or currency at Fyers, update in
this order:

1. **Stop every strategy, Flow and script that trades them.**
2. **Close your commodity and currency positions, and cancel GTTs that wait**, in
   the Fyers app. A strategy or a script that opened one with an earlier version
   still has the old number and cannot close all of it.
3. **Update OpenAlgo.**
4. **Change every script that counted in lots to send units**: 100 for one lot of
   GOLD, not 1. Do not do this before you update: the earlier version would send
   100 lots.
5. Start them again.

**Not every old quantity is refused.** A script that still sends 10 for ten lots
of CRUDEOILM, where one lot is 10, now trades one lot, without a message.

## Historify says some changes could not be recovered

If OpenAlgo Desktop was closed suddenly (a crash, a forced quit, a power cut)
while Historify was saving data, you may see this alert on the **Health
Monitor** page (**System**, **Logs**, then **Health Monitor**):

> OpenAlgo did not close cleanly last time, and some unsaved Historify changes
> from that session could not be recovered. Historify has been reopened with
> the data saved before then. Check your Historify watchlist and download any
> recent data again if it is missing.

Your Historify data from before that session is intact. Open **Historify**,
check your watchlist, and download the most recent data again. The unsaved
changes are kept, not deleted, in a file named
`historify.duckdb.wal.unreplayable-<date and time>` in your data folder; you
can delete it once you are satisfied nothing is missing. Then choose
**Resolve** on the alert to clear it from the Health Monitor page.

## Historify says its database was damaged

A disk fault or another program can damage the file Historify keeps its
candles in. OpenAlgo then opens with an empty Historify, and the **Health
Monitor** page says so. Your account, brokers, strategies and orders are in
other files and are not affected.

The damaged file is kept, not deleted, as
`historify.duckdb.damaged-<date and time>` in your data folder. If you have
your own copy of `historify.duckdb`, quit OpenAlgo and put that copy in the
data folder in place of the new file. Otherwise add your symbols to the
Historify watchlist again, set up its schedules and download the data you
need. Delete the damaged file when you no longer want it; it takes as much
disk space as before.

## A Historify download left some days out

Open **Data**, **Historify**, then the **Download Jobs** tab. From 1.0.15 a job
says in its own row what it could not download, or why it failed. **A job marked
completed can still have left days out**: read the line under it before you
backtest on that data.

- **"Fyers did not return the history for ... to ... Your Fyers plan does not
  seem to go back that far"**: Fyers holds 5 years of daily candles and 1 year of
  intraday ones on its Standard plan. The older days cannot be downloaded on that
  plan, and trying again gives the same answer. With **Incremental Download** on,
  the new days are still downloaded. (Before 1.0.15 they were not: download that
  symbol once more if its data stops too early.)
- **"The same goes for 2 more symbols"**: the line names the first symbol only;
  others in the job have the same gap.
- **A job that failed, or completed with errors**: read its reason, then choose
  **Retry**. It downloads the failed symbols again.

For a scheduled download, open the **Scheduler** tab and choose **View history**
(the chart button in the schedule's row): **Recent Executions** says the same
about each run.

## Quitting OpenAlgo, and when the computer sleeps

- **Quitting asks first.** When you close the OpenAlgo window, or choose
  **Quit OpenAlgo Desktop** in the macOS menu (Cmd+Q), while something is
  running (Live or sandbox strategies, OpenScript runs, scalping stops and
  targets, open orders at your broker, orders whose outcome is not known
  yet) or waiting for an alert or a schedule, OpenAlgo lists it and asks.
  **Quit** closes OpenAlgo; **Keep OpenAlgo Open** cancels. Nothing is
  closed at your broker either way: your positions and orders stay as they
  are.
- **What stops while OpenAlgo is closed.** The stops, targets and exits
  OpenAlgo checks itself (strategies, OpenScript, scalping) are not checked.
  OpenAlgo locks its keys when it quits, so your API clients, AI clients
  (MCP) and TradingView and Chartink alerts are refused until you open
  OpenAlgo and sign in again. Live strategies are managed again after you
  sign in; OpenScript runs stay paused until you start them.
- **Quitting without the question.** Quit from the Dock (macOS), shutting
  down or logging out of the computer, and a forced quit end OpenAlgo at
  once, without the list: the operating system gives no chance to ask. The
  same things stop as above, and the keys are locked. When something runs,
  quit from the OpenAlgo window or its menu instead.
- **When the computer sleeps** (a laptop lid closed), OpenAlgo sleeps with
  it and checks nothing meanwhile. When it wakes, OpenAlgo reconnects market
  data at once, checks your orders with your broker and catches up. A
  strategy or Chartink square-off whose time passed during the sleep runs
  then, late, if it is still the same trading day; a scheduled start that
  passed is not run, and a square-off from an earlier day is not run: both
  are noted in the strategy's events (and in the log). Keep the computer
  awake during market hours while strategies hold positions.

## Another device, a firewall, or a tunnel

**Using OpenAlgo from another device on your network.**

1. In **System**, **Server Settings**, turn on **Allow access from other
   devices**, choose **Save**, and restart the app.
2. On the other device, open `http://<this computer's IP address>:5000`, for
   example `http://192.168.1.20:5000`. Use the IP address, not the computer's
   name: names other than `localhost` are refused.
3. Your firewall may ask whether to allow OpenAlgo Desktop to accept incoming
   connections. Allow it on private networks only. If you missed the prompt:
   - Windows: **Windows Security**, **Firewall & network protection**, **Allow
     an app through firewall**, and allow OpenAlgo Desktop on **Private**.
   - macOS: **System Settings**, **Network**, **Firewall**, **Options**, and
     allow OpenAlgo Desktop.
   - Linux with `ufw`: `sudo ufw allow from 192.168.1.0/24 to any port 5000`
     (and port 8765 for market data), using your own network's range.

Anyone on your network can then reach the login page, so use a strong
password and turn on two-factor login (**System**, **Profile**, **TOTP** tab,
**Enable 2FA**). Leave this off on public or shared networks.

Broker sign-in still has to be done on the computer running OpenAlgo: the
broker sends you back to `127.0.0.1`, which on another device means that
device, not this computer.

**The built-in ngrok tunnel for TradingView, Chartink or GoCharting
alerts.** Its status is shown under **Server Configuration** in **System**,
**Profile**, the **Broker** tab:

- **Add your ngrok authtoken to start the tunnel**: paste it from **Your
  Authtoken** in the ngrok dashboard and choose **Save authtoken and
  domain**.
- **Add your ngrok domain**: paste the free domain listed under **Domains**
  in the ngrok dashboard. The tunnel never opens on another address.
- **ngrok did not accept the authtoken**: copy it again from the ngrok
  dashboard (a revoked or mistyped one is refused) and save it.
- **Your ngrok account cannot use the domain**: copy the domain exactly as
  it is listed under **Domains** in your ngrok dashboard and save it.
- **Your ngrok domain is in use by another ngrok agent**: an ngrok program
  (on this or another computer, or OpenAlgo web) is using your domain. Stop
  it; OpenAlgo keeps trying.
- **Cannot reach ngrok**: check the internet connection and any firewall or
  proxy; OpenAlgo keeps trying, at least every 30 seconds.

The first time a browser opens a free-plan ngrok address, ngrok shows its
own notice page; choose **Visit Site**. TradingView and the other alert
services are not shown that page. Only alerts, API calls and AI clients are
served through the built-in tunnel; the OpenAlgo pages stay on this
computer.

**Using your own tunnel (Cloudflare Tunnel, ngrok you run yourself).** Enter
the tunnel's public address as **Host Server URL** under **Server
Configuration** in **System**, **Profile**, the **Broker** tab. Requests that arrive through a
tunnel whose address is not entered there are refused. When you stop using
the tunnel, choose **Use automatic address** under the field (or clear it)
and save, so OpenAlgo goes back to its own address on this computer,
including after a later port change.

Everything that arrives through a tunnel or proxy on this computer is treated
as coming from the internet, never from this computer:

- **Remote MCP** must be on for AI clients to use OpenAlgo through the tunnel.
- Through a tunnel OpenAlgo cannot see the callers' addresses: they all share
  one identity. A strategy webhook's **IP allowlist** therefore applies to
  devices on your network only: it never matches a caller that comes through
  a tunnel (nor a program on this computer), and blocking an address on the
  Security page does not apply to tunnel callers. Protect your webhooks with
  their secret address, which OpenAlgo always requires: keep it private, and
  rotate it if it leaks.
- Invalid API keys and wrong webhook addresses that come through the tunnel
  are counted per key or address tried, so a stranger's attempts never block
  your own alerts or your correct key. Your own programs on this computer are
  not affected by what tunnel callers do.
- Signing in through your own tunnel works only from the OpenAlgo page
  itself; through the built-in tunnel it does not work at all.
- A plain port forwarder that adds no forwarding header (for example `socat`
  or `ssh -R`) makes its callers look like programs on this computer. Use a
  tunnel that adds one, such as ngrok or Cloudflare Tunnel.

Signing in to OpenAlgo slows down after five wrong passwords or
authenticator codes from the same place (this computer, the tunnel, or one
device on your network): 30 seconds, then twice as long after each further
mistake, up to 5 minutes. Mistakes made elsewhere never slow down signing in
on this computer. Sign in with the right password once the wait is over.

## Your API client says the API key is invalid

- Use the key from **System**, **API Key** in OpenAlgo Desktop. A key from
  OpenAlgo web does not work here.
- If you regenerated the key, update every tool that uses it.
- If the answer is "Sign in to OpenAlgo to use the API", the key is not the
  problem: OpenAlgo protects its keys with your password, so after it starts,
  and after you log out, the API stays off until you sign in. Sign in to
  OpenAlgo and try again. The market data feed, webhooks and AI clients say
  the same.
- After several invalid-key attempts in a minute from another device on your
  network, OpenAlgo blocks further attempts from that device for a while. Fix
  the key, wait, and try again. Programs on this computer are never blocked
  this way, a web page open in your browser cannot cause it, and through a
  tunnel only the wrong key itself is blocked, never your correct one.

## Signing in, and a forgotten password

OpenAlgo Desktop keeps your saved broker keys, your API key and your
two-factor login secret encrypted, and locks the key that opens them with your
OpenAlgo password. Nothing is kept in your computer's keychain.

- **After OpenAlgo starts, sign in first.** Until you do, the API, the market
  data feed, TradingView, Chartink and Flow webhooks, AI clients (MCP) and your
  broker connection stay off. Your saved broker session comes back when you
  sign in, if it is still from today, and Telegram and WhatsApp bots you had
  switched on start again. Logging out (or quitting OpenAlgo) turns them off
  again and wipes the unlocked key from memory.
- **Forgot your password?** Choose **Forgot password?** on the sign-in page,
  in the OpenAlgo Desktop window on this computer. Under **Set a new
  password**, type the new password twice and choose **Set new password**.
  Without the old password nothing it locked can be opened, so this keeps your
  account, settings, strategies, watchlists and history, and then you do the
  steps below. **Until you do, alerts do not reach you**: the built-in tunnel
  stays closed and every Flow webhook is off.
  - Enter your broker keys again on **Broker Configuration** and sign in to
    your broker.
  - Copy the new API key from **System**, **API Key** into every tool that uses
    it (TradingView and GoCharting alert messages, Amibroker, Python scripts,
    Excel).

  Then, for each of these you used:
  - **The built-in ngrok tunnel**: paste your ngrok authtoken again in
    **System**, **Profile**, **Broker** tab, **Server Configuration**, and choose
    **Save authtoken and domain**. Until then no TradingView, GoCharting,
    Chartink or Flow alert reaches you from the internet. Your domain and the
    **Enable Ngrok Tunnel** switch are kept.
  - **Flow webhooks**: each workflow's webhook lost its secret and is switched
    off, so its alerts are refused. For each one open the menu at the end of its
    row on the Flow page, choose **Webhook**, turn on **Enable Webhook**, and
    put the new secret (or the new **Webhook URL (with secret)**) into
    TradingView or Chartink.
  - **Two-factor login**: set it up again in **System**, **Profile**, **TOTP**
    tab.
  - **Telegram**: save your bot's token again, choose **Start Bot**, and send
    the bot `/link` again with the new API key. **WhatsApp**: pair it again.
  - **Slack and Discord**: save each webhook again (**Automate**, **Alerts**).
  - **The Agent**: enter its keys again (models, connectors, web search, voice),
    or connect your ChatGPT plan again, in **System**, **Admin**, **Agent
    Config**. Then test the model and make it the default again.
  - **Phones and TVs** signed in with a code: approve each one again.

  What stays: the addresses of your strategy, Chartink and Flow webhooks, and
  your AI client tokens. Strategy and Chartink alerts work again once your
  broker is logged in and the tunnel they come through is online.
- **First sign-in after upgrading from an earlier build.** Earlier builds kept
  the keys in your computer's keychain. The first sign-in in the OpenAlgo
  Desktop window reads them from there one last time, moves them into
  OpenAlgo's own database, checks them and deletes the keychain entries. On a Mac, choose **Allow** (or **Always
  Allow**) when macOS asks; on Linux, unlock your keyring if
  asked; on Windows, the Credential Manager does not usually ask. After this
  OpenAlgo never uses the keychain again.
- **"OpenAlgo needs to read your keys from the system keychain one last
  time".** The keychain was locked or the request was refused. Choose
  **Allow the keychain once and retry** and allow access when asked, or
  choose **Start fresh**, which sets a new password as described above.
- **"The keys for this account are not in this computer's keychain".** The
  data folder came from another computer, or from before an account reset.
  Restore the folder on the computer it came from, or choose **Start fresh**.
- **"Sign in once in the OpenAlgo Desktop window".** You signed in from a
  browser, another device or a tunnel before the keys of an earlier build
  were moved. Sign in once in the OpenAlgo Desktop window on the computer
  where it is installed; after that you can sign in from anywhere again.
- **"Invalid credentials" in a browser although the password is right.**
  Outside the OpenAlgo Desktop window every failed sign-in reads "Invalid
  credentials", so a failed sign-in never tells anyone whether a password was
  right. If the saved keys cannot be opened, sign in in the OpenAlgo Desktop
  window: it says what is wrong and offers the ways out. Do not choose
  **Forgot password?** until you have tried there.
- **Old keychain entries.** If OpenAlgo could not delete them after the move
  (or you started fresh because the keychain could not be read), they are left
  unused. You can remove them yourself: on a Mac, open **Keychain Access** and
  delete the entries named `com.openalgo.desktop`; on Windows, open
  **Credential Manager**, **Windows Credentials**; on Linux, use your
  keyring manager (for example **Passwords and Keys**).

## OpenAlgo could not open your data

OpenAlgo shows this page instead of starting when opening your data folder
would be unsafe. The message names the cause; nothing in the folder was
changed.

- **A file that could not be opened**: the page names the file. A full disk, a
  data folder that is read-only, and another program that has the file open are
  the usual causes. If it says that `openalgo.db` is damaged, put back
  `openalgo.db` from your own copy of the data folder; without a copy, ask for
  help before you change anything, because that file holds your account and
  settings. (An OpenAlgo server prints the same text and stops.)
- **"Your OpenAlgo data was last opened by version X, which is newer than
  this copy"**: you started an older version after a newer one. Install
  version X or newer, or go back as described in
  [Going back to an earlier version](updating.md#going-back-to-an-earlier-version).
- **"OpenAlgo Desktop is already running"**: another OpenAlgo window has the
  data open. Close it (on Windows, check the taskbar; on a Mac, the Dock),
  then start OpenAlgo again.
- **"this backup could not be made"**: OpenAlgo backs up your data before an
  update changes it and could not, usually because the disk is full. Free
  some space and start it again.
- **"could not open your data ... was put back exactly as it was"**: the new
  version could not update your data, so it restored the backup it had just
  made. Start OpenAlgo again; if the same message comes back, install the
  previous version from the release page and report the problem.
- **"this backup could not be made"** can also mean `backups` inside the
  data folder is not an ordinary folder (a link, or a file): remove it and
  start OpenAlgo again.

## On your own server

For OpenAlgo installed on your own Linux server (1.0.14 and later). The
install guide is [server/README.md](../../server/README.md); using it is in
[Running OpenAlgo on your own server](own-server.md). Run the commands below
over SSH. Where a command names an instance (`main` here), use yours:
`sudo openalgo-ctl list` shows them.

### The server is locked after a restart

Your scripts get "Sign in to OpenAlgo to use the API", alerts are refused
and the bots are quiet, although the server runs. This is by design: after
every start (a reboot, an update, a crash, `openalgo-ctl restart`) your keys
stay locked until you sign in.

- Open `https://<your domain>` and sign in (with your two-factor code, if
  you turned it on). Your
  broker session comes back if it is from today; otherwise log in to your
  broker from **Select Broker**.
- `sudo openalgo-ctl status main` says "locked until you sign in" while it
  waits.
- To find out why it restarted: `sudo openalgo-ctl logs main`, and
  `last reboot` for reboots. Many providers reboot servers for maintenance;
  their notices say when.
- Update outside market hours. `update.sh` runs only between 00:30 and
  08:00 IST (after MCX closes, before the market opens) unless you give it
  `--force`.

### Someone else created the account on a new server

By default a new server's site shows its setup form to whoever opens it
first, as OpenAlgo web does, and the installer says to open it at once. If
the sign-in page appears instead of the setup form and you did not create
the account, someone else did.

- Over SSH, run `sudo openalgo-ctl reset main`. It shows the account's
  user name, asks for a new password on the terminal, signs every browser
  out and removes the saved broker keys, the API key and the other saved
  secrets, so that person is locked out. Sign in with that user name and
  your new password.
- Reset keeps settings and history. Before you log in to your broker,
  delete anything you did not create: Flow workflows, strategies and
  their webhooks, OpenScript deployments, Telegram, Slack or Discord
  alerts.
- To lock the form on the next server you install, give the installer
  `--setup-link`.

### The setup link is lost, expired or refused

On a server installed with `--setup-link` (or after `sudo openalgo-ctl
setup-link`), the installer printed a one-time link,
`https://<your domain>/setup#...`, that creates your OpenAlgo account. The
setup page opened without it, or with one that was replaced or is older
than 7 days, says to open the setup link and refuses the account.

- Over SSH, run `sudo openalgo-ctl setup-link main` for a new link and open
  it in your browser. The previous link stops working.
- Open the whole link, including everything after `#`. Some chat and mail
  apps cut a link at the `#`; copy it from the terminal instead.
- Once the account exists there is no link: sign in instead. For a
  forgotten password, see `sudo openalgo-ctl reset main`.
- Or create the account over SSH: `sudo openalgo-ctl setup main`.

### Lost the phone with the authenticator app

With two-factor sign-in on, every sign-in asks for a code from the app. If
the phone is lost or reset:

- Over SSH, run `sudo openalgo-ctl two-factor off main`. It asks for the
  account's password and turns two-factor sign-in off (it stops OpenAlgo
  while it runs and starts it again).
- Sign in with the password, then turn two-factor sign-in on again in
  **System**, **Profile**, the **TOTP** tab, with the new phone. Remove the old OpenAlgo
  entry from the old app if you still have it.
- Forgot the password too? `sudo openalgo-ctl reset main` starts fresh with
  a new password and asks whether to turn on two-factor sign-in.

### A port is already in use on the server

**The installer stops with "Port 80 (or 443) is already in use by ...".**
Another web server (Apache, Caddy, an older nginx setup) or a hosting panel
holds the port nginx needs. Stop and disable that program (for Apache:
`sudo systemctl disable --now apache2`), or use a server without it, and run
the installer again. Nothing was changed.

**An instance does not start**, and `sudo openalgo-ctl logs main` says "The
OpenAlgo server did not start: ... Choose another port with --http or --ws,
or stop the program that uses it." (or "The market data feed did not
start"). The installer gave the instance free ports, and a program started
since has taken one of them. Find it with `sudo ss -ltnp 'sport = :5000'`
(use the port the log names; `sudo openalgo-ctl list` shows each instance's
ports), stop it, then `sudo openalgo-ctl restart main`.

**OpenAlgo web on the same server** is fine: the installer gives OpenAlgo
the next free ports (5001 and 8766, for example) when web holds 5000 and
8765. Install OpenAlgo web before this, or keep web off the ports
`openalgo-ctl list` shows.

### A strategy was stopped for memory or a slow bar

On a server, OpenScript live runs run inside OpenAlgo with limits per run, so
one script cannot slow or stop the others.
The run's status and its log (in `openscript_logs` in the data folder, for
example `/var/lib/openalgo/main/openscript_logs`) say which limit stopped
it:

- **"... was stopped because it needed more memory than one strategy may use
  on this server"** (256 MB). Shorten its history (fewer days to replay at
  start) or simplify the script, then start it again.
- **"... was stopped because loading it and replaying its history took longer
  than 120 seconds"**. Nothing was sent for it. Shorten its history or
  simplify the script.
- **"... was stopped because one bar took longer than 5 seconds to run"**.
  Simplify the script: a loop over all history on every bar is the usual
  cause. Each bar has the 5 seconds to itself, also when several arrive
  together after an interruption.
- **"... was stopped because the strategy engine on this server failed while
  running it"** or **"... because its run ended without a reason OpenAlgo
  could read"**. Start it again; if it stops again, send the server's log
  (`sudo openalgo-ctl logs main`) with your report.

In each case nothing further was sent for that run, and other runs carry on.
Orders it had already placed stay with your broker: check its position. A
script runs more slowly on the server than on the chart in a browser, so a
backtest that is quick on the chart does not prove a live run stays within
the limits; start new scripts in sandbox mode first.

### The certificate did not renew

The browser says the connection is not private, or the certificate has
expired. certbot renews Let's Encrypt certificates by itself about a month
before they expire, and reloads nginx.

- Check the timer: `systemctl list-timers certbot.timer`.
- Try a renewal without changing anything: `sudo certbot renew --dry-run`.
  Its message names the cause. Usually the domain no longer points at this
  server, port 80 is closed in your cloud provider's firewall, or Cloudflare
  redirects the check to HTTPS (turn off **Always Use HTTPS**; see
  [DNS and Cloudflare](own-server.md#dns-and-cloudflare)).
- Fix the cause, then `sudo certbot renew` and check the site again.
- Let's Encrypt no longer emails expiry warnings, so check the timer above
  after any change to the domain or the firewall. Its other notices go to
  the server's Let's Encrypt account address (`sudo certbot show_account`;
  change it with `sudo certbot update_account --email <address>`).

### Cloudflare shows error 521

Error 521 ("Web server is down") means Cloudflare reached your server's
address and nothing answered on HTTPS.

- Is nginx running? `sudo systemctl status nginx`; start it with
  `sudo systemctl start nginx`, and if it will not start, `sudo nginx -t`
  says why.
- Are ports 80 and 443 open in your cloud provider's firewall or security
  group? The server's own firewall already allows them (`sudo ufw status`).
- Does the DNS record point at this server's current address? A server that
  was rebuilt or resized may have a new one.
- **Error 502** (from nginx, or Cloudflare's 502 page) is different: nginx
  answers but OpenAlgo does not. `sudo openalgo-ctl status` and
  `sudo openalgo-ctl logs` say why.
- **"Too many redirects"**: Cloudflare's SSL/TLS mode is **Flexible**. Set it
  to **Full (strict)**.

Behind Cloudflare's proxy every visitor arrives from a Cloudflare address,
so request limits and sign-in attempts count Cloudflare's addresses until
you run `sudo openalgo-ctl cloudflare on`
([DNS and Cloudflare](own-server.md#dns-and-cloudflare)). Without it, use
**DNS only**.

### The installer refused this server's release

The native install (`install.sh`, `install-multi.sh`) runs on Ubuntu 22.04
or newer and Debian 12 or newer. A release newer than the ones OpenAlgo is
tested on (Ubuntu 22.04 and 24.04, Debian 12 and 13) gets a yellow note and
the install goes on. It stops on an older release, on another distribution,
and on Debian testing or unstable, which have no version number: use a
numbered release, or the Docker install, `install-docker.sh`.

`install-docker.sh` adds Docker's own apt repository when Docker is
missing. **"Docker does not publish packages for ... yet"** means Docker
has no packages for this release's code name: install Docker yourself and
run `install-docker.sh` again, or use the native install.

### The installer or update.sh refused the image or the package

The installers and `update.sh` use an image or a `.deb` package only after a
pinned copy of `cosign` has checked that OpenAlgo's own release workflow
signed it. When a check fails, nothing on the server was changed. The
message says which:

- **"Could not download cosign"**: the server cannot reach github.com.
  Check its internet access and run it again.
- **"The cosign download did not match its published checksum"**: the
  download was damaged or altered on the way. Run it again later; if it
  keeps happening, report it.
- **"The signature check cannot run (cosign is missing or changed)"**: the
  copy at `/usr/local/lib/openalgo-server/cosign` was removed or altered.
  Run `install-docker.sh` again, which puts it back.
- **"The image ... is not signed by the OpenAlgo release workflow, or its
  signature could not be checked"**: the log the message names has cosign's
  own reason. If the server cannot reach Sigstore's services
  (`rekor.sigstore.dev`, `tuf-repo-cdn.sigstore.dev`), allow them. If the
  image really is not signed by OpenAlgo, do not use it.
- **"... was not pulled from ghcr.io/marketcalls/openalgo-server, so its
  signature cannot be checked"**: `--image` named an image built or tagged
  on this server.
- **"... was published as version X but is version Y"**: the image's
  version label is not the release it was pulled as. Do not use it; pull
  the release again, or report it if it keeps happening.
- **"... has no signature beside it"**: `--deb` named a package without
  its `<file>.sigstore.json`. Download both from the same release page and
  put them in the same folder.
- **"... is not signed by the OpenAlgo release workflow"** for a `.deb`:
  as for an image above; the log names cosign's reason. Do not install a
  package that is really not OpenAlgo's.
- **"... is version X, not Y"** for a `.deb`: the file is another release
  than the one asked for (`--version`). Use the matching file.
- **"Docker's signing key has fingerprint ..., not ..."** (from
  `install-docker.sh`): the key downloaded from download.docker.com is not
  Docker's published one, so Docker was not installed. Check that the
  server reaches download.docker.com directly (no proxy rewriting it) and
  run it again; if it keeps happening, install Docker from your
  distribution yourself, then run `install-docker.sh`.

`--skip-verify` skips the signature and version checks, with a warning that
the install log records. Use it only for an image or a package you built
yourself from this repository.
