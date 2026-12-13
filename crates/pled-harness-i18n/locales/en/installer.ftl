## Pled Setup (pled-installer.exe): the Windows installer and uninstaller window.

installer-window-title = Pled Setup
# Small monospace label above the title.
installer-brand = PLED SETUP
# { $version }: the version that will be installed, e.g. 1.2.0.
installer-title-install = Pled Harness { $version }
installer-title-uninstall = Uninstall Pled Harness
installer-uninstall-intro = Stops Pled, removes the program, its Start-menu shortcut, PATH entry, pled:// link handler and Installed apps entry.
installer-dir-label = Install to
installer-dir-label-uninstall = Installed in
installer-dir-change = Change…
installer-dir-pick = Choose where to install Pled Harness
installer-option-shortcut = Add a Start-menu shortcut
installer-option-path = Add pled to my PATH (for terminals)
installer-option-links = Open pled:// links in Pled Harness
installer-option-purge = Also remove my Pled Harness settings, logins and sessions
installer-button-install = Install
installer-button-uninstall = Uninstall
installer-button-cancel = Cancel
installer-button-close = Close
installer-button-retry = Retry
installer-button-launch = Launch Pled
# { $base }: the release server, e.g. https://pled.sh.
installer-progress-listing = Looking up the latest release at { $base }…
# { $done } and { $total }: sizes such as 12.3 MiB.
installer-progress-download = Downloading  { $done } / { $total }
installer-progress-download-unknown = Downloading  { $done }
installer-progress-verify = Checking sha256 and that it runs here…
installer-progress-place = Putting pled.exe in place…
installer-progress-integrate = Adding the shortcut, PATH entry and link handler…
installer-progress-remove = Removing Pled Harness…
installer-done-install = Pled Harness is installed.
installer-done-uninstall = Pled Harness was removed.
# { $variant }: windows-v3 or windows-v2.
installer-error-no-build = No { $variant } build is published at { $base }.
installer-error-base = PLED_INSTALL_BASE must start with https:// or http:// (it is { $base }).
installer-error-client = Cannot set up the connection: { $error }
installer-error-write = Cannot write { $path }: { $error }
installer-error-no-home = The local application data folder is unknown; set PLED_INSTALL_DIR.
installer-error-task = The installer stopped unexpectedly: { $error }
installer-error-unsupported = Pled Setup is for Windows. On Linux and macOS run: curl -fsSL https://pled.sh | sh
installer-done-path = Open a new terminal to use the pled command.
# Printed by --silent; { $path }: the installed pled.exe.
installer-silent-installed = Pled Harness is installed: { $path }
# { $path }: pled.exe; { $error }: the system's reason.
installer-error-run = Cannot start { $path }: { $error }
# pled.exe windows-integration failed. { $status }: its exit status; { $output }: what it printed.
installer-error-integration = pled.exe could not finish ({ $status }): { $output }
installer-error-not-installed = Pled Harness is not installed in { $dir }.
installer-error-foreign-exe = { $path } is not recognized as Pled Harness. Setup will not replace or remove it. Choose a different installation folder.
installer-error-inspect = Cannot verify that { $path } belongs to Pled Harness: { $error }
installer-error-unsafe-uninstall = Update Pled Harness before uninstalling. This version can delete shared Pled IDE data.
# --help. { $program }: this file's name.
installer-help =
    Pled Setup: installs Pled Harness for this Windows user, no admin needed.

    Usage: { $program } [--uninstall] [--silent]

      no arguments   open the installer window
      --uninstall    open the uninstaller instead
      --silent       install (or uninstall) with the defaults, without a window;
                     the exit code tells the outcome
      -h, --help     show this text

    Environment: PLED_INSTALL_BASE (the release server, default https://pled.sh),
    PLED_INSTALL_DIR (the folder, default %LOCALAPPDATA%\Programs\Pled).
