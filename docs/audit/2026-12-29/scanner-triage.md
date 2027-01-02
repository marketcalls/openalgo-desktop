# Scanner triage, 2026-12-29 (before 1.0.16)

The daily scan of master has failed since 2026-12-28 at one gate, cargo-audit,
for an advisory published on 2026-12-26. The rest of the accepted entries are
in [2026-10-22](../2026-10-22/scanner-triage.md) and
[2026-11-17](../2026-11-17/scanner-triage.md).

## Accepted

| Ids | Package | Accepted | Review by | Why the vulnerable code never runs |
| --- | --- | --- | --- | --- |
| RUSTSEC-2026-0724; GHSA-pw6x-mf6v-82h4 (medium, 5.5) | zbus 4.4.0 | 2026-12-29 | 2027-01-31 | It is in `Cargo.lock` and in no build. `keyring 3` names `secret-service` (and so zbus) only behind a feature OpenAlgo does not turn on; its `crypto-rust` feature mentions it weakly (`secret-service?/crypto-rust`), and Cargo writes such a crate into the lock file without ever compiling it. The one-time keychain move on Linux (KEY-01) goes through `dbus-secret-service` and libdbus |
| RUSTSEC-2026-0740; GHSA-v9rf-3vmw-55xv (medium, 5.5) | zbus 4.4.0 | 2026-12-30 | 2027-01-31 | The same: in `Cargo.lock` and in no build |
| RUSTSEC-2026-0741; GHSA-v9rf-3vmw-55xv (medium, 5.5) | zvariant 4.2.0 | 2026-12-30 | 2027-01-31 | The data format of zbus. Only `secret-service`, `zbus` and `zbus_names` name it, and none of them is in a build |
| RUSTSEC-2026-0752; GHSA-jpqc-cvpm-8cx4 (medium, 5.5) | zbus 4.4.0 | 2027-01-01 | 2027-01-31 | The same: in `Cargo.lock` and in no build |

The first advisory: a message with an unknown header field makes a program
that uses zbus stop reading from D-Bus. The fix is zbus 5.19.1, which
`secret-service 4`, the version `keyring 3` names, cannot use. The entry goes
when `keyring` goes (KEY-01, once the migration releases have shipped) or
moves to a version without it.

The two of 2026-12-30 were published at 04:20 IST that day, after the release's
last scan and before the one on master: one message can end a program's
connection to D-Bus, make it panic or use up its memory. They are fixed in zbus
5.19.2 and zvariant 5.15.2, which `secret-service 4` cannot use either.

The one of 2027-01-01 was published on 2026-12-31, after 1.0.16: a program that
offers a D-Bus service can stop answering. OpenAlgo offers none, and zbus 4 gets
no fix. The package cannot be taken out of the lock file by turning keyring's
`crypto-rust` off: keyring reads that feature to choose the encrypted session
(`secret_service.rs`), and without it an earlier build's keys would cross D-Bus
in plain text on their one move.

Checked on `Cargo.lock` of 1.0.16 and again of 2.0.0 (2027-01-01), each prints
"nothing to print":

```
cargo tree --locked --target all -e all -i zbus@4.4.0
cargo tree --locked --target all --all-features -e all -i zbus@4.4.0
cargo tree --locked --target all -e all -i zvariant@4.2.0
cargo tree --locked --target all --all-features -e all -i zvariant@4.2.0
```

The server build does not know either package
(`--no-default-features --features server`: "did not match any packages").

## Not accepted, not gating

| Notice | Crate | Comes from |
| --- | --- | --- |
| yanked (Code Scanning alert 352) | field-offset 0.3.6 | `gtk` 0.19, Tauri's Linux stack. All versions before 0.3.8 were withdrawn on 2026-12-27, when 0.3.8 made `FieldOffset` invariant in its types. No app code names it. It moves with the next update of the Rust packages |
