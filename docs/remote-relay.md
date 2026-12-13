# pled-relay: wire format and limits (v1)

The relay (`crates/pled-harness-relay`) pairs WebSocket connections into rooms and forwards opaque
binary frames. It never holds keys: the payload is Noise ciphertext between the Pled Harness daemon
(the *host*) and a phone (a *device*). Rooms live in memory only; nothing is persisted.

## Public layout (pled.sh)

Both editions (Pled Harness and Pled IDE) use the same URLs; the relay tells them apart by the
`User-Agent` ([Products](#products)). The hosted service is split over two hosts by the edge proxy:

| URL | |
|---|---|
| `https://pled.sh/downloads.json`, `https://pled.sh/download/<file>`, `https://pled.sh/install.sh`, `https://pled.sh/install.ps1` | update checks and installs |
| `https://pled.sh/v1/telemetry/<id>` (API), `https://pled.sh/telemetry/<id>` (page) | telemetry |
| `wss://rc.pled.sh/v1/relay` | remote control (the default `remote.relay_url`) |
| `https://pled.sh/telemetry`, `https://pled.sh/relay` | human pages: what telemetry sends, how to run your own relay |

## Products

Requests to our service carry `User-Agent: Pled-Harness/<version> (<os>; <arch>[-<variant>])`, for
example `Pled-Harness/1.2.0 (linux; x86_64-v4)`; the update client, the telemetry client and the
relay WebSocket handshakes (host and device) all send it. The relay reads the product from the
first token: `Pled-IDE/...` is the IDE; anything else (Pled-Harness, old `pacode/x`, curl, wget,
browsers, no header) is the harness. The product picks the downloads directory and is stored
with each telemetry report.

## Endpoints

| Path | |
|---|---|
| `GET /v1/relay?room=<id>&role=host\|device` | WebSocket upgrade |
| `GET /healthz` | `200 ok` |
| `GET /` | landing page (no scripts, no external requests) |
| `GET\|HEAD /download/{name}`, `GET /download/` (= `/downloads.json`) | binary downloads; only with `PLED_RELAY_DOWNLOADS_DIR` (see Downloads) |
| `GET /install.sh` | the installer script; same condition as the downloads |
| `POST /v1/telemetry/{id}` | store one telemetry report (204); only with `PLED_RELAY_TELEMETRY_DIR` (see Telemetry) |
| `GET /v1/telemetry/{id}` | the stored reports as `{"reports":[{"received","product","report"}]}` |
| `DELETE /v1/telemetry/{id}` | delete everything stored for the id (204) |
| `GET /telemetry/{id}` | the HTML page for the id: totals, reports, a delete form |
| `POST /telemetry/{id}/delete` | the form's target: delete, then 303 to `/telemetry/{id}?deleted=1` |
| `POST /v1/alive` | note that an install is active today (204); same condition as telemetry (see Active installs) |
| `GET /v1/alive` | `{"count":N}`: installs seen in the last 24 hours, cached for a minute |

`room` is 32 lowercase hex characters (a 128-bit value; the design derives it from a hash of the
host's static public key). Refusals are plain HTTP responses to the upgrade request:

| Status | Meaning |
|---|---|
| 400 | bad `role` or `room` |
| 404 | device joined a room that has no host online |
| 429 | too many connections from this address |
| 503 | relay out of rooms, room out of device slots, or shutting down |

## Downloads

Optional: `--downloads-dir <DIR>` / `PLED_RELAY_DOWNLOADS_DIR`. Unset, `/download/*` and
`/downloads.json` are 404 and the landing page has no Download section.

- Two products share the directory: the harness's files sit in its root, the IDE's in the `ide/`
  subdirectory (a missing `ide/` is an empty IDE listing). `/downloads.json` and `/download/` list
  the requesting product's files; `/download/{name}` serves the file from the requesting product's
  directory and falls back to the other's, so a browser link to a file of the other edition still
  works. Listing and file responses carry `Vary: User-Agent`.
- `GET|HEAD /download/{name}` serves a regular file that sits directly in the directory. `name`
  must match `^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$`; subdirectories, dotfiles and symlinks (even
  ones pointing inside) are 404. `Content-Type: application/octet-stream` (`text/plain` for
  `*.sha256`), `Content-Disposition: attachment`, `Cache-Control: public, max-age=300`.
  Range requests (single range; a multi-range request gets the whole file) resume a transfer;
  `Last-Modified` / `If-Modified-Since` give 304. There is no ETag (`tower-http` `fs` does not
  emit one).
- The frame rate limits do not apply. The per-address cap (`PLED_RELAY_MAX_CONNS_PER_IP`)
  does, as a separate in-flight counter just for downloads (429 over the cap); it is not shared
  with WebSocket seats. The address is resolved like the relay's (trusted proxies).
- `GET /download/` (or `/downloads.json`): `{"files":[{"name","size","sha256"}]}`, sorted by
  name, at most 64 entries. `sha256` comes from the first token of `<name>.sha256` when that file
  exists and holds 64 hex digits, else `null`. The listing is cached in memory (one `Vec` of at
  most 64 entries) and rebuilt when the directory's mtime changes; a directory touched in the
  last 2 s is rescanned on every request. Publish by writing a temp name and renaming into place:
  rewriting a file in place does not change the directory's mtime and is not noticed until
  something else does.
- `GET /install.sh`: a POSIX `sh` installer embedded in the relay binary (`text/plain`,
  `Cache-Control: public, max-age=300`), 404 when downloads are off. pled.sh serves this same file to
  CLI user agents, so the public command is `curl -fsSL https://pled.sh | sh`; arguments go after
  `sh -s --`: `[install|update|uninstall|remove|delete] [--build] [--peek] [--yes] [--purge] [-h]`
  (anything else: usage on stderr, exit 2). Install picks the build for the CPU (`/proc/cpuinfo`
  flags) and libc (musl or glibc < 2.28 gets the static headless build), takes the newest version in
  `/downloads.json`, verifies the `.sha256`, runs `--version` on the temp file, renames it into
  place and links `pled-harness` to it. Without `sha256sum`/`shasum` it fails. It never uses sudo
  for that: `/usr/local/bin` as root, else `~/.local/bin`.
  - `update`: reads `pled --version` of the installed one (`$PLED_INSTALL_DIR/pled`, else
    `command -v pled`; with `PLED_INSTALL_DIR` set nothing else is touched) and installs over
    it only when the newest published is newer; otherwise "Pled Harness X is up to date".
  - `uninstall`: `pled daemon stop --force` (failure ignored), then removes the binary, the
    `pled-harness` link, `applications/pled.desktop`, `applications/pled-url-handler.desktop` and
    the icon `pled.svg`. `--purge` also deletes `pled/` under `XDG_CONFIG_HOME`, `XDG_DATA_HOME`,
    `XDG_STATE_HOME` and `XDG_CACHE_HOME` and the runtime dir (`$XDG_RUNTIME_DIR/pled`, else
    `/tmp/pled-<uid>`), after `[y/N]` on `/dev/tty` unless `--yes`; with neither a terminal nor
    `--yes` it stops before changing anything. A root-owned binary without root: an explanation.
  - `--peek`: fetches `$BASE/install.sh`, shows it (`${PAGER:-less -R}` on a terminal, else on
    stderr) and asks `Continue? [y/N]` on `/dev/tty`; no terminal and no `--yes` = refuse.
  - `--build` (install, update): builds from source instead of downloading
    `pled-harness-src-<version>.tar.gz` (+ `.sha256`, published next to the binaries, written by
    `scripts/source-tarball.sh [--verify]`: `pled-harness/` = `git archive HEAD`, `pgpui/` = the `../pgpui`
    crates this workspace uses by path plus pgpui's root `Cargo.toml`/`Cargo.lock`). Missing
    C/C++ compilers are installed through apt, dnf, pacman, zypper, xbps or apk (the command is
    shown; sudo/doas only when not root, after `[y/N]`); missing `cargo` offers rustup
    (`https://sh.rustup.rs`, minimal profile). Then `cargo build --release -p pled-harness --locked` with
    `RUSTFLAGS="-C target-cpu=native"` in `${XDG_CACHE_HOME:-~/.cache}/pled-harness-build/<version>`
    (removed after a good install; kept to resume after a failed one); on musl/unknown libc
    without the GUI (`--no-default-features --features acp,mimalloc`). The result is installed
    like a download. A source build never self-updates (no `PLED_BUILD_VARIANT`).

  Environment: `PLED_INSTALL_BASE` (site,
  default `https://pled.sh`; an `http://` base is allowed for tests and warns),
  `PLED_VARIANT` (`v4`, `v3` or `musl`, skips detection), `PLED_VERSION` (default: newest
  published), `PLED_INSTALL_DIR`, `PLED_DESKTOP` (`1`/`0`). For desktop builds it writes an app-launcher
  entry, `pled.desktop` (`Name=Pled Harness`, icon `pled.svg`: the Pled pixel P), under
  `$XDG_DATA_HOME` (default `~/.local/share`; root: `/usr/local/share`) when a graphical session is
  visible (`WAYLAND_DISPLAY`/`DISPLAY`) or that applications dir already exists;
  `PLED_DESKTOP=1` forces it, `0` skips it. The static musl build runs headless: use
  `pled serve`, `pled run`, `pled acp` or `pled remote pair`.
- `GET /install.ps1`: the Windows installer, same headers as `/install.sh`, 404 when downloads are
  off. pled.sh serves it at `/` to PowerShell's User-Agent (which starts with `Mozilla/5.0` and
  carries `PowerShell/` or `WindowsPowerShell/`): `irm https://pled.sh | iex`. With arguments:
  `iex "& {$(irm https://pled.sh)} [install|update|uninstall] [--yes] [--purge]"` (also in
  ConstrainedLanguage mode, where `[scriptblock]::Create` is refused). The script uses only cmdlets
  and core types, so it runs where Smart App Control or WDAC lock PowerShell to ConstrainedLanguage.
  It needs x86_64 (ARM64 and 32-bit PowerShell stop with a message), picks `windows-v3` when
  `IsProcessorFeaturePresent(40)` (AVX2) is true and `windows-v2` otherwise; in ConstrainedLanguage
  it cannot ask and installs `windows-v2` (`pled update` then moves an AVX2 machine to `windows-v3`
  with the next release: the binary checks the CPU itself). It takes the newest version in
  `/downloads.json` for that variant, verifies the sha256 (`Get-FileHash`, else `certutil`), runs
  `--version` on the temp file and moves it to `%LOCALAPPDATA%\Programs\Pled\pled.exe` (a running
  `pled.exe` is renamed to `pled.exe.old` first, the trick self-update uses). The Windows side is the
  binary's, `pled windows-integration install [--no-path] [--no-shortcut] [--no-url-handler] [--dir D]`
  (hidden), all per user, no admin: the user PATH (`HKCU\Environment`, kind kept, no duplicate,
  `WM_SETTINGCHANGE`), the Start-menu shortcut `Pled Harness.lnk` (started minimized, so the console
  never flashes), the `pled://` handler (`HKCU\Software\Classes\pled`) and the "Installed apps" entry
  (`HKCU\...\Uninstall\PledHarness`, `UninstallString` = `"<exe>" windows-integration uninstall`).
  `PLED_DESKTOP=0` leaves out the shortcut and the handler. Environment overrides:
  `PLED_INSTALL_BASE`, `PLED_VARIANT` (`windows-v3`/`windows-v2`), `PLED_VERSION`,
  `PLED_INSTALL_DIR`, `PLED_DESKTOP`. `uninstall` runs `pled windows-integration uninstall [--purge]`:
  it stops the daemon, removes the logon task, the shortcut, the handler, the PATH entry and the
  entry, then the exe once it has exited (and its folder when empty); `--purge` also deletes `Pled`
  under `%APPDATA%` and `%LOCALAPPDATA%` (the script asks first unless `--yes`).
- Landing page: a Download section rendered on the server (no script, CSP unchanged) with fixed
  names, `pled-harness-<version>-x86_64-linux-{v4,v3,musl}` and `pled-harness-<version>-x86_64-windows-{v3,v2}.exe`
  (Windows x86_64, AVX2 and baseline), plus the relay itself as "Relay server
  (self-host)", `pled-relay-<version>-x86_64-linux-musl` (version = the relay's own), each
  with a short description, size, sha256 link and digest. A name missing from the directory shows
  "Not available yet". It follows the relay's version, so publish files under that version's
  names.

## Telemetry

Optional, opt-in anonymous usage reports from Pled Harness (`pled-harness-telemetry-wire` is the schema both
sides share). `--telemetry-dir <DIR>` / `PLED_RELAY_TELEMETRY_DIR`; unset, every telemetry
route is 404 and nothing is written. The directory is created on the first report; the
container user (`65532`) must be able to write it (mount a volume at the path).

- `POST /v1/telemetry/{id}`: `id` is 64 lowercase hex digits (256 random bits); `Content-Type: application/json`;
  body at most 64 KiB, a `Report` with `deny_unknown_fields` and `Report::check()` passing.
  204 stored; 400 bad id; 413 too large; 415 wrong content type; 422 not a valid report (unknown
  field, wrong `schema`, a list or string over its cap); 429 rate limited.
- Rate limit: 30 POSTs per client address per hour (any outcome counts; IPv6 by its /64), the
  address resolved like the relay's (`PLED_RELAY_TRUSTED_PROXY`). The counters are in memory
  only, at most 4096 addresses; when the table is full of live windows new addresses get 429
  until some expire.
- Storage: one file per id, `<dir>/<id>.jsonl`, each line `{"received":<unix secs>,"product":"harness"|"ide","report":{..}}`
  (`product` from the `User-Agent`; a line without it, stored by an older relay, is the harness's).
  Appends run under a per-id lock (64 shards); anything that drops lines rewrites through
  `<id>.jsonl.tmp` and a rename. File names come only from validated ids.
- Caps per id: 500 reports and 2 MiB; the oldest lines go first (the newest report is always kept).
- Retention: 180 days from `received`. A file is pruned whenever a POST, a list or a page touches
  it; a sweep prunes every file at startup and then once a day (a file left empty is removed, and
  so are stale `*.jsonl.tmp`). The relay has no other timer for this.
- `GET /telemetry/{id}`: the page (landing's style, no script, CSP `form-action 'self'`,
  `Cache-Control: no-store`, `noindex`): totals over the stored reports (models with turns and
  failed share, tools and shell runs with calls and success share, error kinds, crashes), the
  newest report's system facts, the list of reports (received, period, product, version; the newest 100)
  and the "Delete all data for this id" form. Every value from a report is HTML-escaped. A
  well-formed id with nothing stored gets the same 200 page saying so (the status does not tell
  whether an id exists); a malformed id gets 404.
- `GET /v1/telemetry/{id}` answers 200 `{"reports":[]}` for an id with nothing stored.
- Deleting needs only the id (it is the secret); `DELETE` of an id with nothing stored is 204 too.
- Privacy: the relay stores no address or header with a report; of the user agent only the
  product (harness or IDE) is kept. The log carries
  counters only (a sweep line, storage errors) and never an id; the id is not logged together
  with any address. The rate limiter keeps addresses in memory for up to an hour, apart from ids.
  What is in a report: see the landing page's Telemetry section.

## Active installs

The number behind pled.sh's "N active today". Enabled together with telemetry (`PLED_RELAY_TELEMETRY_DIR`
set; otherwise both routes are 404). The schema is in `pled-harness-telemetry-wire`.

- `POST /v1/alive`: `Content-Type: application/json`, body `{"token":"<32 lowercase hex>"}` (at most 256
  bytes, no other field). The token is 128 random bits that the install replaces every UTC day, so the
  relay can count tokens but cannot link one day to the next. 204 stored; 400 bad token; 413 too large;
  415 wrong content type; 422 not a valid body; 429 rate limited; 503 the table is full.
- Kept: token to last-seen time, nothing else: no address, header or user agent, and no token in the log.
  A token not seen for 24 hours is dropped.
- Memory: at most 1,000,000 tokens (24 bytes of data each). A new token past the cap gets 503 until
  old ones expire; expired tokens are dropped when the table is full and when the count is
  recomputed. Rate limit: 120 POSTs per client address per hour (the telemetry limiter, resolved like
  the relay's).
- `GET /v1/alive`: `{"count":N}` with `Cache-Control: public, max-age=60`; the relay recomputes
  at most once a minute. Seen in the last 24 hours, so an install active across UTC midnight can be
  counted twice for a while (its token changed).
- Persistence: `<dir>/alive.bin`, 24-byte records (token, last seen), rewritten through a temp file and a
  rename every five minutes while something changed and on shutdown. The only timer is that
  snapshot tick; the file holds nothing the table does not.

## Rooms

- A **host** creates the room. A second host for the same room **replaces** the first at once
  (a half-open connection of a restarted daemon must not lock it out): the old host and all of
  its devices are closed with `4002`. Anyone who knows a room id can displace its host, which is
  a denial of service only; they cannot complete the end-to-end handshake.
- A **device** joins an existing room and gets the lowest free slot (`0..max_devices`, default 8).
  A device that connects while the host is offline is refused (404), so rooms never exist
  without a host. When the host leaves, every device is closed with `4001`.
- Devices never exchange frames with each other: a device's frames go to the host only.

## Frames

Binary WebSocket messages only (text is a protocol error, close `1003`).

Device link: the payload, bare, in both directions.

Host link (first byte is the kind):

```
relay -> host   0x01 HELLO   [version u8 = 1][max_devices u8]   once, right after the upgrade
                0x02 JOINED  [slot u8]                          a device took a slot
                0x03 LEFT    [slot u8]                          a slot is free again
                0x10 DATA    [slot u8][payload ..]              a device's frame
host -> relay   0x10 DATA    [slot u8][payload ..]              forwarded bare to that device
                0x20 KICK    [slot u8]                          close that device (revocation)
```

DATA to an empty slot is dropped silently (the device just left; `LEFT` is in flight). Any other
kind from the host closes the link with `1002`.

## Close codes

`1001` shutting down or idle, `1002` bad host frame, `1003` text frame, `1008` rate limit or a
peer that stopped reading, `1009` frame too large, `4001` host offline, `4002` room taken by a
new host, `4003` kicked by the host.

## Limits (defaults; flag / env)

| | default | env |
|---|---|---|
| frame payload | 1 MiB (host frames: +2 header bytes) | `PLED_RELAY_MAX_FRAME` |
| devices per room | 8 | `PLED_RELAY_MAX_DEVICES` |
| rooms | 1024 | `PLED_RELAY_MAX_ROOMS` |
| connections per client address | 16 | `PLED_RELAY_MAX_CONNS_PER_IP` |
| frame rate per connection | 200/s, burst 400 | `PLED_RELAY_RATE_FRAMES`, `..._BURST_FRAMES` |
| byte rate per connection | 8 MiB/s, burst 16 MiB | `PLED_RELAY_RATE_BYTES`, `..._BURST_BYTES` |
| idle timeout | 70 s of silence | `PLED_RELAY_IDLE_SECS` |
| ping interval | 25 s (server-driven) | `PLED_RELAY_PING_SECS` |
| stall timeout | 10 s | `PLED_RELAY_STALL_SECS` |
| bind | `0.0.0.0:8080` | `PLED_RELAY_BIND` |
| trusted proxies | none | `PLED_RELAY_TRUSTED_PROXY` (IPs / CIDRs, comma separated) |
| telemetry directory | unset (off) | `PLED_RELAY_TELEMETRY_DIR` |

The relay pings every connection; any inbound message (a pong is enough) resets the idle timer,
so a client needs no timers of its own while idle. Each connection has a queue of 8 frames. A sender
that finds the receiver's queue full waits for room (its own socket is not read meanwhile, so TCP
slows it down: a bulk transfer is paced, not dropped); a receiver that takes no frame for the
stall timeout is dropped (`1008`) instead of buffered. While a host waits for one slow device its
other devices wait too, for at most the stall timeout. Control frames (`JOINED`, `LEFT`, a kick)
never wait: if the queue is full the peer is dropped. Exceeding a rate budget closes the
connection (`1008`).

`X-Forwarded-For` is read only when the TCP peer is in `PLED_RELAY_TRUSTED_PROXY`, and then only
its right-most entry (the one the proxy appended). `PLED_RELAY_LOG` = `error|warn|info|debug`.
Logs never contain payloads, full room ids (8-character prefix at most) or addresses.

`pled-relay healthcheck` probes `/healthz` on the configured port (for container
`HEALTHCHECK`, since the image has no shell).

## The codec and the host client

The host-link frames and the close codes are one crate, `crates/pled-harness-relay-wire` (no IO, no
async runtime): the relay re-exports it as `pled_harness_relay::wire`, and the daemon's relay client
(`crates/pled-harness-remote`, `relay_wire.rs` / `link.rs`) parses and builds frames with the same
code, so the two cannot drift.

The host client:

- waits for `HELLO` (10 s at most), refuses a version other than 1, and caps its sessions at the
  relay's `max_devices`; a slot at or above it is a protocol error that ends the link;
- answers a revocation or a session that ended by itself with `KICK`;
- on `4002` (another host with the same key took the room) it does not retake the room at once:
  it logs a warning, shows the link as retrying, and redials after the longest backoff (about a
  minute), so two daemons sharing a key contend once a minute instead of in a loop;
- on any other close or error it redials with a 1 s doubling backoff up to 60 s, restarting
  once a link stayed up for 30 s.

A device whose host is offline gets HTTP 404 on the upgrade (shown as "the host is not
connected to the relay").

## Run it on a server

A VPS with no GUI can be driven from a phone: the daemon keeps one outbound `wss://` link to the
relay, so no port needs opening.

```sh
pled service install       # daemon as a systemd user service: survives logouts and reboots
loginctl enable-linger $USER   # once, if `install` could not do it without a password
pled remote pair           # turns remote control on, waits for the relay, shows a QR + code
```

`pled remote pair` prints the QR code (half blocks; with a narrow terminal or a pipe only the
code), the code, how long it stays valid (10 min, one device, one use) and waits until a device
uses it, then prints the device's name. Ctrl-C cancels the offer. If `[remote] enabled` is off
it is switched on the way the Settings switch does it (`remote.enabled` in `config.toml`, which
the running daemon picks up). `pled remote devices` lists the paired devices and
`pled remote revoke <name|id>` forgets one.

`pled service status` shows the unit, the daemon, lingering and whether remote control is on
and connected. `pled service uninstall` stops and removes the unit. A daemon already running
outside the service is not touched: `install` only enables the unit and prints
`pled daemon stop && systemctl --user start pled.service`. Without systemd (runit, OpenRC,
Alpine, most containers) `install` explains why and prints the alternatives: `pled serve
--detach` from the shell profile, or a runit / OpenRC snippet.

## Self-hosting

The hosted relay at rc.pled.sh is free (no account, no payment, best effort, no SLA), is
end-to-end encrypted and stores nothing. Anyone can run their own; the relay is one static binary
with no database and no files.

1. **Get it.** Download `pled-relay-<version>-x86_64-linux-musl` (+ `.sha256`) from the landing
   page's Download section (serve your own copies with `PLED_RELAY_DOWNLOADS_DIR`), or build:

   ```sh
   cargo build --release -p pled-harness-relay
   PLED_RELAY_BIND=0.0.0.0:8080 ./target/release/pled-relay
   ```

   or Docker, from a repository checkout:

   ```sh
   docker build -f crates/pled-harness-relay/Dockerfile -t pled-relay .
   docker run -d --restart=always -p 8080:8080 pled-relay
   ```

   The image is `FROM scratch`, runs as uid 65532 and has a built-in `HEALTHCHECK`. Without
   Docker use systemd or any supervisor; probe `GET /healthz`.
2. **Configure.** Defaults suit a small private relay; see the Limits table above for every
   variable. The ones you usually touch: `PLED_RELAY_BIND`, `PLED_RELAY_TRUSTED_PROXY`
   (your reverse proxy; without it per-address limits see only the proxy), and optionally
   `PLED_RELAY_DOWNLOADS_DIR`, `PLED_RELAY_MAX_ROOMS`, `PLED_RELAY_MAX_CONNS_PER_IP`.
   Pass `PLED_RELAY_LOG=info` for logs.
3. **TLS.** Pled Harness connects with `wss://`; terminate TLS in a reverse proxy that forwards
   WebSocket upgrades and keeps idle sockets open (the relay pings every 25 s).

   ```nginx
   location /v1/relay {
       proxy_pass http://127.0.0.1:8080;
       proxy_http_version 1.1;
       proxy_set_header Upgrade $http_upgrade;
       proxy_set_header Connection "upgrade";
       proxy_set_header X-Forwarded-For $remote_addr;
       proxy_read_timeout 3600s;
   }
   ```

   Set `PLED_RELAY_TRUSTED_PROXY=127.0.0.1`. Caddy: `reverse_proxy 127.0.0.1:8080` (upgrades
   are automatic). HAProxy: plain `mode http` backend with `timeout tunnel 1h`. The relay trusts
   only the right-most `X-Forwarded-For` entry, which the proxy appends, so use
   `$remote_addr`, not `$proxy_add_x_forwarded_for`.
4. **Point Pled Harness at it.** Settings, Remote, relay URL; or in `config.toml`:

   ```toml
   [remote]
   relay_url = "wss://relay.example.com/v1/relay"
   ```

   Pair devices again afterwards: the pairing code carries the relay address.
