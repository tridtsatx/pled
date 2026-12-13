# Sandbox

Modes, project grants, network limits and refusals.

## Modes and OS support
The user picks `sandbox.mode` in Settings > Sandbox; you cannot change it.
- `off` — no confinement.
- `default` — read anywhere except secrets; write the project, session tmp,
  `sandbox.allow_write` and enabled toolchain caches. Network on.
- `strict` — only system files, project, session tmp, `sandbox.allow_read`,
  writable grants and enabled presets are visible; no blanket home access.
  Network off, or `sandbox.network` = allowlist with `sandbox.network_allow`.

File tools check paths in-process. `bash`, tasks and MCP stdio use bubblewrap
on Linux or Seatbelt on macOS, scrubbing `LD_*` and `DYLD_*`. Seatbelt returns
EPERM; macOS `default` also allows user temp. Without an OS runner, `default`
warns and runs commands unconfined; `strict` refuses them.
Windows uses restricted tokens and temporary ACLs. Private reads may need
grants in `default`; shared permissions, missing paths or blocked inheritance
can bypass limits even in `strict`. **No Windows network isolation**: clients
can ignore offline flags and the loopback proxy. Permission mode never
bypasses the sandbox.
HTTP MCP is a daemon-side exception; see pled://docs/mcp.

## Protected paths and presets
In enforced modes, read denies beat all grants; write denies also protect
ancestors against removal/rename. `.git/config`, `.git/config.worktree`,
`.git/hooks`, `.pled/sandbox.toml` and pled's settings stay read-only. Ask the
user to change them. A verified linked worktree may write the common git
directory, but not its `.git` link file.

Secrets (SSH/cloud/pled credentials, browser profiles, keyrings) are unreadable
and unwritable; add more with `sandbox.deny_read`. Searches skip refused paths.
Host sockets are restricted too. Opt-in exceptions: `sandbox.presets.github_cli`,
`sandbox.presets.npm_auth`, `sandbox.presets.docker`, `sandbox.presets.ssh_agent`.
The rust, node, python, go and java presets default on: tools readable, caches
writable. Missing directories are skipped, not created.
Checks are point-in-time; hard-link aliases of denied files are not detected.

## Project grants and commands
A project's `.pled/sandbox.toml` can always narrow access with denies. Its read,
write and network grants need approval of both file content and resolved
targets. Settings > Sandbox and `/sandbox [status]` fetch a fresh
status and show the full resolved grant preview. `/sandbox approve` shows the
review; `/sandbox approve <token>` approves that exact review. An incomplete
preview cannot be approved. `/sandbox deny` dismisses the pending prompt without
granting access; `/sandbox revoke` removes approval. Editing the file or
retargeting a symlink requires fresh consent; old file-hash-only approval is
insufficient. Policies refresh at turn boundaries and on these requests.

## Allowlisted network
Use a host, not a URL or host:port. `example.com` matches only itself;
`*.example.com` matches subdomains, not the base. Matching ignores case and a
final dot. Wildcards over public/private suffixes (`*.com`, `*.co.uk`) or IPs
are rejected; invalid entries are reported, not granted.
The proxy supports HTTP and CONNECT on ports 80/443, not arbitrary direct
networking. Clients must use the supplied proxy environment. CONNECT is a byte
tunnel, not TLS/content inspection. Loopback, link-local and other local-only
destinations are refused; private LAN ranges are not categorically blocked.
Limits: 64 connections, 16 KiB request head in 10 s, 15 s DNS/connect timeout,
300 s idle/stalled-I/O timeout. A missing proxy prevents confined launches.

## Refusals
Refusals name the path/rule. Do not retry through another tool or alias:
choose an allowed path or ask the user to change settings.
