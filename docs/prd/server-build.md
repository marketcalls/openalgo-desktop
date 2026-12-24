# The server build

`openalgo-server` is the same app built without a window, for a Linux server
the trader rents or owns. One instance serves one trader on their own domain
over HTTPS, behind nginx, natively or in Docker, and keeps running while the
trader's computer is off.

## Scope

- In: the `openalgo-server` commands, the installers (`install.sh`,
  `install-multi.sh`, `install-docker.sh`), creating the account on a server,
  nginx, certificates and the firewall, what is changed on the host,
  `update.sh`, `change-domain.sh`, `openalgo-ctl`, the Docker image, and what
  the server leaves out.
- Out: sign-in, sessions and limits, which both builds share
  ([sign-in-and-security.md](sign-in-and-security.md)), the data folder's own
  upgrades and the health pages ([app-lifecycle.md](app-lifecycle.md)), live
  OpenScript runs and their limits ([openscript-live.md](openscript-live.md)).
- Server build only, Linux on x64 and ARM64. A trader's own Windows, macOS or
  Linux computer uses the desktop app.

## Requirements

### The commands

- **FR-SRV-01** `openalgo-server` takes its settings from its command line and its data folder, never from the environment, and each command that opens data must be given the folder. (`src-tauri/src/headless/cli.rs`)
- **FR-SRV-02** `serve` listens on this server only; to listen beyond it, it must be told its proxy's address and secret, and refuses to start otherwise. (`src-tauri/src/headless/cli.rs`)
- **FR-SRV-03** `serve` starts locked, refuses a second copy on the same data, and stops cleanly within 40 seconds when asked. (`src-tauri/src/headless/serve.rs`)
- **FR-SRV-04** No command takes a password as an argument: `setup`, `reset` and `two-factor` ask on the terminal, and a scripted `setup` reads one line of standard input. (`src-tauri/src/headless/cli.rs`)
- **FR-SRV-05** `setup`, `reset`, `two-factor` and `config` refuse, with nothing changed, while a server has the data open or when it belongs to another user. (`src-tauri/src/headless/account.rs`)
- **FR-SRV-06** `config` shows and sets the two public addresses, for pages and for the feed, and nothing else. (`src-tauri/src/headless/settings.rs`)
- **FR-SRV-07** `status` says whether the server answers and whether it waits for a sign-in; for a health check a locked server is healthy. (`src-tauri/src/headless/status.rs`)
- **FR-SRV-08** `openalgo-server mcp` is the desktop's MCP server for a program on the same machine, with the same arguments. (`src-tauri/src/headless/cli.rs`)

### The account

- **FR-SRV-09** By default the site shows its setup form until the account exists, as OpenAlgo web does, and the installer ends by telling the trader to create it at once. (`server/install/lib/common.sh`)
- **FR-SRV-10** An instance asked for a setup link creates the account only with that link: it works once, for 7 days, and a new link replaces the last. (`src-tauri/src/services/setup_link.rs`)
- **FR-SRV-11** With `--setup-link` the link exists before the site first answers, is shown to the operator only and is kept in no log. (`server/install/lib/common.sh`)
- **FR-SRV-12** A scripted install creates the account itself, with the password from a file only root can read or from standard input; the password reaches no log, process list or journal. (`server/install/lib/common.sh`)
- **FR-SRV-13** When the link or the account that was asked for cannot be made, the instance is taken offline and stays off, also after a reboot, a restart or an update, until it can. (`server/install/lib/common.sh`)
- **FR-SRV-14** `setup` creates the account over SSH, and `reset` starts fresh with a new password after the trader types a confirmation. (`src-tauri/src/headless/account.rs`)
- **FR-SRV-15** `two-factor off` needs the account's password only, for a lost phone; `two-factor on` shows a new authenticator and needs a code from it. (`src-tauri/src/headless/two_factor.rs`)

### Installing

- **FR-SRV-16** The native install accepts Ubuntu 22.04 or newer and Debian 12 or newer, notes a release that is not tested yet, and points any other system to Docker. (`server/install/lib/common.sh`)
- **FR-SRV-17** An installer that cannot finish because of a taken web port or an unusable option says so before it changes anything. (`server/install/lib/common.sh`)
- **FR-SRV-18** A package or an image is used only when OpenAlgo's own release workflow signed it; `--skip-verify` is the only exception, and it is warned about and logged. (`server/install/lib/common.sh`)
- **FR-SRV-19** The same command run again carries on where a run was cut short, and on a finished server changes nothing and says so. (`server/install/install.sh`)
- **FR-SRV-20** Several traders share a server with one instance each: its own domain, ports, certificate, data and sign-in, and no instance can see another's data. (`server/install/install-multi.sh`)

### The way in

- **FR-SRV-21** nginx is the only way in: the app's ports stay on the server itself, and the firewall lets in SSH (also when it was moved off port 22), HTTP and HTTPS only. (`server/install/lib/common.sh`)
- **FR-SRV-22** nginx answers only the instance's domain; a request for the server's IP address or another name gets no answer. (`server/nginx/openalgo-default.conf`)
- **FR-SRV-23** Every page is served over HTTPS with each security header exactly once, and HTTP is sent to HTTPS. (`server/nginx/openalgo.conf.template`)
- **FR-SRV-24** The API is at `https://<domain>` and the feed at `wss://<domain>/ws`, the addresses of an OpenAlgo web server install. (`server/nginx/openalgo.conf.template`)
- **FR-SRV-25** The app believes who a visitor is only when nginx says so and proves itself with the instance's own secret. (`src-tauri/src/server/source.rs`)
- **FR-SRV-26** That secret is made on the server, one per instance, readable by root only, and is never on a command line or in the environment. (`server/install/lib/common.sh`)
- **FR-SRV-27** nginx's own request limits are never tighter than the app's, so a burst of alerts at a candle's close reaches the app. (`server/nginx/openalgo-http.conf`)
- **FR-SRV-28** nginx's logs hold no query string and no webhook address, since those carry keys. (`server/nginx/openalgo.conf.template`)

### The host

- **FR-SRV-29** Security updates install every day, and never reboot the server or restart OpenAlgo or Docker. (`server/install/lib/common.sh`)
- **FR-SRV-30** The installer tightens the kernel's network settings and caps the system journal at 1 GB; it changes SSH only when the trader says yes. (`server/install/lib/common.sh`)
- **FR-SRV-31** fail2ban is optional; when it watches OpenAlgo's sign-in it counts only wrong passwords and codes, and stays off where a ban could fall on a proxy and so on everyone. It never bans Cloudflare's addresses, also when a domain moves behind Cloudflare later; the list is brought up to date by `update.sh` and `openalgo-ctl cloudflare on`, which also lift a ban one of them already has. Guesses that come through Cloudflare are held by OpenAlgo's own sign-in limits only. (`server/install/lib/common.sh`)

### Running it

- **FR-SRV-32** `update.sh` and `change-domain.sh` run only between 00:30 and 08:00 IST, unless forced, because a restart waits for a sign-in. (`server/install/lib/common.sh`)
- **FR-SRV-33** `update.sh` copies each running instance's data first and, when the new version does not answer, puts back the old version with that data; the copy is deleted once the instance runs. (`server/install/update.sh`)
- **FR-SRV-34** `update.sh` only moves forward: an older version is refused before anything stops. (`server/install/update.sh`)
- **FR-SRV-35** `change-domain.sh` gets the new domain's certificate first, then moves the site and both addresses to it; a step that fails puts the old domain back, and a copy of an old site is never written over. (`server/install/change-domain.sh`)
- **FR-SRV-36** `openalgo-ctl` manages every instance, native or Docker, and starts again what it stopped however the command ends. (`server/install/openalgo-ctl`)
- **FR-SRV-44** `update.sh` brings the server's own files (`openalgo-ctl`, the shared file and the nginx settings the sites share) to the version its instances run, from the signed package, and removes old images nothing on a Docker host uses or would go back to. (`server/install/update.sh`)
- **FR-SRV-45** An installer downloaded on its own takes its other files from the release it is about, by its tag, and never from unreleased code; when the release needs its own copy of the script, that one runs. (`server/install/install.sh`)
- **FR-SRV-46** Behind Cloudflare's proxy an instance can count its visitors, not Cloudflare: off by default, turned on with one command, believing only requests from the addresses Cloudflare publishes, which every update reads again. It is refused, and warned of where it is on, while the domain does not go through that proxy. (`server/install/openalgo-ctl`)
- **FR-SRV-37** `openalgo-ctl backup` keeps the newest five copies and never half a copy; `openalgo-ctl reset` deletes them all, since the old password still opens them. (`server/install/openalgo-ctl`)
- **FR-SRV-38** Removing the package stops its instances and keeps every trader's data. (`server/packaging/debian/prerm`)

### Docker

- **FR-SRV-39** The image has no shell, package manager or setuid file, runs as an ordinary user, and carries no secret in its settings or history. (`Dockerfile`)
- **FR-SRV-40** The container runs with a read-only root and no capabilities, within fixed limits, with its ports on the server itself and only its data and the proxy's secret mounted. (`docker-compose.yaml`)
- **FR-SRV-41** The published image is the tested build for both processors, signed, with its list of parts and its build record; `latest` and the `<major>.<minor>` tag move only to a published release. (`.github/workflows/server.yml`)

### What the server leaves out

- **FR-SRV-42** What only the desktop offers is refused, whatever a page sends: the ngrok tunnel, access from other devices, and changing the addresses, which the installer sets. (`src-tauri/src/server/routes/settings.rs`)
- **FR-SRV-43** The page for a forgotten password resets nothing on a server: it names the command to run over SSH. (`src/components/auth/StartFreshCard.tsx`)

## Limits and defaults

| What | Value |
| --- | --- |
| Ports of the first instance | 5000 and 8765 on 127.0.0.1; the next takes 5001 and 8766 |
| Tested systems | Ubuntu 22.04 and 24.04, Debian 12 and 13; x64 and ARM64 |
| Setup link | works once, 7 days |
| Proxy secret | 64 hex digits; at least 32 characters accepted |
| nginx, per visitor | API 100 a second; pages and webhooks 100 a second; bursts of 200; sign-in 10 a minute; feed 40 connections |
| Largest request at nginx | 101 MB (a Historify upload) |
| Update window | 00:30 to 08:00 IST |
| Wait for a new version before a rollback | 300 seconds |
| Backups kept by `openalgo-ctl backup` | 5 per instance |
| Time to stop | 40 seconds; systemd allows 50, Docker 45 |
| Memory | native 3 GB per instance; Docker 2 GB and 2 processors |
| Container log | 5 files of 10 MB |
| Swap file | 3 GB, on a server with under 2 GB of memory |
| fail2ban, when chosen | SSH: 5 failures in 10 minutes; OpenAlgo: 10; a ban lasts 1 hour |

## Different from OpenAlgo web

- One signed program instead of a Python environment: no `.env`, no Gunicorn,
  no build on the server.
- After every start the instance is locked until the trader signs in, because
  the keys are encrypted with the password. The web opens its keys by itself.
- The setup form can be closed to strangers with a one-time link. The web has
  only the open form, which is also the default here.
- nginx proves itself to the app with a secret, so another program on the
  server cannot pass for the proxy.
- `update.sh` puts the old version and its data back by itself when the new
  one does not start, and keeps to a window outside market hours.
- nginx's limits are higher than the web Docker installer's, which refused
  webhook orders the app would have taken.

## Related

- Scenarios: [server_build.feature](../bdd/server_build.feature)
- [Install guide](../../server/README.md): every option, going back to an
  earlier version, a reverse proxy of your own
- [Running OpenAlgo on your own server](../user/own-server.md): DNS,
  Cloudflare, webhooks and the SDK, for traders
- [server-build.md](../server-build.md): design and decisions (W1 to W13)
- [known-residuals.md](../security/known-residuals.md): accepted risks, the
  open setup form among them
- [agent-and-mcp.md](agent-and-mcp.md): MCP; on a server every AI client is
  remote
