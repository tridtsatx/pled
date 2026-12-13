## The terminal UI. Keys start with `tui-<screen>-`.

## Footer, row 2: the key hints and the status words beside them.

tui-footer-hint-search = { $key } search
tui-footer-hint-models = { $key } models
tui-footer-stop-all = stop all
tui-footer-ctrl-c-twice = ctrl+c again to exit · ctrl+d exit
tui-footer-esc-turn = again to stop the turn
tui-footer-esc-all = again to stop all
tui-footer-connecting = connecting
tui-footer-reconnecting = reconnecting
tui-footer-attempt = (attempt { $attempt })
tui-footer-disconnected = disconnected: { $reason }
tui-footer-permission = permission:
tui-footer-permission-keys = y allow · a session · n deny · e explain
tui-footer-follow = FOLLOW
tui-footer-name-main = main
tui-footer-name-agent = agent
tui-footer-name-task = task
tui-footer-cycle = ({ $key } to cycle)
tui-footer-verb-open = open
tui-footer-verb-follow = follow
tui-footer-verb-clear = clear
tui-footer-verb-pause = pause
tui-footer-verb-release = release
tui-footer-verb-back = back
tui-footer-verb-stop = stop
tui-footer-verb-scroll = scroll
tui-footer-verb-kill = kill
tui-footer-agents-done = { $count ->
    [one] { $count } agent done
   *[other] { $count } agents done
}
tui-footer-agents-running = { $count ->
    [one] ← { $count } agent
   *[other] ← { $count } agents
}
tui-footer-background = { $count } bg

# What each permission mode lets the agent do, footer row 2.
tui-mode-build = ask before edits and commands
tui-mode-auto = auto-accept edits and safe commands
tui-mode-plan = read-only, plan mode
tui-mode-bypass = bypass permissions on
tui-mode-name-build = Build
tui-mode-name-auto = Auto
tui-mode-name-plan = Plan
tui-mode-name-bypass = Bypass

## Footer, row 1: the session status line.

tui-status-no-session = no session
tui-status-context = ctx
tui-status-context-of = { $percent }% of { $window }
tui-status-tokens = tok
