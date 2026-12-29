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
# { $count } is the number of images and files in a queued steer message without text.
composer-steer-attachments = { $count } attachment(s)
# { $preview } is the truncated text of a queued steer message.
composer-steer-queued = queued: { $preview }
composer-steer-delivered-hint = delivered at the next step
# { $index } is the 1-based sequence number of an unnamed pasted image.
composer-attach-image-name = Image { $index }
composer-attach-file = file
# { $size } is a formatted file size such as "14 KB".
composer-attach-file-sized = { $size } · file
# { $value } is a numeric size.
composer-size-bytes = { $value } B
composer-size-kb = { $value } KB
composer-size-mb = { $value } MB
composer-size-gb = { $value } GB

## Attached files and folders (chips above the draft and in a sent message)
# { $size } is a formatted size such as "2.1 MB"; { $kind } is the file type below.
composer-attach-meta = { $size } · { $kind }
composer-kind-text = text
composer-kind-image = image
composer-kind-video = video
composer-kind-audio = audio
composer-kind-archive = archive
composer-kind-binary = binary
composer-kind-dir = folder
# { $name } is the name of the file or folder.
composer-attach-rejected-folder = Folders cannot be attached in a remote window: { $name }
# { $mib } is the limit in MiB.
composer-attach-rejected-large = { $name } is over the { $mib } MiB limit for files sent to a host
# { $mib } is the limit for all the files of one message, in MiB.
composer-attach-rejected-total = { $name } would take the files of this message over { $mib } MiB, the most a host takes at once: attach fewer or smaller files
composer-attach-rejected-missing = Cannot attach { $name }: it cannot be read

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

## Voice input
composer-voice-tooltip-title = Voice input
composer-voice-tooltip-desc = Click or tap Alt+V to toggle; hold Alt+V for push-to-talk
composer-voice-connecting = Starting…
composer-voice-live = Live
composer-voice-cancel = Cancel
composer-voice-done = Done
composer-voice-transcribing = Transcribing…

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

## Immediate send / steer actions
composer-action-send-now = Send now
composer-action-send-now-tooltip = Deliver at the next step without waiting for the whole turn; press Ctrl+Enter twice to interrupt and run now
composer-ctrl-enter-interrupt-hint = press again to interrupt and run now

## Pasted text attachments
composer-attach-pasted-meta = { $lines } lines · { $size }
composer-attach-pasted-tooltip = Click to view or edit pasted text
