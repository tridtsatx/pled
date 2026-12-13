## Words every frontend shares. Keys start with `common-`.

# The language's own name, shown in the language picker. Keep it in that language.
lang-name = English

common-reset = Reset
common-apply = Apply
common-clear = Clear
common-on = on
common-off = off
common-default = default
common-ago-now = just now
common-ago-minutes = { $count } min ago
common-ago-hours = { $count } h ago
common-ago-days = { $count } d ago

common-mcp-call-title = MCP: { $name }
common-mcp-call-detail =
    Server: { $server }
    Tool: { $tool }
    Arguments: { $arguments }
common-subagent-route-title = Authorize subagent route { $route }
common-subagent-route-detail = Subagent route { $route } differs from orchestrator route { $from }
common-sandbox-windows-partial = Windows restricts command file access through ACLs. Shared paths may remain accessible even in strict mode. Windows does not enforce network isolation: only programs that honor the proxy and offline settings are limited.
common-sandbox-windows-failed = Windows sandbox check failed: { $error }. Windows does not enforce network isolation
common-sandbox-windows-no-roots = Windows refused to start the command because no sandbox roots were resolved.
common-sandbox-default-unavailable = OS sandbox unavailable: { $reason }. Commands run unconfined; file tools are still checked (sandbox.mode in Settings > Sandbox).
common-sandbox-strict-unavailable = OS sandbox unavailable: { $reason }. Strict mode refuses to run commands without it. Fix the cause or set sandbox.mode to default or off in Settings > Sandbox.
common-sandbox-no-proxy = The sandbox network relay is unavailable on this platform. Commands that require it are refused.
