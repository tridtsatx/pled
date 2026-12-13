## GUI composer: the input box, its footer, attachments. Keys start with `composer-`.

## Placeholders and initial labels
composer-placeholder-idle = Ask Pled Harness
composer-placeholder-busy = Steer the turn
composer-model-select = Select model
composer-effort-default = Medium
# { $model } is the lead's full route, `provider/model`; the tooltip of the Fusion chip.
composer-fusion-tip-lead = Lead: { $model } (plans, delegates, reviews)
# { $model } is the sidekick's full route.
composer-fusion-tip-sidekick = Sidekick: { $model } (explores, implements, runs tests)

## Queued steers and attachments
# { $count } is the number of images in an image-only queued steer message.
composer-steer-images = { $count } image(s)
# { $preview } is the truncated text of a queued steer message.
composer-steer-queued = queued: { $preview }
composer-steer-delivered-hint = delivered at the next step
# { $index } is the 1-based sequence number of an unnamed pasted image.
composer-attach-image-name = Image { $index }
composer-attach-folder = folder
composer-attach-file = file
# { $size } is a formatted file size such as "14 KB".
composer-attach-file-sized = { $size } · file
# { $value } is a numeric size.
composer-size-bytes = { $value } B
composer-size-kb = { $value } KB
composer-size-mb = { $value } MB

## Footer controls, permission modes, and hints
composer-mode-shell-aria = Shell mode
composer-mode-build = Build
composer-mode-auto = Auto
composer-mode-plan = Plan
composer-mode-bypass = Bypass
composer-mode-build-desc = ask before edits and commands
composer-mode-auto-desc = auto-accept edits and safe commands
composer-mode-plan-desc = read-only, plan mode
composer-mode-bypass-desc = bypass permissions on
# { $mode } is the localized permission mode name.
composer-mode-aria = Permission mode: { $mode }
composer-scroll-to-change = Scroll to change
composer-shell-hint = runs in the project folder · Enter to run, Backspace to leave
# { $effort } is the reasoning effort label.
composer-effort-aria = Reasoning effort: { $effort }
composer-effort-tooltip-title = Reasoning effort
composer-esc-stop-hint = again to stop the turn
composer-action-queue = Queue

## Completion popups (/ commands and @ files)
composer-menu-chip-skill = skill
composer-menu-commands-title = Commands
composer-menu-commands-hint = Enter runs · Tab completes
composer-menu-commands-empty = No command matches. Esc closes.
composer-menu-chip-changed = changed
composer-menu-files-title = Files
composer-menu-files-hint = gitignore-aware · Enter inserts path
composer-menu-files-indexing = Indexing project files…
composer-menu-files-empty = No file matches. Keep typing a path, or Esc.
