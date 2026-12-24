# OpenAlgo on your own Linux server

From version 1.0.14, OpenAlgo Desktop also comes as `openalgo-server`: the
same app built without a window, for a Linux server you rent or own. You open
it in a browser on your own domain over HTTPS, as with OpenAlgo web's server
install, and it keeps running with your computer switched off. TradingView,
Chartink and GoCharting alerts reach it directly, with no tunnel.

It is still one trader per instance, with one broker logged in at a time. A
server can hold several instances, one per trader, each with its own domain,
login and data.

There are two ways to install it. Both put nginx with a Let's Encrypt
certificate in front of OpenAlgo, close every port but SSH, HTTP and
HTTPS, and turn on automatic security updates; SSH is left as it is.

| | Native (`install.sh`) | Docker (`install-docker.sh`) |
| --- | --- | --- |
| What runs | The `openalgo-server` package, as a systemd service per trader | The signed image `ghcr.io/marketcalls/openalgo-server`, a container per trader |
| Systems | Ubuntu 22.04 or newer, Debian 12 or newer (tested on Ubuntu 22.04 and 24.04, Debian 12 and 13) | The same; older Ubuntu and Debian releases with a warning |
| Processors | x64 (amd64) and ARM64 | x64 (amd64) and ARM64 |
| Several traders | `install-multi.sh` | `install-docker.sh` once per domain |

On your own Windows or macOS computer, use the desktop app instead.

- [What you need](#what-you-need)
- [Install natively](#install-natively)
- [Several traders on one server](#several-traders-on-one-server)
- [Install with Docker](#install-with-docker)
- [The first sign-in](#the-first-sign-in)
- [Managing instances: openalgo-ctl](#managing-instances-openalgo-ctl)
- [Updating](#updating)
- [Going back to an earlier version](#going-back-to-an-earlier-version)
- [Changing the domain](#changing-the-domain)
- [Backups](#backups)
- [Your login: setup, two-factor sign-in and a forgotten password](#your-login-setup-two-factor-sign-in-and-a-forgotten-password)
- [Checking the image's signature with cosign](#checking-the-images-signature-with-cosign)
- [The security defaults, and why](#the-security-defaults-and-why)
- [Where things live](#where-things-live)
- [Removing OpenAlgo from the server](#removing-openalgo-from-the-server)

Using it once it is installed (the broker redirect URL, the SDK and
WebSocket addresses, webhooks, Cloudflare, signing in after a restart) is in
the user guide: [Running OpenAlgo on your own server](../docs/user/own-server.md).
Problems: [Troubleshooting, on your own server](../docs/user/troubleshooting.md#on-your-own-server).

## What you need

- **A server** running Ubuntu 22.04 or newer or Debian 12 or newer, on x64
  or ARM64, and an SSH login that may use `sudo`. CI installs on Ubuntu
  22.04 and 24.04 and Debian 12 and 13; a newer release, interim ones such
  as 26.10 included, gets a note and installs. Debian testing and unstable
  are refused natively (they have no version number). A server with less
  than 2 GB of memory gets a 3 GB swap file from the installer.
- **A domain or subdomain** for OpenAlgo, for example `algo.example.com`,
  whose DNS record (an `A` record, and `AAAA` if the server has IPv6) points
  at the server's public address **before** you run the installer: Let's
  Encrypt checks it. If your domain is on Cloudflare, set the record to "DNS
  only" for the install (see
  [DNS and Cloudflare](../docs/user/own-server.md#dns-and-cloudflare)).
- **Ports 22, 80 and 443 open** in your cloud provider's firewall (on AWS,
  Oracle Cloud, Google Cloud and Azure it is called a security group or
  network rule). The installer sets up the firewall on the server itself.
- **Nothing else on ports 80 and 443.** If another web server or a hosting
  panel holds them, the installer stops before changing anything and names
  that program.

## Install natively

```bash
wget https://raw.githubusercontent.com/marketcalls/openalgo-desktop/master/server/install/install.sh
chmod +x install.sh
sudo ./install.sh
```

What the script downloads besides itself comes from the release it installs
(the latest, or the one `--version` names), never from newer, unreleased
code; when that release needs an earlier form of the script, it runs the
release's own copy and says so.

It asks every question first; after them it runs on its own. Your
OpenAlgo account is created as on OpenAlgo web: when the installer ends,
open `https://<your domain>/setup` and fill in the form (see
[Create your account](#create-your-account)).

1. **Your domain**, for example `algo.example.com`.
2. **An email address for Let's Encrypt**, the contact of the server's
   Let's Encrypt account; Let's Encrypt's notices about the account go
   there. Press Enter for `admin@` your registered domain. Not asked again
   once the server has a Let's Encrypt account (`sudo certbot show_account`
   shows its address; `sudo certbot update_account --email <address>`
   changes it).
3. **Whether to switch the server's time zone to IST** (Asia/Kolkata), when
   it is not already. OpenAlgo keeps market times in IST whatever the
   server's zone; IST only makes the logs easier to read.
4. **Whether to require a one-time setup link** to create your OpenAlgo
   account. The default is no: the site shows its setup form to whoever
   opens it first, as OpenAlgo web does, so you open it as soon as the
   installer ends. Yes (or `--setup-link`) makes the site take the form
   only with a link the installer prints at the end. Not asked with
   `--yes`, `--setup-link` or the `--admin-*` options.
5. **Whether to turn on fail2ban** for SSH logins: 5 failed logins in 10
   minutes block the address for an hour. The address you run the
   installer from and the server itself are never blocked. The default is
   no. If you say yes, it then asks **whether fail2ban should also watch
   OpenAlgo's sign-in** (10 wrong passwords or authenticator codes in 10
   minutes block the address from HTTP and HTTPS for an hour; SSH stays
   open to it). The default is no. A yes is not applied when your domain goes
   through Cloudflare's proxy (the orange cloud) and its OpenAlgo site does
   not read the visitor's address from Cloudflare
   (`sudo openalgo-ctl cloudflare on`): nginx then sees Cloudflare's addresses
   and no visitor's. The installer looks at this later, when it sets up
   fail2ban, and then says "fail2ban does not watch OpenAlgo's sign-in: ..."
   and why; SSH logins are still watched. Cloudflare's addresses are
   never blocked at the sign-in, also when you move a domain behind
   Cloudflare later: blocking one would block every visitor. So fail2ban does
   not stop guesses sent through Cloudflare's network, also where your domain
   does not use Cloudflare; OpenAlgo's own sign-in limits slow them down.
   Answer no if
   any other proxy or CDN sits in front of the
   server. The proxies a site reads the visitor from are never blocked;
   a site that trusts too wide a network as its proxy (wider than /8, or
   /16 for IPv6), or real_ip set in any nginx file other than the
   OpenAlgo sites' own, keeps this off.
6. **Only when root can sign in to SSH with a password and already has an
   SSH key:** whether to turn off root's password sign-in, so root signs in
   with its key only. The default is no, and nothing else about SSH is
   changed: you can keep signing in with a password. Not asked with `--yes`.

Then it:

1. Installs nginx, certbot, the `ufw` firewall and a few tools from your
   system's packages.
2. Downloads `openalgo-server_<version>_<amd64 or arm64>.deb` from the
   latest [release](https://github.com/marketcalls/openalgo-desktop/releases/latest),
   checks it against the release's `SHA256SUMS.txt`, then checks with a
   pinned copy of `cosign` that OpenAlgo's own release workflow signed it
   (it refuses the package otherwise), and installs it. The
   package adds the system user `openalgo`, the service `openalgo@.service`
   and the `openalgo-ctl` command.
3. Creates the instance `main`: the app on ports 5000 and 8765 of
   `127.0.0.1` (or the next free pair, such as 5001 and 8766, when another
   program uses them), its data in `/var/lib/openalgo/main`, and its public
   addresses `https://<your domain>` and `wss://<your domain>/ws`.
4. Lets in only SSH, HTTP and HTTPS (and the port SSH listens on, if you
   moved it from 22), before the certificate: Let's Encrypt checks your
   domain over HTTP, and many server images come with the firewall on and
   only SSH let in.
5. Gets a certificate for your domain from Let's Encrypt and writes the
   nginx site: HTTP goes to HTTPS, and a request for the server's IP address
   or any other name is closed without an answer. If Let's Encrypt cannot
   reach the server, the installer stops and says so; fix the DNS or your
   provider's firewall and run it again: it carries on.
6. Hardens the server itself (see [The security defaults](#the-security-defaults-and-why)):
   security updates install automatically every day (security fixes only;
   the server never reboots by itself, and an update never restarts
   OpenAlgo or Docker), the kernel's network settings are tightened, and
   the system journal keeps at most 1 GB.
7. Starts `openalgo@main` and waits until it answers.

It ends with what you need next:

```text
OpenAlgo for algo.example.com is running.
  Open:                  https://algo.example.com
  Broker redirect URL:   https://algo.example.com/<broker>/callback (for example https://algo.example.com/zerodha/callback)
  SDK and API base URL:  https://algo.example.com   feed: wss://algo.example.com/ws
  Manage it:             sudo openalgo-ctl status|logs|restart|backup|setup-link|two-factor|reset main
After every restart of the server, sign in again: until then the API, webhooks and bots wait.

Open https://algo.example.com/setup now and create your OpenAlgo account. Until you do, anyone who opens the site can create it.
```

### Create your account

**Open `https://<your domain>/setup` as soon as the installer ends** and
fill in the form: your user name, email and password. Then sign in. This is
the same first-run form as OpenAlgo web, and the same rule applies: until
the account exists, **whoever opens the site first can create it**. A new
domain is rarely found within minutes, but do not leave a fresh site
without its account. Once the account exists, the form is closed for good:
nobody else can create one, from any browser.

**Want the form locked from the start?** Install with `--setup-link` (or
answer yes to its question). The installer then makes a one-time link
before the site goes live and prints it at the end:

```text
Open this link in your browser to create your OpenAlgo account:

  https://algo.example.com/setup#Vq3...

Until the account exists, the setup page asks for this link. It works once, until the account exists, for 7 days.
```

Without the link the site shows "Open your setup link" instead of the
form. The link works once and only for 7 days; keep it to yourself. Lost
it, or it expired? `sudo openalgo-ctl setup-link` prints a new one (the
old one stops working). The installer does not keep it in its log. On a
server installed without `--setup-link`, the same command locks the form
at any time before the account exists and prints a link.

**Two-factor sign-in is off** until you turn it on, as on OpenAlgo web and
the desktop app. For a server on the internet it is recommended: in
**System**, **Profile**, the **TOTP** tab, enter your password, scan the QR code with an
authenticator app (Google Authenticator, Microsoft Authenticator, Authy or
similar) and type the code it shows. From then on every sign-in asks for a
code from the app. Lost your phone? See
[Your login](#your-login-setup-two-factor-sign-in-and-a-forgotten-password).

Each run writes a log to `/var/log/openalgo-install/`. Running the installer
again changes nothing that is already in place and says "Nothing changed:
this server was already set up this way." To move to a newer version, use
[update.sh](#updating), not the installer.

**Options**, for unattended runs and special cases:

| Option | What it does |
| --- | --- |
| `--domain <name>` | The domain, instead of asking |
| `--email <address>` | The email address for Let's Encrypt, instead of asking. Without it and without a terminal (or with `--yes`): `admin@` your registered domain (`admin@example.com` for `algo.example.com`) |
| `--version <x.y.z>` | A release other than the latest |
| `--yes` | Answer every question with its default (switch to IST: yes; a setup link: no; fail2ban: no; the Let's Encrypt address: `admin@` your domain); the SSH question is not asked |
| `--deb <file>` | Install this package file instead of downloading one. Its signature, `<file>.sigstore.json` from the same release, must be beside it |
| `--no-tls` | A self-signed certificate instead of Let's Encrypt. For tests only: browsers and your tools will not trust it |
| `--skip-verify` | Do not check the package's signature (the installer warns and its log records it). Needed only for a package you built yourself |
| `--setup-link` | The site takes its setup form only with a one-time setup link, made before the site goes live and printed at the end (see [Create your account](#create-your-account)) |
| `--admin-user <name>` `--admin-email <address>` | Create the account during the install (two-factor sign-in off), with the password from one of the next two options, so the site never shows its setup form |
| `--admin-password-file <file>` | The account's password, from a file that belongs to root and that only root can read (`chmod 600`); refused otherwise |
| `--admin-password-stdin` | The account's password, one line on standard input |

The password is never a command-line value or an environment variable, so
it cannot show up in the process list or your shell history, and it never
goes into the install log. A fully unattended install, for example:

```bash
printf '%s' "$PW" | sudo ./install.sh --domain algo.example.com --email you@example.com \
    --admin-user trader --admin-email you@example.com --admin-password-stdin --yes
```

Run again on a server whose account exists, the installer leaves the
account as it is and says so. If the account cannot be created (or, with
`--setup-link`, the link cannot be made), the installer stops and leaves
OpenAlgo stopped, and switched off so neither a reboot, `openalgo-ctl
restart` nor `update.sh` starts it, rather than serve the open setup
form; fix the cause it names and run it again with the same options,
which starts it again. (To serve the open form instead, lift what the
installer names, usually by deleting `/etc/openalgo/offline/<instance>`;
if that file could not be written, the unit is masked instead (`sudo
systemctl unmask openalgo@<instance>`), or for Docker the instance has
its own `/opt/openalgo-server/<instance>/.offline`. Then run the installer
without those options.)

## Several traders on one server

```bash
wget https://raw.githubusercontent.com/marketcalls/openalgo-desktop/master/server/install/install-multi.sh
chmod +x install-multi.sh
sudo ./install-multi.sh
```

It asks how many instances, then a short name (lowercase letters, digits and
dashes, for example `trader1`) and a domain for each. Each trader then
creates their account on their own site's setup form; until they do,
whoever opens that site first can. With `--setup-link` (or yes to its
question) it ends by printing each new instance's setup link instead: send
each trader their own. Give the instances on the command line:

```bash
sudo ./install-multi.sh --site trader1=t1.example.com --site trader2=t2.example.com
```

Each instance is its own service `openalgo@<name>`, with its data in
`/var/lib/openalgo/<name>`, its own pair of ports (5000 and 8765, 5001 and
8766, and so on, all on `127.0.0.1`), its own certificate and its own login.
Each trader opens only their own domain: instances are never reached by port,
so their sign-ins never meet.

To add a trader later, run `install-multi.sh` again with only the new
`--site`; the instances already there are left as they are. The options
`--email`, `--version`, `--yes`, `--deb`, `--no-tls`, `--skip-verify`
and `--setup-link` work as for `install.sh`. All native instances on a server share the one
`openalgo-server` package, so they move to a new version together.

## Install with Docker

```bash
wget https://raw.githubusercontent.com/marketcalls/openalgo-desktop/master/server/install/install-docker.sh
chmod +x install-docker.sh
sudo ./install-docker.sh
```

It asks the same questions as `install.sh` (all of them first), puts the
same nginx site, certificate and firewall in front, hardens the server the
same way (security updates, kernel settings, the journal's cap) and ends
the same way: open `https://<your domain>/setup` and create your account,
or, with `--setup-link`, the one-time setup link the form then needs. It
takes the same `--admin-*` options. In place of the package it:

1. Installs a pinned copy of `cosign`, checked by its SHA-256, at
   `/usr/local/lib/openalgo-server/cosign`, apart from any cosign the server
   already has.
2. Installs Docker from Docker's own apt repository if it is missing,
   checking Docker's signing key against its published fingerprint.
3. Pulls `ghcr.io/marketcalls/openalgo-server:<latest version>` and uses it
   only if cosign confirms that OpenAlgo's own release workflow signed it
   (see [Checking the image's signature](#checking-the-images-signature-with-cosign)).
   The image is then pinned by its digest, so it cannot change under you.
4. Names the instance after its domain, with dashes for dots
   (`algo-example-com` for `algo.example.com`), and writes
   `/opt/openalgo-server/<instance>/docker-compose.yaml` from the
   [reference compose file](../docker-compose.yaml) with the next free ports
   (5000 and 8765 for the first instance, published on `127.0.0.1` only) and
   its own Docker network (`172.30.0.0/24` for the first, `172.30.1.0/24` for
   the second, and so on).
5. Writes the instance's proxy secret (below) and sets its public addresses,
   with the container stopped (`docker compose run`).
6. Starts the container and waits until Docker reports it healthy.

For a second trader on the same server, run `install-docker.sh` again with
their domain. `openalgo-ctl` is installed as `/usr/local/bin/openalgo-ctl`
when the native package is not on the server.

**Options:** `--domain`, `--email`, `--version`, `--yes` and `--no-tls` as
for `install.sh`, and:

| Option | What it does |
| --- | --- |
| `--image <ref>` | Use this image, already on the server, instead of pulling one. It must have been pulled from `ghcr.io/marketcalls/openalgo-server`, so its signature can be checked |
| `--skip-verify` | Do not check the signatures of the image and of the package its nginx and compose files come from. Prints a warning and records it in the install log. Only for an image you built or checked yourself |

**Your own changes** to an instance (more memory, for example) go in a file
`docker-compose.override.yaml` beside its `docker-compose.yaml`, which Docker
Compose reads with it; the installer and `update.sh` rewrite the main file.

```yaml
services:
  openalgo-server:
    mem_limit: 4g
```

Then `sudo openalgo-ctl restart <instance>`. Never add `privileged`, the
Docker socket, or `seccomp` or `apparmor` set to `unconfined`.

**Without the installer** (another distribution, or trying it on Docker
Desktop), the [reference compose file](../docker-compose.yaml) runs as it is.
The app reads no environment variable and no `.env` file; its settings are
set with the container stopped. It needs the proxy's secret beside the
compose file first (it refuses to start without it):

```bash
wget https://raw.githubusercontent.com/marketcalls/openalgo-desktop/master/docker-compose.yaml
openssl rand -hex 32 > proxy-secret
sudo chown 1000:1000 proxy-secret && sudo chmod 0400 proxy-secret
docker compose run --rm openalgo-server config --data /data set host_server https://algo.example.com
docker compose run --rm openalgo-server config --data /data set websocket_url wss://algo.example.com/ws
docker compose run --rm openalgo-server setup --data /data
docker compose up -d
```

The app is then on `127.0.0.1:5000` and the feed on `127.0.0.1:8765`, with
no HTTPS. Put your own reverse proxy with TLS in front (the installers' nginx
site, [server/nginx/openalgo.conf.template](nginx/openalgo.conf.template), is
a model). See [Your own reverse proxy](#your-own-reverse-proxy) for what it
must do.

### Your own reverse proxy

OpenAlgo reads a visitor's address from one header, and only on a
connection from the one address given as `--trusted-proxy` (the systemd
unit passes `127.0.0.1`; the compose file passes the compose network's
gateway, `172.30.0.1`, since Docker's published ports reach the container
from there) **that also carries the instance's proxy secret**. Any other
request, from any address, is one anonymous remote caller: its headers are
ignored, and it is never treated as the server's own trader. So a proxy of
your own must:

- **Send the secret.** `X-OpenAlgo-Proxy-Secret` with the value of the file
  `--proxy-secret-file` names (natively
  `/etc/openalgo/proxy/<instance>.secret`; in Docker the `proxy-secret` file
  beside the compose file), set by the proxy on every request so a client's
  own copy is replaced. The installers' site includes
  `/etc/openalgo/proxy/<instance>.nginx`, which holds that line. Keep the
  secret readable by root only (and, for Docker, by the container's user
  1000); anyone who has it can name any visitor address.

- **Overwrite the header, never append to it.** `--client-ip-header
  x-real-ip` (the default, as the installers' nginx site sends) reads
  `X-Real-IP`, which the proxy sets to the address that connected to it
  (`proxy_set_header X-Real-IP $remote_addr;`). With `--client-ip-header
  x-forwarded-for`, OpenAlgo reads the last `X-Forwarded-For` entry, the
  one your proxy appended. A proxy that passes a visitor's own header on
  lets anyone pick the address their limits and bans count against.
- **Be the only way to the app.** Keep the app's ports on `127.0.0.1` (the
  systemd unit and the compose file do) and closed in the firewall. A
  program on the server that connects to the app's port directly (in
  Docker, from the gateway) is not the proxy without the secret.
- **Pass `Host` and `X-Forwarded-Proto: https`** as the installers' site
  does: OpenAlgo answers only its own domain, and marks the session cookie
  `Secure` and sends HSTS only on https.

**Cloudflare.** With the domain's record **Proxied** (orange cloud), every
request reaches nginx from a Cloudflare address, so limits, sign-in attempts
and bans count Cloudflare's addresses. Use **DNS only** (grey cloud), or
`sudo openalgo-ctl cloudflare on <instance>` (off by default): that
instance's site then takes the visitor's address from `CF-Connecting-IP`, on
requests from [Cloudflare's published
ranges](https://www.cloudflare.com/ips/) and from no other address. The list
comes from Cloudflare, is refused when it is not plausibly Cloudflare's, and
is read again by every `update.sh` and by running the command again; a list
that cannot be read leaves the one in place. The command refuses while the
record is **DNS only**, because anyone with a Cloudflare account could then
name any address as theirs. If the record goes back to that, turn it off:
`sudo openalgo-ctl cloudflare off <instance>`; `status` and `update.sh`
remind you. The same list keeps fail2ban's sign-in jail, if you turned that
on, from blocking Cloudflare, whether or not this command was ever run. The
domain's other Cloudflare
settings are in the user guide
([DNS and Cloudflare](../docs/user/own-server.md#dns-and-cloudflare)).

## The first sign-in

1. In your broker's developer console, set the redirect URL to
   `https://<your domain>/<broker>/callback`, for example
   `https://algo.example.com/zerodha/callback`. **Broker Configuration**
   shows the exact address for each broker.
2. Open `https://<your domain>` and sign in with the login you created on
   the setup form. If you turned on two-factor sign-in, type the code your
   authenticator app shows too; nothing opens until it is right.
3. Enter your broker keys on **Broker Configuration** and log in to your
   broker from **Select Broker**, as in the desktop app.

**After every restart, sign in again.** A reboot, an update, a crash, or
`openalgo-ctl restart` leaves OpenAlgo locked: your broker keys and API key
stay encrypted with your password until you sign in. Until then the API
answers "Sign in to OpenAlgo to use the API", and webhooks and bots wait.
OpenAlgo cannot send a Telegram, Slack or Discord message while locked
(their keys are locked too); it writes one line to its log instead ("...
waiting for you to sign in ... Sign in at https://<your domain>.", in
`sudo openalgo-ctl logs`). More in the user guide:
[Signing in after every restart](../docs/user/own-server.md#signing-in-after-every-restart).

## Managing instances: openalgo-ctl

`openalgo-ctl` manages every instance on the server, native and Docker
alike. Run it with `sudo`. The instance name may be left out when the server
has only one.

| Command | What it does |
| --- | --- |
| `sudo openalgo-ctl list` | Every instance: its kind (native or Docker), domain, ports and whether it runs |
| `sudo openalgo-ctl status [instance]` | Whether it runs, and whether it is locked or signed in. Without a name on a server with several, all of them |
| `sudo openalgo-ctl logs [instance]` | The last 200 lines of its log, and new lines as they come when run in a terminal (Ctrl+C to leave) |
| `sudo openalgo-ctl restart [instance]` | Stop and start it. You sign in again afterwards |
| `sudo openalgo-ctl backup [instance]` | Stop it, copy its data folder to `/var/backups/openalgo/<instance>/<date>_<time>`, start it again |
| `sudo openalgo-ctl setup-link [instance]` | Lock the setup form behind a one-time link and print the link (a new one replaces the last). Only while there is no account |
| `sudo openalgo-ctl setup [instance]` | Create the OpenAlgo account here, over SSH, instead of on the site; on an account without two-factor sign-in, offers to turn it on |
| `sudo openalgo-ctl two-factor off [instance]` | Turn two-factor sign-in off after the account's password, for a lost phone. `two-factor on` turns it on with a QR code in the terminal |
| `sudo openalgo-ctl cloudflare on [instance]` | For a domain behind Cloudflare's proxy: limits and bans count your visitors, not Cloudflare. `cloudflare off` turns it off; do that when the domain no longer goes through the proxy ([Cloudflare](#your-own-reverse-proxy)) |
| `sudo openalgo-ctl reset [instance]` | Start fresh after a forgotten password (see [below](#your-login-setup-two-factor-sign-in-and-a-forgotten-password)) |

`restart`, `backup`, `setup`, `two-factor` and `reset` stop a running
instance, so they ask first; `setup-link` does not. The log of a native instance is also in the system journal
(`sudo journalctl -u openalgo@main`); a Docker instance's in
`docker compose logs`, run in its folder.

## Updating

OpenAlgo on a server does not update itself, and installing a new `.deb`
with `apt` does not restart running instances. Use `update.sh`, which updates
every instance on the server, native and Docker:

```bash
wget -O update.sh https://raw.githubusercontent.com/marketcalls/openalgo-desktop/master/server/install/update.sh
chmod +x update.sh
sudo ./update.sh
```

Download it again for each update, with `-O`: without it `wget` keeps an
earlier `update.sh` and saves the new one as `update.sh.1`.

1. It finds every instance.
2. It runs only between 00:30 and 08:00 IST, because an update restarts
   OpenAlgo, which then waits for you to sign in: after MCX's evening
   session (to 23:55) and before the morning's pre-open. `--force` runs it
   anyway. Crypto trades around the clock, so stop crypto strategies
   yourself before updating.
3. It refuses a version older than the installed one, before stopping
   anything: it only moves forward (see
   [Going back to an earlier version](#going-back-to-an-earlier-version)).
4. It gives every instance its proxy secret, the key nginx proves itself to
   OpenAlgo with (one is made if it is missing), and stops each
   instance and copies its data folder to
   `/var/backups/openalgo/<instance>/<date>_<time>_update`.
5. It installs the new package, which it uses only if cosign verifies the
   OpenAlgo release workflow's signature, or pulls the new image by digest,
   which it uses only if cosign verifies its signature and the image is the
   version asked for.
6. It starts each instance (the new version upgrades the data as it opens
   it) and waits until it answers, then deletes the copy: it holds your
   keys as they were, so it is kept only while the update needs it.
7. **What does not come up is rolled back**: the previous package or image
   and the backed-up data are put back and started again, and it says so.
   The copy is deleted once the old version answers; only when neither
   version comes up is it kept, and the message names it.
   Native instances share the package, so if one does not come up, all of
   them go back together. Each Docker instance moves on its own.
8. Once an instance runs the new version, it brings the server's own files
   to that version: the settings nginx's OpenAlgo sites share and, on a
   Docker host, `openalgo-ctl` and the files it uses, from the release's
   package, checked by cosign as in step 5 (fetched before anything stops,
   so without them nothing is updated). If one cannot be written, or nginx
   refuses it, the earlier ones go back and it says so.
9. On a Docker host it removes the images of earlier releases, which would
   otherwise fill the disk. Each instance's image and the one it ran before
   are kept, and so is any image a container uses or that you built or
   tagged yourself.

Then sign in again on each instance.

| Option | What it does |
| --- | --- |
| `--version <x.y.z>` | A given release instead of the latest; not older than the installed one |
| `--force` | Run outside the update window (00:30 to 08:00 IST) |
| `--deb <file>` | Install this package file (its signature, `<file>.sigstore.json` from the same release, beside it) |
| `--image <ref>` | Use this image, already on the server; not older than the running one (by its version label). `openalgo-ctl` and the nginx files come from the release it is of, or from `--version` |
| `--skip-verify` | Do not check the signatures of the package and the image (warns, and the log records it) |

## Going back to an earlier version

The data folder records the version that last opened it, and an older
version refuses data a newer one has opened, because it could damage data in
the newer format. So `update.sh` only moves forward: `update.sh --version
<older>` (or `--deb` with an older package, or `--image` with an older
image) says so and changes nothing. An image without a version label, one
you built yourself, cannot be compared and is not refused.

To go back, put back a backup made with `openalgo-ctl backup` before the
update (`update.sh` deletes its own copy once the update succeeds),
together with the older version. Everything that happened since that backup
(orders recorded, settings changed) is lost, so take a backup of the current
state first. Only the newest five backups are kept, so if you already have
five, copy the one you want somewhere else before you take another: a new
backup removes the oldest.

**Native**, for the instance `main` (repeat the data steps for each instance):

```bash
sudo openalgo-ctl backup main                  # the current state, just in case
sudo systemctl stop openalgo@main
ls /var/backups/openalgo/main/                 # pick the copy you made before the update
sudo find /var/lib/openalgo/main -mindepth 1 -delete
sudo cp -a /var/backups/openalgo/main/20261221_013512/. /var/lib/openalgo/main/
ls /var/cache/openalgo-server/                 # the package files update.sh kept
sudo apt-get install --allow-downgrades /var/cache/openalgo-server/openalgo-server_1.0.14_amd64.deb
sudo systemctl start openalgo@main
```

**Docker**, for the instance `algo-example-com`:

```bash
sudo openalgo-ctl backup algo-example-com      # the current state, just in case
cd /opt/openalgo-server/algo-example-com
sudo docker compose stop
sudo grep -h 'Updating algo-example-com' /var/log/openalgo-install/update_*.log   # the old image, before "to"
data=$(sudo docker volume inspect -f '{{.Mountpoint}}' openalgo-algo-example-com_openalgo_data)
sudo find "$data" -mindepth 1 -delete
sudo cp -a /var/backups/openalgo/algo-example-com/20261221_013512/. "$data"/
sudo sed -i 's|^    image: .*|    image: <the old image, as the log names it>|' docker-compose.yaml
sudo docker compose up -d
```

`update.sh` keeps the image each instance ran before its last update, so the
old image is still on the server; Docker downloads any other again.

Then sign in again.

## Changing the domain

Point the new domain's DNS at the server first, then:

```bash
wget -O change-domain.sh https://raw.githubusercontent.com/marketcalls/openalgo-desktop/master/server/install/change-domain.sh
chmod +x change-domain.sh
sudo ./change-domain.sh main --domain new.example.com
```

It runs only between 00:30 and 08:00 IST, as `update.sh` does, because it
restarts OpenAlgo; `--force` runs it at any time. In order, it:

1. gets a certificate for the new domain; if that fails, nothing has
   changed and OpenAlgo was not stopped;
2. keeps a copy of the old nginx site
   (`/etc/nginx/sites-available/openalgo-<instance>.<old domain>.bak`; a copy
   already there is never written over, a different one gets its date);
3. stops the instance, sets its addresses to the new domain, writes the site
   for the new domain, and starts it again.

**If a step fails, the old domain is put back**: its addresses, its site and
the instance running again, and the script says so. The same happens after
Ctrl+C or a lost SSH session. Should something not go back (a full disk, for
example), it is named, and the same command finishes the move later, or
`--domain` with the old domain goes back. After a power failure in the middle,
do the same. That also repairs a server on which 1.0.14's script moved nginx
and then stopped.

Sign in again, then change:

- the redirect URL in your broker's developer console, to
  `https://new.example.com/<broker>/callback`;
- the base URL in your SDK scripts, Amibroker and Excel, and the WebSocket
  URL;
- your TradingView, GoCharting and Chartink alerts, and any Flow webhook you
  gave out.

A Docker instance keeps its name (taken from its first domain) and its
folder. The old certificate stays on the server; once nothing uses the old
domain, `sudo certbot delete --cert-name old.example.com` removes it.
Options: `--email`, `--yes`, `--force`.

## Backups

`sudo openalgo-ctl backup [instance]` stops the instance, copies its whole
data folder to `/var/backups/openalgo/<instance>/<date>_<time>` and starts it
again (sign in afterwards). If the copy cannot be made, on a full disk for
example, the incomplete copy is removed and the instance is started again.
`update.sh` makes the same copy before every
update and deletes it once the update has succeeded (or rolled back), so
run `openalgo-ctl backup` first if you want one to keep.

- The copy holds everything: your account, settings, strategies, order
  history, sandbox data, Historify data and the encrypted keys. Broker keys
  and the API key in it stay locked with your password, but treat the copy as
  private.
- The folder is readable by root only. Copy backups off the server from time
  to time, for example:

  ```bash
  sudo tar -C /var/backups/openalgo -czf /root/openalgo-main-backup.tar.gz main/20261221_013512
  ```

  then fetch `/root/openalgo-main-backup.tar.gz` with `scp` and delete it on
  the server.
- The newest 5 backups of each instance are kept: each new one from
  `openalgo-ctl backup` removes the oldest beyond 5 and says so. Copy off
  the server any you want to keep longer.
- `sudo openalgo-ctl reset` removes every backup of the instance once the
  reset succeeds: they hold the keys and secrets the reset dropped, which
  the old password still opens. (Running `openalgo-server reset` yourself
  leaves `/var/backups` as it is; remove them with
  `sudo rm -r /var/backups/openalgo/<instance>`.)
- **To restore** a backup of the same version, follow the data steps of
  [Going back to an earlier version](#going-back-to-an-earlier-version) and
  skip the package or image step.

## Your login: setup, two-factor sign-in and a forgotten password

On the server, the account is created on the site's setup form, as on
OpenAlgo web, by whoever opens it first while no account exists; with a
setup link, only by whoever holds the link; or over SSH. Once it exists
nobody can create another, and it is reset only over SSH, so nobody who
finds your domain can reset your password from a browser.

- **`sudo openalgo-ctl setup-link [instance]`** locks the setup form
  behind a one-time link and prints it, or prints a new one when you lost
  the installer's or it expired (after 7 days). The last link stops
  working. Once the account exists it makes none. The instance asks for
  the link while its data folder holds the file `setup-link`; deleting
  that file before the account exists opens the form again (on a native
  instance: `sudo rm /var/lib/openalgo/<instance>/setup-link`).
- **`sudo openalgo-ctl setup [instance]`** creates the account over SSH
  instead (user name, email and password), then asks whether to turn on
  two-factor sign-in (default no). On an account without two-factor
  sign-in, it offers to turn it on.
- **Two-factor sign-in** is off unless you turn it on; it is recommended
  for a server on the internet. Turn it on in **System**, **Profile**, **TOTP** tab:
  enter your password, scan the QR code with an authenticator app and type
  the code it shows. The key is shown once, only after your password; a
  new one each time you start. To turn it off there, enter your password
  and a current code.
- **Lost the phone with the authenticator app?** Over SSH, run
  `sudo openalgo-ctl two-factor off [instance]`. It asks for the account's
  password and turns two-factor sign-in off; sign in with the password,
  then turn it on again on Profile with the new phone (and remove the old
  OpenAlgo entry from the app if you still have it).
- **`sudo openalgo-ctl reset [instance]`**, after a forgotten password, does
  what **Forgot password** does in the desktop app: you confirm by typing,
  choose a new password, and your account, settings, strategies and history
  stay. It asks whether to turn on two-factor sign-in with a new
  authenticator (default no; remove the old OpenAlgo entry from the app).
  Your broker keys and the other saved secrets (the Telegram bot's token, the
  WhatsApp pairing, the Slack and Discord webhooks, the Agent's model keys) are
  added again after you sign in, and every signed-in browser and device is
  signed out, because nothing locked with the old password can be opened
  without it. **Every Flow webhook is switched off and its alerts are refused**
  until you open **Webhook** in the menu on the workflow's row, switch it on and
  put its new secret into TradingView or Chartink.
  Copy the new API key into your tools afterwards, and send your Telegram bot
  `/link` again with it.

`setup`, `two-factor` and `reset` stop the instance while they run and
start it again afterwards.

## Checking the image's signature with cosign

Every image OpenAlgo publishes is signed with
[cosign](https://github.com/sigstore/cosign) by its GitHub release workflow,
with no key to leak (keyless signing), and comes with an SBOM and build
provenance. `install-docker.sh` and `update.sh` check the signature for you
with a pinned cosign and refuse an image that does not pass; nothing is
changed then. To check an image yourself:

```bash
cosign verify \
  --certificate-identity-regexp '^https://github\.com/marketcalls/openalgo-desktop/\.github/workflows/server\.yml@refs/heads/master$' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com \
  ghcr.io/marketcalls/openalgo-server:1.0.14
```

A good signature prints the verified claims; anything else is an error.
The release notes list each image's digest. Tags: `1.0.14` (a release),
`1.0` (the newest 1.0.x) and `latest` (the newest release), which move when
a release is published, and `edge` (the newest build of the main branch, for
testing only).

`--skip-verify` is the only way past the check. Use it only for an image you
built yourself (`docker build -t openalgo-server .` in this repository, then
`install-docker.sh --image openalgo-server --skip-verify`).

The `.deb` is signed the same way, by the release workflow, keyless; its
signature is the release's `<file>.deb.sigstore.json`, and the installers
refuse a package whose signature does not check (`--skip-verify` again is
the only way past). By hand, in the folder with both files:

```bash
cosign verify-blob --bundle openalgo-server_1.0.14_amd64.deb.sigstore.json \
  --certificate-identity-regexp '^https://github\.com/marketcalls/openalgo-desktop/\.github/workflows/release\.yml@refs/(tags/v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?|heads/master)$' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com openalgo-server_1.0.14_amd64.deb
```

An image is also refused when its version label is not the version its tag
names, so a tag moved to another build is caught.

## The security defaults, and why

A server on the internet is reachable by anyone, all day. The installers set
it up so that only you can use it:

| Default | Why |
| --- | --- |
| OpenAlgo listens on `127.0.0.1` only; in Docker its ports are published on `127.0.0.1` only | nginx is the only way in. Ports 5000 and 8765 are never open to the internet, and Docker's own firewall rules cannot open them |
| The firewall lets in only SSH, HTTP and HTTPS. SSH's port is read from SSH's own settings (`sshd -T`, and `ssh.socket` where systemd listens for it), so a server moved off port 22 keeps its way in. Rules already in the firewall stay | Nothing else on the server is exposed by accident |
| nginx answers only your domain; a request for the server's IP address or another name is closed without an answer | Scanners that sweep IP addresses find nothing |
| HTTPS with a Let's Encrypt certificate, renewed by certbot's timer; HTTP goes to HTTPS; HSTS; TLS 1.2 and 1.3 only; HTTP/2; no TLS session tickets; nginx does not say its version | Your password, API key and broker session never cross the internet unencrypted |
| Security headers on every answer (`X-Frame-Options`, `X-Content-Type-Options`, `Referrer-Policy`, `Permissions-Policy`) | Another site cannot frame your pages or use your camera or location |
| Request limits at nginx, per visitor, in front of OpenAlgo's own limits and never below them: 100 a second for the API (OpenAlgo's own limit per endpoint), another 100 a second for pages, live updates and webhooks together, 10 a minute for the sign-in (OpenAlgo's own is 5), and 40 market data connections at once. A page on another site cannot use up your sign-in allowance | One noisy client cannot flood the app, and your own scripts and TradingView alerts are never cut below what OpenAlgo allows |
| nginx lets go of a client that sends its request too slowly (15 s for the headers, 60 s of silence) and refuses paths that start with a dot (`/.env`, `/.git`) | A flood of slow connections cannot tie up the server, and scanners find nothing |
| Webhook addresses, which carry their secret, are never written to nginx's logs, and no address is logged with its query string (where the SDK sends the API key) | A log file does not give away a webhook or an API key |
| OpenAlgo takes the visitor's address only from nginx (one header, from the one trusted address), so limits, sign-in attempts and bans count per visitor | One bad client cannot use up everyone's sign-in attempts or get you banned |
| At most 20 failed sign-ins a minute and 100 an hour at the account from the whole internet; an address or browser that signed in in the last 30 days is not held by that limit, only by its own | Guessing your password from many addresses stays slow, and the guessers cannot lock you out, also after a restart. While they keep at it, a browser that never signed in here, on an address that never did, has to wait: use one that did, or block the attackers: the fail2ban sign-in jail does, except for guesses that come from Cloudflare's network, which it never blocks, also when your domain is not behind Cloudflare. If it is not, your firewall can block that network |
| The account is created on the site's setup form by whoever opens it first, as on OpenAlgo web, then the form is closed for good; with `--setup-link`, only with the one-time link the installer printed; reset only over SSH | Open your site right after the install. With `--setup-link` a fresh server cannot be claimed by whoever finds it first |
| Two-factor sign-in (TOTP) is off by default, as on OpenAlgo web, and recommended: Profile shows its key only after your password, once, and turns it on only after a code from the app | With it on, a leaked password alone does not open your broker account |
| Locked after every restart | Your broker keys and API key are encrypted with your password, never kept in a file or the environment. A copied disk or backup does not give them away |
| Remote MCP off; the ngrok tunnel and the "Allow access from other devices" switch are switched off on the server | AI clients reach the server only once you turn them on, and nginx is the only way in |
| The service runs as the user `openalgo` with systemd's sandboxing (no capabilities, read-only system, private temporary files); the data folder is readable by that user only | A fault in the app reaches nothing else on the server |
| The container: no shell or package manager in the image, user 1000, read-only root, no capabilities, `no-new-privileges`, limits on processes, memory (2 GB), CPUs (2) and log size | The same, for Docker |
| The image is signed and verified before use | A tampered image is refused |
| Security updates install by themselves every day (`unattended-upgrades`, from Ubuntu's or Debian's security archive only); no automatic reboot; `needrestart` never restarts OpenAlgo or Docker after an update | Known holes are closed without you, and an update never locks OpenAlgo in the middle of a session. Docker itself is not updated automatically |
| Kernel network settings (`/etc/sysctl.d/90-openalgo-hardening.conf`): spoofed and source-routed packets dropped, no ICMP redirects, SYN-flood protection, kernel addresses and log hidden from other users. Forwarding, which Docker needs, is left alone | Common network tricks do not work against the server |
| The system journal, where OpenAlgo logs, keeps at most 1 GB, unless you set your own size; nginx's logs are rotated by nginx's own logrotate | Logs cannot fill the disk |
| fail2ban for SSH, if you chose it; for OpenAlgo's sign-in too only if you also chose that, and never for Cloudflare's addresses: only wrong passwords and codes count, never a request another site's page makes your browser send, and a ban closes only HTTP and HTTPS | Password-guessing is slowed down, nobody can get you banned, and a proxy in front is never banned for everyone. Guesses sent through Cloudflare's network are held by OpenAlgo's own limits alone |
| SSH is not changed unless you say yes to making root key-only | You keep signing in the way you do today |

**What the installer leaves to you:** sign in to SSH with a key rather than
a password, and turn off SSH password logins once your key works (the
installer only offers it for root, and only when root has a key). When the
server says an update needs a reboot (the installer's summary says so too),
reboot outside market hours and sign in to OpenAlgo again.

To undo a host setting, delete its file and apply the change:
`/etc/apt/apt.conf.d/51openalgo-security-updates` (automatic updates),
`/etc/sysctl.d/90-openalgo-hardening.conf` (then `sudo sysctl --system`),
`/etc/systemd/journald.conf.d/90-openalgo.conf` (then
`sudo systemctl restart systemd-journald`),
`/etc/ssh/sshd_config.d/10-openalgo-root-keys-only.conf` (then
`sudo systemctl reload ssh`). Running the installer again writes them back.

## Where things live

| Path | What |
| --- | --- |
| `/var/lib/openalgo/<instance>` | A native instance's data folder (owner `openalgo`, readable by that user only) |
| `/etc/openalgo/<instance>.conf` | Its ports (`HTTP_PORT`, `WS_PORT`; no secrets) |
| `/etc/openalgo/<instance>.domain` | Its domain |
| `/etc/openalgo/proxy/<instance>.secret`, `.nginx` | The secret nginx proves itself to the instance with, and the nginx line that sends it (root only); `<instance>.cloudflare`, Cloudflare's addresses, if you turned that on |
| `/opt/openalgo-server/<instance>/` | A Docker instance: `docker-compose.yaml`, `domain`, `proxy-secret` (the container's copy of the secret), `.previous-image` (the image it ran before its last update), and your `docker-compose.override.yaml` |
| Docker volume `openalgo-<instance>_openalgo_data` | A Docker instance's data folder |
| `/var/backups/openalgo/<instance>/` | Backups (root only) |
| `/var/cache/openalgo-server/` | Package files kept for rolling back |
| `/var/log/openalgo-install/` | Installer and update logs |
| `/etc/nginx/sites-available/openalgo-<instance>` | The instance's nginx site |
| `/etc/letsencrypt/live/<domain>/` | Its certificate |
| `/usr/bin/openalgo-server`, `/usr/bin/openalgo-ctl` | The program and the manager (native package) |
| `/usr/local/bin/openalgo-ctl`, `/usr/local/share/openalgo-server/` | The manager and the files it uses, on a server without the native package (Docker) |

## Removing OpenAlgo from the server

- **Native:** `sudo apt remove openalgo-server` stops and disables every
  instance. The data (`/var/lib/openalgo`), `/etc/openalgo` and the user
  `openalgo` stay, even with `apt purge`; delete them yourself once you no
  longer need the data. Remove each instance's nginx site with
  `sudo rm /etc/nginx/sites-enabled/openalgo-<instance>` and
  `sudo systemctl reload nginx`.
- **Docker:** in `/opt/openalgo-server/<instance>`, `sudo docker compose
  down` removes the container and keeps the data volume.
  `sudo docker compose down -v` deletes the data too.
