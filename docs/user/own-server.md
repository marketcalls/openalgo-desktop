# Running OpenAlgo on your own server

From version 1.0.14, OpenAlgo Desktop also runs on your own Linux server
(Ubuntu 22.04 or newer, Debian 12 or newer, tested on Ubuntu 22.04 and
24.04 and Debian 12 and 13; natively or in Docker), opened in a browser on
your own domain over HTTPS. It is the same app with the same
screens, API and feed; this page covers what is different once it runs on a
server. Installing it, updates, backups and the command-line tools are in the
install guide, [server/README.md](../../server/README.md).

- [DNS and Cloudflare](#dns-and-cloudflare)
- [Creating your account and two-factor sign-in](#creating-your-account-and-two-factor-sign-in)
- [Signing in after every restart](#signing-in-after-every-restart)
- [The broker redirect URL](#the-broker-redirect-url)
- [The SDK, Amibroker and Excel: the base URL and the WebSocket URL](#the-sdk-amibroker-and-excel-the-base-url-and-the-websocket-url)
- [TradingView, GoCharting, Chartink and Flow webhooks](#tradingview-gocharting-chartink-and-flow-webhooks)
- [AI clients (MCP)](#ai-clients-mcp)
- [What is different on a server](#what-is-different-on-a-server)

Throughout, `algo.example.com` stands for your own domain.

## DNS and Cloudflare

Before you install, create a DNS record for your domain at your DNS provider:
an `A` record from `algo.example.com` to the server's public IPv4 address,
and an `AAAA` record to its IPv6 address if it has one. Check it from your
own computer before you run the installer:

```bash
nslookup algo.example.com
```

It must answer with the server's address. Let's Encrypt checks it when the
installer asks for the certificate. If the domain does not point at the
server yet, the installer stops there, with OpenAlgo not started; what it did
before that stays in place, and the same command carries on once the DNS is
right.

**If your domain is on Cloudflare**, each record has a proxy switch:

| Cloudflare setting | What happens |
| --- | --- |
| **DNS only** (grey cloud) | Visitors reach your server directly. This is the setting to use, at least for the install. |
| **Proxied** (orange cloud) | Visitors reach Cloudflare, which forwards to your server. Cloudflare passes WebSockets, so the feed works. |

Use **DNS only** unless you want Cloudflare in front. Behind the orange
cloud every request reaches your server from one of Cloudflare's addresses.
Until you run the command below, the request limits, sign-in attempts and
bans count Cloudflare's addresses instead of your visitors': one bad client
behind the same Cloudflare address can use up the attempts you need.

If you turn the proxy on:

- Right after you set the record to **Proxied**, tell OpenAlgo's nginx site
  to take the visitor's address from Cloudflare. On the server:

  ```bash
  sudo openalgo-ctl cloudflare on
  ```

  (With several traders on the server, add the instance's name: `sudo
  openalgo-ctl list`.) It reads the list of its own addresses that
  Cloudflare publishes, and believes only a request from one of them about
  who the visitor is. `update.sh` brings the list up to date, and so does
  running the command again. The command refuses while the record is **DNS
  only**; after a change in Cloudflare, give DNS about five minutes.

- **Keep this on only while the record is Proxied.** Anyone with a
  Cloudflare account can send requests from Cloudflare's addresses. To a
  record that is **DNS only** such a request can name any visitor, so a
  stranger could choose the address OpenAlgo counts for them: request limits
  would not hold them, and they could use up the sign-in attempts of your
  address. If you stop using the proxy, set the record to **DNS only** and at
  once run:

  ```bash
  sudo openalgo-ctl cloudflare off
  ```

  `sudo openalgo-ctl status` and `update.sh` tell you when it is on without
  the proxy.

- If you made `/etc/nginx/conf.d/cloudflare-real-ip.conf` from an earlier
  version of this guide, the same goes for it, and it counts for every site
  on the server: delete it if any of them is **DNS only**. To change over,
  run `sudo openalgo-ctl cloudflare on` for each OpenAlgo domain that is
  **Proxied**, then delete the file:

  ```bash
  sudo rm /etc/nginx/conf.d/cloudflare-real-ip.conf
  sudo nginx -t && sudo systemctl reload nginx
  ```

- Set **SSL/TLS** to **Full (strict)**. **Flexible** sends Cloudflare's
  requests to your server over plain HTTP, which nginx sends back to HTTPS,
  and the browser shows "too many redirects".
- Leave **Always Use HTTPS** off, or the certificate's renewal checks are
  sent to HTTPS too and fail. nginx already sends every page to HTTPS.
- Cloudflare waits at most 100 seconds for an answer and refuses uploads
  over 100 MB on its free plan, which can cut a slow broker sign-in or a
  large Historify upload short.

Cloudflare's **error 521** means Cloudflare reached your server's address and
nothing answered on HTTPS: see
[Troubleshooting](troubleshooting.md#cloudflare-shows-error-521).

## Creating your account and two-factor sign-in

Your OpenAlgo account is created as on OpenAlgo web. When the installer
ends, it says: "Open https://<your domain>/setup now and create your
OpenAlgo account." Open that address, fill in the form (user name, email
and password), then sign in. **Do it right away**: until the account exists,
whoever opens the site first can create it. Once it exists the form is
closed for good, and nobody else can create an account from any browser.
You can also create the account over SSH with `sudo openalgo-ctl setup`.

**Want the form locked until you open it?** Install with `--setup-link`
(or answer yes when the installer asks whether to require a one-time setup
link). The installer then prints a **setup link**, for example
`https://algo.example.com/setup#Vq3...`, and the site takes the form only
from that link. The link works once, and for 7 days at most: keep it to
yourself. The page opened without it says how to get one. Lost it, or it
expired? Over SSH, `sudo openalgo-ctl setup-link` prints a new one (the
old one stops working). The same command locks the form at any time before
the account exists, on a server installed without `--setup-link`.

**Two-factor sign-in (TOTP) is off** until you turn it on, as on OpenAlgo
web and the desktop app. On a server that anyone on the internet can reach,
turning it on is recommended: with it, a leaked password alone does not
open your broker account. To turn it on, open **System**, **Profile**, the
**TOTP** tab:

1. Enter your current password and choose **Turn on two-factor sign-in**.
2. Scan the QR code with an authenticator app (Google Authenticator,
   Microsoft Authenticator, Authy or similar), or type in the key under it.
   The key is shown this once; if you leave the page, start again for a new
   one.
3. Enter the six-digit code the app shows and choose **Confirm and turn
   on**. Nothing changes until that code is right.

From then on every sign-in asks for the password and a fresh code. To turn
it off on Profile, enter your password and a current code. Unlike the
desktop app, the server never shows the key again afterwards, and shows a
new one only after your password, so someone who takes over a signed-in
browser cannot copy it.

**Lost the phone with the app?** Over SSH, run `sudo openalgo-ctl
two-factor off`. It asks for the account's password and turns two-factor
sign-in off; sign in with the password, then turn it on again on Profile
with your new phone.

Then add your broker keys on **Broker Configuration** and log in to your
broker from **Select Broker**, as in the desktop app ([Broker sign-in](brokers.md)).

**Forgot your password?** It cannot be reset in the browser on a server; the
**Forgot password?** page there names the command to run instead. Run `sudo
openalgo-ctl reset` over SSH: your account, settings and history stay. The reset
asks whether to turn on two-factor sign-in with a new authenticator (default
no); remove the old OpenAlgo entry from your authenticator app. After it, sign
in and:

- enter your broker keys again and log in to your broker;
- copy the new API key into your tools;
- give each Flow webhook a new secret and switch it on again, if you used them:
  open **Webhook** in the menu on the workflow's row. Until you do, its alerts
  are refused;
- save your Telegram bot's token again and send the bot `/link` with the new API
  key, pair WhatsApp again, and save the Slack and Discord webhooks again, if
  you used them;
- enter the Agent's model keys again, or connect your ChatGPT plan again, if you
  used the Agent;
- approve your phones and TVs again, if you signed in on any.

## Signing in after every restart

As in the desktop app, your broker keys, API key and two-factor secret are
encrypted with a key that only your password opens. The server never keeps
that key on disk, so **every time OpenAlgo starts, it is locked until you
sign in**. It starts again after:

- a reboot of the server (including one your provider makes for
  maintenance);
- an update with `update.sh`;
- a crash (the service starts again by itself, locked);
- `openalgo-ctl restart`, `backup`, `setup` or `reset`, and a domain change.

Until you sign in:

- the API answers "Sign in to OpenAlgo to use the API" (as when the desktop
  app has just started), so your scripts, Amibroker and Excel get no data
  and place no orders;
- TradingView, GoCharting, Chartink, strategy and Flow webhooks are refused,
  and an alert refused then is not placed later;
- no automation of the Agent runs, whether a time, an event or its webhook
  starts it. A time of the last twelve hours runs once after you sign in;
- the market data feed, AI clients (MCP), Telegram and WhatsApp bots and
  your broker session wait.

When you sign in, everything comes back: your broker session resumes if it
is from today (before 03:00 IST), and the bots you had switched on start.
Strategies and OpenScript runs that were running when the server stopped
are paused, as when the desktop app quits. Check them after a restart.

OpenAlgo cannot message you on Telegram, Slack or Discord while it is
locked: their keys are locked with your password too. It writes one line to
the server's log when it has started and is waiting for you to sign in
("OpenAlgo server started and is waiting for you to sign in ... Sign in at
https://algo.example.com."); see it with `sudo openalgo-ctl logs`. Check
`sudo openalgo-ctl status` before the market opens if the server may have
restarted at night.

`sudo openalgo-ctl status` shows whether an instance is locked or signed
in. Updates run only between 00:30 and 08:00 IST (after MCX closes, before
the market opens) unless you force them, so that they do not lock you out
mid-session.

## The broker redirect URL

In your broker's developer console, set the app's redirect URL to

```text
https://algo.example.com/<broker>/callback
```

for example `https://algo.example.com/zerodha/callback` or
`https://algo.example.com/fyers/callback`. **Broker Configuration** in
OpenAlgo shows the exact address for each broker; copy it from there. It
must match exactly, `https` and all
(Upstox refuses any difference). If you used OpenAlgo web on the same domain,
it is the same address you already registered.

If you [change the domain](../../server/README.md#changing-the-domain),
change the redirect URL at your broker too.

## The SDK, Amibroker and Excel: the base URL and the WebSocket URL

| What | Address |
| --- | --- |
| The app and the REST API (`/api/v1`) | `https://algo.example.com` |
| The market data WebSocket | `wss://algo.example.com/ws` |

These are the addresses OpenAlgo web's server install uses, so tools set up
for a web server on this domain only need the new API key from **System**,
**API Key**.

Python SDK:

```python
from openalgo import api

client = api(
    api_key="your-api-key",
    host="https://algo.example.com",
    ws_url="wss://algo.example.com/ws",
)
print(client.funds())
```

Amibroker, Excel and other tools that ask for a host or base URL take
`https://algo.example.com`. Ports 5000 and 8765 are not reachable from the
internet on a server: nginx is the only way in, on the standard HTTPS port.

## TradingView, GoCharting, Chartink and Flow webhooks

Alerts from TradingView, GoCharting and Chartink reach the server directly
over HTTPS, all day, with your computer off. There is no tunnel to set up.

Copy each address from its page in OpenAlgo, so it is exact:

| Service | Where to copy it | It looks like |
| --- | --- | --- |
| TradingView, strategy alerts | **Automate**, **Platforms**, **TradingView** | `https://algo.example.com/api/v1/placesmartorder` |
| TradingView, line alerts | **Automate**, **Platforms**, **TradingView** | `https://algo.example.com/api/v1/placeorder` |
| GoCharting | **Automate**, **Platforms**, **GoCharting** | `https://algo.example.com/api/v1/placeorder` |
| Chartink | **Automate**, **Platforms**, **Chartink**, the Chartink strategy | `https://algo.example.com/chartink/webhook/<secret>` |
| A strategy | Shown once when you create the strategy, or after **Rotate token** on its **Webhook** tab (**Automate**, **Strategies**) | `https://algo.example.com/strategy/webhook/<secret>` |
| A Flow workflow | **Automate**, **Flow Editor**, the menu at the end of the workflow's row, **Webhook** | `https://algo.example.com/flow/webhook/<token>` |
| An automation of the Agent | Shown once when you add it, or after **Replace address** on its card (**Agent**, **Automations**) | `https://algo.example.com/agent/webhook/<token>` |

Remember that the server must be signed in for an alert to be placed (see
above).

## AI clients (MCP)

On a server every AI client is remote, even one running on the server
itself or connecting straight to the app's own port, so the desktop's
"this computer" exception never applies.

- Turn on **Remote MCP enabled** in **System**, **Admin**, **Remote MCP** (it
  is off by default), and create a token in **System**, **API Key**.
- The client connects to `https://algo.example.com/mcp`.
- It can only read (quotes, holdings, positions, funds) until you also turn
  on **Allow order placement through Remote MCP** on the same page.

Leave Remote MCP off if you do not use an AI client. More in
[Connecting Claude Desktop and Claude Code (MCP)](mcp.md#ai-clients-on-another-computer).

## What is different on a server

- **No ngrok tunnel and no "Allow access from other devices" switch.** They
  are switched off on a server: nginx on your domain is the way in.
- **Server Settings is read-only.** The ports and the bind address come from
  the installer, and the domain changes only with `change-domain.sh`.
- **The account is created on the site's setup form, as on the web**, by
  whoever opens it first while none exists (only with the one-time setup
  link on a server installed with `--setup-link`; or `openalgo-ctl setup`
  over SSH), and a forgotten password is reset only over SSH
  (`openalgo-ctl reset`). Two-factor sign-in is optional, as on the
  desktop, but Profile shows its key only after your password, once.
- **No update notice in the app.** Update with `update.sh` outside market
  hours ([Updating](../../server/README.md#updating)). **Check for Updates** in
  the account menu (your initial, top right) only shows you that command; it
  installs nothing.
- **OpenScript live runs** use the same engine as the chart and the
  backtest, run inside the server with no browser. Each run has limits: if
  it needs more memory than one strategy may use (256 MB), if loading it
  and replaying its history takes more than 120 seconds, or if one bar takes
  more than 5 seconds, OpenAlgo stops that run and says why, and the others
  carry on ([Troubleshooting](troubleshooting.md#a-strategy-was-stopped-for-memory-or-a-slow-bar)).
  A server runs at most five strategies at once: a sixth is refused with a
  message, and one refused at its scheduled time raises an alert on the
  Health page.
- **The server looks after its own security updates.** The installer turns
  on automatic security updates (security fixes only), tightens the
  kernel's network settings and caps the system journal at 1 GB. The
  server never reboots by itself, and an update never restarts OpenAlgo,
  so it never locks in the middle of a session; when an update needs a
  reboot, reboot outside market hours and sign in again. Your SSH settings
  are not changed (see [The security defaults](../../server/README.md#the-security-defaults-and-why)).
- **Market times are IST** whatever time zone the server's clock uses.
- **The restart notice is a log line**, not a Telegram, Slack or Discord
  message (see [Signing in after every restart](#signing-in-after-every-restart)).
- **One trader per instance**, one broker logged in at a time, sandbox mode,
  Semi-Auto and the Action Center work exactly as on the desktop. Several
  traders share a server with one instance each, each on their own domain
  ([Several traders on one server](../../server/README.md#several-traders-on-one-server)).
