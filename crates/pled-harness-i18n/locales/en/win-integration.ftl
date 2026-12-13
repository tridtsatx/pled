# `pled windows-integration install|uninstall`: what install.ps1 and the "Installed apps"
# entry run on Windows. Each finished step is printed as "  + <line>".

win-integration-shortcut-description = Pled Harness: coding agent
win-integration-no-exe = { $path } is not a file
win-integration-registry-failed = cannot write the registry key HKCU\{ $key }: { $error }
win-integration-shortcut-failed = cannot write the Start-menu shortcut: { $error }
win-integration-remove-failed = cannot remove { $path }: { $error }
win-integration-path-added = added { $dir } to the user PATH (new terminals see it)
win-integration-path-present = { $dir } is already in the user PATH
win-integration-path-removed = removed { $dir } from the user PATH
win-integration-shortcut = Start-menu shortcut { $path }
win-integration-shortcut-removed = removed the Start-menu shortcut { $path }
win-integration-links = pled:// links open in Pled Harness
win-integration-links-removed = removed the pled:// link handler
win-integration-entry = listed in Settings > Apps > Installed apps, which can uninstall it
win-integration-entry-removed = removed from Installed apps
win-integration-daemon-stopped = stopped the daemon
win-integration-daemon-stopped-busy = stopped the daemon, which was still busy ({ $work })
win-integration-daemon-stop-failed = could not stop the daemon ({ $error }); pled.exe may stay until it exits
win-integration-data-kept = kept { $path } (settings, logins and sessions); add --purge to delete it
win-integration-data-removed = deleted { $path }
win-integration-program-removed = { $path } is deleted as soon as this program exits
win-integration-program-removed-restart = { $path } is deleted at the next restart
win-integration-program-remove-by-hand = could not delete { $path } ({ $error }); delete it by hand
