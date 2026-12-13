## Sandbox: command, consent preview and Settings
app-cmd-sandbox-help = review sandbox access, approve or deny a project request, or revoke approval
sandbox-usage = Usage: /sandbox status | show | approve [code] | deny | revoke
sandbox-refreshing = Requested fresh sandbox status. Use /sandbox show to see the reply.
sandbox-no-pending = Nothing to approve: no project request is pending.
sandbox-denied = Project request denied. No extra access granted.
sandbox-nothing-to-deny = Nothing to deny.
sandbox-nothing-to-revoke = No approved project request to revoke.
sandbox-unavailable = The sandbox is not available in this session.
sandbox-changed = The project file or its requested access changed. Review it again with /sandbox status.
sandbox-approve-failed = Could not approve the request: { $reason }
sandbox-revoke-failed = Could not revoke approval: { $reason }
sandbox-network-on = network on
sandbox-network-off = network off
sandbox-network-limited = { $count ->
    [one] network limited to { $count } host
   *[other] network limited to { $count } hosts
    }
sandbox-status = sandbox { $mode } · { $network } · project { $root }
sandbox-degraded-strict = OS sandbox unavailable; commands are refused: { $reason }
sandbox-degraded-default = OS sandbox unavailable; commands run unconfined, file tools are still checked: { $reason }
sandbox-probe-bwrap-missing = bubblewrap (bwrap) is not installed; install the `bubblewrap` package
sandbox-probe-seatbelt-missing = { $tool } is missing; this macOS has no Seatbelt command-line runner
sandbox-probe-unsupported = no OS sandbox runner for this platform yet
sandbox-probe-spawn = cannot run { $tool }: { $error }
sandbox-probe-timeout = { $tool } did not finish its self-test in time
sandbox-probe-wait = waiting for { $tool } failed: { $error }
sandbox-probe-nested-proc = pled runs inside another sandbox or container that forbids a nested /proc mount
sandbox-probe-namespaces = unprivileged user namespaces are disabled or restricted on this host
sandbox-probe-bwrap-failed = bubblewrap cannot create the sandbox on this host
sandbox-probe-nested-seatbelt = pled already runs inside a Seatbelt sandbox, and macOS does not allow a nested one
sandbox-probe-seatbelt-failed = Seatbelt cannot create the sandbox on this host
sandbox-consent-notice = sandbox: review project access — /sandbox approve | /sandbox deny
sandbox-warning-notice = { $count ->
    [one] sandbox: { $count } warning — /sandbox status
   *[other] sandbox: { $count } warnings — /sandbox status
    }
sandbox-warning = warning: { $warning }
sandbox-tmp-failed = cannot create the private tmp dir { $path }: { $error }
sandbox-policy-retained = sandbox: could not re-resolve the policy; the previous one stays in force
sandbox-policy-failed = sandbox: could not resolve the policy ({ $reason })
sandbox-policy-blocked = sandbox: could not resolve the policy ({ $reason }); every read and write is refused until it can
sandbox-proxy-failed = sandbox: the network proxy could not start ({ $error }); commands that need the allowed hosts are refused
sandbox-proxy-missing = the network allowlist needs the session's proxy, which is not running
sandbox-setup-failed = cannot set up the sandbox: { $error }
sandbox-pending = The project requests extra access in { $file }:
sandbox-read = Read
sandbox-write = Write
sandbox-hosts = Network hosts
sandbox-confirm = To approve these grants: /sandbox approve { $sha }
sandbox-approved = Project request approved. Use /sandbox revoke to withdraw approval.
sandbox-incomplete = The complete list cannot be displayed. This request cannot be approved.
sandbox-builtin = built-in list
sandbox-bad-entry = { $origin }: ignored { $list } entry “{ $entry }”: { $reason }
sandbox-list-limit = { $origin }: only the first { $limit } entries of { $list } are considered. The rest are ignored.
sandbox-file-ignored = Project sandbox file ignored: { $reason }
sandbox-root-denied = The project { $root } is inside { $rule }. Access is denied.
sandbox-worktree-unverified = Cannot verify the Git worktree link in { $file }: { $reason }. To let Git write to this repository, add its directory to sandbox.allow_write.
sandbox-more-warnings = { $count } more not shown
settings-sandbox-project = Project sandbox file
settings-sandbox-scope = Approval applies to these grants in { $project }. Editing the file or changing a symlink target requires a new approval.
settings-sandbox-session = This session
settings-sandbox-waiting = Waiting for the daemon…
settings-sandbox-approve = Approve
settings-sandbox-deny = Deny
settings-sandbox-approved = Project sandbox file approved
settings-sandbox-revoke = Revoke
settings-sandbox-warnings = Warnings
