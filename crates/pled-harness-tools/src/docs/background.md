# Background work

Background tasks, bg, monitor, cron, resource limits.

## Commands that outlive a step
- `bash` with `background: true` returns `task_id: <id>` at once. Background
  commands have no timeout.
- A foreground `bash` still running after `exec.yield_after_secs` (default 5)
  moves to the background: the result says `moved to background as task <id>`
  with the latest output. Its timeout still applies (`timeout_secs`, default
  `exec.default_timeout_secs` = 3600).
- At most `exec.max_tasks` (default 64) commands run; further ones queue FIFO.
- Windows: final stdout/stderr keeps 1 MiB per stream per command, with a marker;
  excess is drained. Intermediate pipes and file redirects are not cut;
  command substitution has a separate 32 MiB cap.

## Notifications
Delivered between steps to the agent that started the task; an idle
orchestrator is woken. Never poll or sleep: keep working or end your turn.
- `<task_finished id label exit duration>` — the last 40 output lines, capped.
  Only for backgrounded tasks; a foreground result is the only report.
- `<task_stalled id label>` — no output or progress for `exec.stall_secs`
  (default 120); the task keeps running.

## `bg` actions
- `bg list` — `<id> <status> <label> <secs>s [progress]` per task.
- `bg status` — command, status, exit code, cwd, spool file, bytes.
- `bg tail` — last `lines` (default 80) of output.
- `bg kill` — kill the task.
- `bg progress` — report `current`/`total`/`percent`/`message` for a task you
  supervise.
There is no wait action: end the turn, or use `monitor`.

## `monitor`
Be told once when a condition becomes true. `monitor watch` with `condition`:
- `command_succeeds` — command exits 0 (`sh -c` on Unix, `cmd.exe /s /c`
  or `%COMSPEC%` on Windows, not the embedded shell);
- `process_gone` — no match: Unix uses `pgrep -f` on full command lines;
  Windows uses a case-insensitive substring of the executable name;
- `file_exists` — `path` exists;
- `file_matches` — `path` contains the substring `pattern` (first 256 KiB).
Relative paths resolve against the session cwd. Polls every
`poll_interval_secs` (default 5, min 1). A check that errors or exceeds 20s
ends the monitor as failed with no notice to you (see `monitor list`). On a
match it fires once: the orchestrator gets `Monitor <label> fired: …` and the
monitor ends. Also `monitor list`, `monitor stop`.
At most 32 per session. Monitors are not persisted: they die with the session
or a daemon restart. `watch` and `stop` pass the permission gate as a command
of risk Low (`command_succeeds`: the command's own risk and `bash:` rules).

## `cron`
Scheduled prompts, not a way to wait for something to finish.
- `cron add` — `name`, `schedule`, `prompt` (max 8000 chars). Schedule:
  `every 90s`/`every 30m`/`every 2h`/`every 1d`, or a 5- or 6-field cron
  expression in UTC (`0 3 * * *`). When due, `prompt` is sent to the session as
  a user message.
- `cron list` — jobs with the time to each next run. `cron remove` — by `job_id`.
At most 64 jobs per session. Jobs are stored and survive a daemon restart, and
fire without further approval, so `add` and `remove` pass the permission gate
(risk Low: asked in Build mode, refused in Plan mode).

## Resource guard
Machine-wide, on by default (`resources.enabled`).
- New commands and subagents are refused while free memory is under
  `resources.min_free_percent` (default 20) or free spool disk under
  `resources.min_free_disk_mb` (default 512). The error starts
  `low resources:`; wait for running commands to finish or stop one.
- Below the reserve minus `resources.overshoot_mb` for `resources.grace_secs`
  (default 10): the largest tree gets SIGTERM, then SIGKILL after
  `resources.term_wait_secs` (Windows: Ctrl-Break, then Job Object termination).
  Reason: `killed by Pled Harness resource guard: …`; reduce memory use and retry.
- `resources.max_process_percent` (default 0 = off) caps one process tree.
