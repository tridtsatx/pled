---
name: bug-report
description: File privacy-checked anonymous bug reports or product feedback via `pled bugreport` and `pled feedback`.
---

# Anonymous Bug Reports & Feedback

Use `"$PLED_EXE"` (`pled` may not be on `PATH`). Always preview first with `--dry-run`:

```bash
"$PLED_EXE" bugreport --dry-run --category tools --title "Short summary" --description "What happened and expected behavior"
"$PLED_EXE" bugreport --category tools --title "Short summary" --description "What happened and expected behavior"
"$PLED_EXE" feedback --category improvement "Suggestion text"
```

Categories:
- `bugreport`: `general`, `crash`, `ui`, `tools`, `provider`, `remote`, `performance`, `other`.
- `feedback`: `feature`, `improvement`, `ux`, `performance`, `other`.

Privacy rules:
- NEVER put user code, prompts, file paths, hostnames, emails, IPs, or credentials in `--title`, `--description`, or feedback text.
- The daemon automatically attaches only allowlisted tool names/statuses, coarse session counters, error kinds, crash locations, and scrubbed `WARN`/`ERROR` log lines, and blocks transmission if any secret, session ID, working directory, path, or session excerpt is detected.
- Passing `--no-diagnostics` omits session, tool, error, crash, and log diagnostics.
- Submitting without `--dry-run` always asks the user for confirmation and is disabled while ZDR is active.
