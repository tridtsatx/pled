# Bash coverage corpus

Regression corpus for the embedded shell (rush-p) behind Pled Harness's `bash` tool. It turns the probes of the
owner's report `bash-coverage-report.md` (Windows 10, 2026-12-10) into scripts with the output real bash prints,
so every fix flips a known failure to a pass and regressions show up. The library runner (`../corpus.rs`) and the
built-binary runner (`../../../pled-harness/tests/shell_worker_corpus.rs`) share `support.rs`: loading, OS filtering,
isolation, timeouts, normalization and expectations are identical.

## Layout

`<topic>/<name>.sh` is the script, `<topic>/<name>.out` the expected stdout. Topics:

| Topic | Content |
|---|---|
| `semantics` | quoting, expansion, arrays, arithmetic, functions, control flow, `[[ ]]`, options, traps, redirects, nameref, globstar |
| `environment` | variables, `/tmp` and `/dev/*`, nested `bash -c`, `timeout`/`umask`/`ulimit`, cd errors, Windows-only paths and programs |
| `coreutils` | `find grep sed jq xargs xxd touch stat tar sort uniq ...` and the utilities added by WP1 |
| `awk` | awk one-liners an agent writes (WP2) |
| `jobs` | `$!`, `wait`, `jobs`, `disown`, `kill`, `trap` on signals (WP6) |
| `procsub` | `<( )`, `>( )` (WP7) |
| `agent` | exit codes, CRLF, plain-text and bash-worded errors (see `../agent.rs` for policy and `../output_limits.rs` for per-command limits) |

## Case format

Each script runs as `bash -c "$(cat script)"`: through the embedded shell (`run_in`) in an isolated child of the
test binary, through the actual Cargo-built `pled shell-worker -c` executable, or through system bash with `bash`
as `$0`. The embedded child re-enters `corpus_embedded`; there is no ignored helper test to count as coverage.
The worker dispatches before login-environment import, app configuration, telemetry and GUI startup; exposing the
hidden command on Linux does not change the default shell selection or normal CLI help.

The working directory is a fresh empty temp dir; scripts create what they need there. All three backends clear
the inherited environment, use that directory for `HOME`, `USERPROFILE`, `PWD` and temporary files, and set
`LC_ALL=C.UTF-8`. Unix uses `PATH=/usr/bin:/bin`; Windows retains only the host's executable-search and system
variables needed to start native programs. Agent policy/report variables and shell startup hooks are not inherited.
Stdin is empty. stdout and the exit status are compared; stderr is not captured, so a script that cares about an
error message writes `2>&1`. Before comparing, `bash: line N: ` becomes `bash: ` and CRLF becomes LF.

Directives are comment lines at the top of the script (`# key: value`); other comments describe the case:

| Directive | Meaning |
|---|---|
| `# status: N` | expected exit status (default 0) |
| `# os: windows` / `# os: unix` | run only there; elsewhere excluded before execution and coverage tallies |
| `# known-fail: WP5 reason` | fails today; the named work package will fix it |
| `# known-fail: WP4@windows reason` | the same, only on that OS (it passes elsewhere) |

Labels are `WP4`..`WP8` for the plan's packages, or `unassigned` for a gap the report did not assign to a package.

Expectations are what bash 5 + GNU coreutils + GNU awk print, produced by the explicit bless command below and
then reviewed by hand (the diff). An absent `.out` means empty stdout, including for a new case before blessing.
Cases marked `os: windows` are written by hand: they cannot be generated on Linux. The awk cases that start commands (`awk/pipes_order`,
`awk/gawk_getline_nr`) rely on gawk's order of output and its `NR` for `cmd | getline`; another awk may differ. Scripts avoid dates, PIDs, temp names and timing beyond
fixed short sleeps; times are set with `touch -d @N`.

## Running

- `cargo test -p pled-harness-shell --test corpus -- --nocapture`: the embedded shell on every OS, plus the real
  system-bash oracle on Linux when `/bin/bash` or `/usr/bin/bash` exists. Neither test is ignored or opt-in.
- `cargo test -p pled-harness --test shell_worker_corpus -- --nocapture`: the entire same applicable corpus through
  the actual built `pled shell-worker -c`, on Linux and Windows; no external bash is needed for this worker test.
  It also checks inherited cwd/environment and bypassing app startup with malformed app config and bogus display
  variables.
- To select only the oracle: `cargo test -p pled-harness-shell --test corpus corpus_system_bash -- --exact`.
  `PLED_CORPUS_BASH=/absolute/path/to/bash` overrides discovery; an invalid override fails rather than bypassing
  the check. The oracle ignores known-failure markers.
- Bless only with `PLED_CORPUS_BLESS=1 cargo test -p pled-harness-shell --test corpus corpus_system_bash -- --exact`.
  Other values never write fixtures. The exact test selection is required to avoid racing readers; no `.out`
  is written until every applicable script has run and its status matches its header. Review the diff afterward.

Library and worker runs print `pass` or `known-fail` per applicable case and totals per topic, with no ignored
helper or OS-excluded case presented as coverage. A known failure that still differs is expected; one that
**passes** fails the test with `UNEXPECTED PASS <case>: remove its known-fail marker`. Other differences fail with
expected and actual stdout. Launch failures and timeouts always fail, even on a known-failure case.

A case runs in its own process and is killed after 20 s, then fails as `timed out`. On Unix its entire process
group is also killed on completion; Windows currently kills only the shell process, as in the previous runner.

## Adding a case

Write the `.sh` with a leading comment naming the report section, run the bless command, read the new `.out`,
add a `known-fail` marker if the embedded shell does not match yet. When a fix lands, remove the marker (the test
tells you).

## Not covered

Interactive or nondeterministic, or not the shell's job:

- Wrapper behaviour of the `bash` tool (report section 3): no persistence between calls, the task spool limit,
  `timeout_secs`, `background: true`, the 5 s auto-background, the 128 exec calls per turn,
  the catastrophic-operation policy, hints on `sed -i`. They live in the harness, not in the shell. The shell-level
  part (`echo x > /` fails with status 1, exit codes, CRLF) is in `agent/`.
- `history`, `fc`, `bind`, `complete`, `fg`/`bg` with a terminal, `select` with input (`select` only has to parse),
  `read -t` against a terminal, `( exec 0</dev/tty )`: need a tty.
- Host-specific `$HOME`, `$TEMP`, `$PATH` values, `LC_ALL`, `SHELL`: the runner uses a controlled environment
  rather than testing a user's login profile. The default `LANG=C.UTF-8` is covered (Windows only).
- Section 7, the harness tools `util`, `glob`, `grep`, `read`, `symbols`, `ls`, `batch`, `write`: tested in their
  own crates. The `util` relative-path bug (WP4) belongs there.
- `bc`, `git`, `rg`, `fd`, `node`, `perl`, `gzip`, `unzip`, `python`, `curl`, `powershell` output, `tar` flavour
  differences, `time` values, `$RANDOM` values: not shell features or nondeterministic. `powershell` and `cmd`
  exit codes and CRLF are covered (Windows only).
- `stat`, `du -h`, `ls -l` sizes and times: only the fields that are stable.
- `find -ok`: prompts on stdin.
