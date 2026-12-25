# Background work

## Commands that outlive a step
- `bash` with `background: true` returns `task_id: <id>` immediately with no timeout.
- Foreground `bash` running past `exec.yield_after_secs` (default 5) backgrounds with `moved to background as task <id>` and keeps `timeout_secs` (default `exec.default_timeout_secs` = 3600).
- Up to `exec.max_tasks` (default 64) commands run; extra ones queue FIFO.
- Windows: final stdout/stderr keeps 1 MiB/stream (marked); pipes/redirects are uncut; command substitution caps at 32 MiB.

## Notifications
Delivered between steps; wakes an idle orchestrator. Never poll or sleep: keep working or end your turn.
- `<task_finished id label exit duration>` — last 40 output lines (capped), backgrounded tasks only.
- `<task_stalled id label>` — no output/progress for `exec.stall_secs` (default 120); task keeps running.

## `bg` actions
- `bg list` — `<id> <status> <label> <secs>s [progress]`.
- `bg status` — command, status, exit code, cwd, spool file, bytes.
- `bg tail` — last `lines` (default 80).
- `bg kill` — stop the task.
- `bg progress` — report `current`/`total`/`percent`/`message`.
No wait action: end the turn, or use `monitor`.

## `monitor`
One-shot condition watcher (`monitor watch` with `condition`):
- `command_succeeds` — exits 0 (`sh -c` on Unix, `cmd.exe /s /c` or `%COMSPEC%` on Windows).
- `process_gone` — no match (`pgrep -f` on Unix; case-insensitive exe substring on Windows).
- `file_exists` — `path` exists.
- `file_matches` — `path` contains substring `pattern` (first 256 KiB).
Relative paths resolve from cwd. Polls every `poll_interval_secs` (default 5, min 1). Errors or >20s checks fail silently (check `monitor list`). On match it fires `Monitor <label> fired: …` and ends. Also `monitor list`, `monitor stop`. Max 32/session; not persisted. `watch`/`stop` are risk Low (`command_succeeds` adds the command's risk and `bash:` rules).

## `cron`
Scheduled prompts (not for waiting):
- `cron add` — `name`, `schedule` (`every 90s`/`every 30m`/`every 2h`/`every 1d` or 5-/6-field UTC cron), `prompt` (max 8000 chars); fires as a user message.
- `cron list` — jobs with next run time. `cron remove` — by `job_id`.
Max 64/session, persisted across restarts; `add`/`remove` are risk Low (asked in Build, refused in Plan).

## Resource guard
Machine-wide, on by default (`resources.enabled`).
- New commands/subagents refuse while free RAM < `resources.min_free_percent` (default 20, `0 = off`), spool disk < `resources.min_free_disk_mb` (default 512, `0 = off`), or < `resources.min_free_disk_percent` (default `0 = off`). Error starts `low resources:`; wait, stop a command, or change settings live.
- Below reserve minus `resources.overshoot_mb` for `resources.grace_secs` (default 10): largest tree gets SIGTERM, then SIGKILL after `resources.term_wait_secs` (Windows: Ctrl-Break, then Job Object termination). Reason: `killed by Pled Harness resource guard: …`.
- `resources.max_process_percent` (default `0 = off`) caps one process tree.
