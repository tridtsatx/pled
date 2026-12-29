#!/bin/sh
# Pled Harness installer (the binary is `pled`): picks the build for this CPU and libc, checks its
# sha256 and installs it. Also updates, builds from source and uninstalls. On macOS (Apple Silicon)
# it installs `Pled Harness.app` from the published .dmg and links `pled` into the bin dir.
#   curl -fsSL https://pled.sh | sh
#   curl -fsSL https://pled.sh | sh -s -- [install|update|uninstall] [--channel stable|nightly] [--build] [--peek] [--yes] [--purge]
# Environment: PLED_INSTALL_BASE (downloads, default https://pled.sh), PLED_CHANNEL (stable|nightly),
# PLED_VARIANT (v4|v3|musl, Linux only), PLED_VERSION (default: the newest published), PLED_INSTALL_DIR
# (default /usr/local/bin as root, else ~/.local/bin; on macOS the app goes to /Applications as
# root, else ~/Applications), PLED_DESKTOP (GUI builds only: 1 adds a launcher entry,
# 0 skips it; default: when a graphical session is visible or the applications dir exists).
# Never uses sudo for the install, update or uninstall; --build may run the package manager
# through sudo/doas, after asking. Everything lives in main(), so a truncated download runs nothing.
set -eu

BASE=${PLED_INSTALL_BASE:-https://pled.sh}
CHANNEL=${PLED_CHANNEL:-stable}
TMP='' FLAGS='' LISTING='' LIBC='' PROG='' BDIR='' STAGE='' MNT='' MAC=0 ANDROID=0
APPNAME='Pled Harness.app'
CMD=install BUILD=0 PEEK=0 YES=0 PURGE=0 REMOVED=0
# Fancy output (colour, step lines, progress bar) only when stderr is a terminal; everything else
# gets the plain "pled-install: ..." lines. All output goes to stderr (stdout may be the pipe).
FANCY=0 BLD='' DIM='' RED='' GRN='' YEL='' RST='' HIDE='' SHOW=''
G_OK='+' G_BAD='x' G_WARN='!' BAR_ON='#' BAR_OFF='-' ARROW='->' DOT='-' BARW=30
# The awk comparison "is version a newer than b", handling optional -nightly.<stamp> suffixes.
AWK_GT='
    function gt(a, b,   x, y, n, m, i) {
        n = split(a, x, "."); m = split(b, y, ".")
        if (m > n) n = m
        for (i = 1; i <= n; i++) if (x[i] + 0 != y[i] + 0) return x[i] + 0 > y[i] + 0
        return 0
    }
    function cmp_ver(a, b,   ap, bp, an, bn) {
        an = split(a, ap, "-nightly."); bn = split(b, bp, "-nightly.")
        if (gt(ap[1], bp[1])) return 1
        if (gt(bp[1], ap[1])) return -1
        if (an > 1 && bn > 1) {
            if (gt(ap[2], bp[2])) return 1
            if (gt(bp[2], ap[2])) return -1
        } else if (an > 1) {
            return 1
        } else if (bn > 1) {
            return -1
        }
        return 0
    }'

say() { printf 'pled-install: %s\n' "$*" >&2; }
info() { if [ "$FANCY" != 1 ]; then say "$*"; fi; }
# A finished step: ok LABEL DETAIL (fancy mode only; plain mode has its own info lines).
ok() { if [ "$FANCY" = 1 ]; then printf '  %s%s%s %s%-9s%s %s\n' "$GRN" "$G_OK" "$RST" "$BLD" "$1" "$RST" "$2" >&2; fi; }
warn() { if [ "$FANCY" = 1 ]; then printf '  %s%s%s %s\n' "$YEL" "$G_WARN" "$RST" "$*" >&2; else say "warning: $*"; fi; }
# A side remark: dim in fancy mode, a plain line otherwise.
hint() { if [ "$FANCY" = 1 ]; then printf '  %s%s%s\n' "$DIM" "$*" "$RST" >&2; else say "$*"; fi; }
die() {
    stop_progress
    if [ "$FANCY" = 1 ]; then printf '\r\033[K  %s%s%s %s\n' "$RED" "$G_BAD" "$RST" "$*" >&2; else say "$*"; fi
    exit 1
}
# Stops the background progress job (if any) and wipes its line.
stop_progress() {
    if [ -n "$PROG" ]; then
        kill "$PROG" 2>/dev/null || true; wait "$PROG" 2>/dev/null || true
        PROG=''; printf '\r\033[K' >&2
    fi
}
# EXIT trap (also reached from INT/TERM): stop the job, show the cursor again, drop the temp file.
cleanup() {
    stop_progress
    if [ "$FANCY" = 1 ]; then printf '%s' "$SHOW" >&2; fi
    if [ -n "$MNT" ]; then
        hdiutil detach -quiet "$MNT" >/dev/null 2>&1 || hdiutil detach -quiet -force "$MNT" >/dev/null 2>&1 || true
        rmdir "$MNT" 2>/dev/null || true
    fi
    if [ -n "$STAGE" ]; then rm -rf "$STAGE"; fi
    if [ -n "$TMP" ]; then rm -f "$TMP"; fi
}

usage() {
    cat <<'EOF'
Pled Harness installer

Usage: curl -fsSL https://pled.sh | sh -s -- [command] [options]

Commands:
  install      install the newest build (the default)
  update       install the newest build over the installed one when it is newer
  uninstall    remove pled and its launcher entry or app (also: remove, delete)

Options:
  --channel <name>  release channel: stable (default) or nightly
  --build           build from source instead of downloading (install, update)
  --peek            show this script first and ask before running it
  --yes             answer yes to every question
  --purge           with uninstall: delete only known Pled Harness settings and data
  -h, --help        show this text

Examples:
  curl -fsSL https://pled.sh | sh
  curl -fsSL https://pled.sh | sh -s -- update
  curl -fsSL https://pled.sh | sh -s -- update --channel nightly
  curl -fsSL https://pled.sh | sh -s -- --peek
  curl -fsSL https://pled.sh | sh -s -- install --build
  curl -fsSL https://pled.sh | sh -s -- uninstall --purge

Environment: PLED_INSTALL_DIR, PLED_INSTALL_BASE, PLED_CHANNEL, PLED_VARIANT, PLED_VERSION, PLED_DESKTOP.
EOF
}

# Sets CMD, BUILD, PEEK, YES, PURGE, CHANNEL; anything unknown prints the usage and exits 2.
parse_args() {
    given=''
    expect_channel=0
    for arg in "$@"; do
        if [ "$expect_channel" = 1 ]; then
            CHANNEL=$arg
            expect_channel=0
            continue
        fi
        case $arg in
            install | update) CMD=$arg; given="$given $arg" ;;
            uninstall | remove | delete) CMD=uninstall; given="$given $arg" ;;
            --build) BUILD=1 ;;
            --peek) PEEK=1 ;;
            --yes) YES=1 ;;
            --purge) PURGE=1 ;;
            --channel) expect_channel=1 ;;
            --channel=*) CHANNEL=${arg#--channel=} ;;
            -h | --help) usage; exit 0 ;;
            *) say "unknown argument: $arg"; usage >&2; exit 2 ;;
        esac
    done
    [ "$expect_channel" = 0 ] || { say "--channel needs stable or nightly"; usage >&2; exit 2; }
    case $CHANNEL in stable | nightly) ;; *) say "unknown channel: $CHANNEL (stable or nightly)"; exit 2 ;; esac
    set -- $given
    if [ "$#" -gt 1 ]; then say "one command at a time: $given"; usage >&2; exit 2; fi
    if [ "$BUILD" = 1 ] && [ "$CMD" = uninstall ]; then say "--build goes with install or update"; usage >&2; exit 2; fi
    if [ "$PURGE" = 1 ] && [ "$CMD" != uninstall ]; then say "--purge goes with uninstall"; usage >&2; exit 2; fi
}

# Decides fancy vs plain and sets the styles. ASCII glyphs unless the locale says UTF-8.
init_ui() {
    [ -t 2 ] && [ -z "${NO_COLOR:-}" ] && [ "${TERM:-dumb}" != dumb ] || return 0
    FANCY=1
    BLD=$(printf '\033[1m') DIM=$(printf '\033[2m') RED=$(printf '\033[31m')
    GRN=$(printf '\033[32m') YEL=$(printf '\033[33m') RST=$(printf '\033[0m')
    HIDE=$(printf '\033[?25l') SHOW=$(printf '\033[?25h')
    case ${LC_ALL:-${LC_CTYPE:-${LANG:-}}} in
        *[Uu][Tt][Ff]-8* | *[Uu][Tt][Ff]8*)
            G_OK='✓' G_BAD='✗' G_WARN='!' BAR_ON='━' BAR_OFF='─' ARROW='→' DOT='·' ;;
    esac
    # Bar width: what is left of the terminal after the percent/size/speed text, 10..30 cells.
    cols=${COLUMNS:-}
    case $cols in '' | *[!0-9]*) cols=$(stty size <&2 2>/dev/null | awk '{ print $2 }') ;; esac
    case $cols in '' | *[!0-9]* | 0) cols=80 ;; esac
    BARW=$((cols - 40))
    if [ "$BARW" -gt 30 ]; then BARW=30; elif [ "$BARW" -lt 10 ]; then BARW=10; fi
}

# Prints the body of $1 on stdout. https only (TLS 1.2+) unless the URL is plain http://.
fetch() {
    if command -v curl >/dev/null 2>&1; then
        case $1 in
            https://*) curl -fsSL --proto '=https' --proto-redir '=https' --tlsv1.2 "$1" </dev/null ;;
            *) curl -fsSL "$1" </dev/null ;;
        esac
    elif command -v wget >/dev/null 2>&1; then
        case $1 in
            https://*)
                # busybox wget has no --https-only; it only speaks the scheme it was given.
                if wget --help 2>&1 | grep -q -- --https-only; then
                    wget -qO- --https-only "$1" </dev/null
                else
                    wget -qO- "$1" </dev/null
                fi
                ;;
            *) wget -qO- "$1" </dev/null ;;
        esac
    else
        die "need curl or wget"
    fi
}

# True when /dev/tty can be opened: questions are read from the terminal, never from the pipe
# that carries this script.
tty_ok() { ( : </dev/tty ) 2>/dev/null; }

# confirm QUESTION: `--yes` answers yes; without a terminal the answer is no (with a hint).
confirm() {
    [ "$YES" != 1 ] || return 0
    if ! tty_ok; then warn "no terminal to ask on; pass --yes to agree"; return 1; fi
    printf '  %s [y/N] ' "$1" >&2
    ans=''
    read -r ans </dev/tty || true
    case $ans in [yY] | [yY][eE][sS]) return 0 ;; esac
    return 1
}

# --peek: shows the script the site serves (in the pager on a terminal), then asks.
peek() {
    script=$(fetch "$BASE/install.sh") || die "cannot read $BASE/install.sh"
    pager=${PAGER:-less -R}
    if [ -t 1 ] && command -v "${pager%% *}" >/dev/null 2>&1; then
        printf '%s\n' "$script" | $pager || true
    else
        printf '%s\n' "$script" >&2
    fi
    confirm "Continue?" || die "stopped; nothing was changed"
}

# True when every CPU flag named is present in $FLAGS.
has_all() {
    for f in "$@"; do
        case " $FLAGS " in
            *" $f "*) ;;
            *) return 1 ;;
        esac
    done
}

# True when the system libc is musl, unknown, or glibc older than 2.28 (the v3/v4 builds' floor).
# Sets LIBC to a description of what it found.
needs_static() {
    LIBC='unknown libc'
    if [ -e /lib/ld-musl-x86_64.so.1 ]; then LIBC='musl libc'; return 0; fi
    out=$( (getconf GNU_LIBC_VERSION 2>/dev/null || ldd --version 2>&1 || true) | head -n 1)
    case $out in *[Mm][Uu][Ss][Ll]*) LIBC='musl libc'; return 0 ;; esac
    ver=$(printf '%s\n' "$out" | awk '{ print $NF }')
    case $ver in [0-9]*.[0-9]*) ;; *) return 0 ;; esac
    major=${ver%%.*}
    minor=${ver#*.}
    minor=${minor%%[!0-9]*}
    case $major$minor in '' | *[!0-9]*) return 0 ;; esac
    LIBC="glibc $ver"
    [ "$major" -gt 2 ] && return 1
    [ "$major" -eq 2 ] && [ "$minor" -ge 28 ] && return 1
    return 0
}

# Sets variant (v4, v3 or musl) and why (the reason, for the step line).
pick_variant() {
    FLAGS=$(awk '/^flags/ { print; exit }' /proc/cpuinfo 2>/dev/null || true)
    [ -n "$FLAGS" ] || die "cannot read the CPU flags from /proc/cpuinfo; set PLED_VARIANT to v4, v3 or musl"
    v3=0
    if has_all avx2 bmi1 bmi2 fma movbe f16c && { has_all abm || has_all lzcnt; }; then v3=1; fi
    [ "$v3" = 1 ] || die "this CPU is older than x86-64-v3; no pled build runs on it"
    if needs_static; then
        variant=musl
        case $LIBC in
            'unknown libc') why="libc not recognised $ARROW static build" ;;
            glibc*) why="$LIBC is older than 2.28 $ARROW static build" ;;
            *) why="$LIBC $ARROW static build" ;;
        esac
    elif has_all avx512f avx512bw avx512cd avx512dq avx512vl; then
        variant=v4 why="AVX-512 $ARROW v4 build"
    else
        variant=v3 why="AVX2 $ARROW v3 build"
    fi
}

# The highest published version in the site's listing ($LISTING = /downloads.json): of
# pled-harness-<version>-x86_64-linux-$1 for a variant, of pled-harness-<version>-aarch64-macos.dmg for
# `macos`, of pled-harness-<version>-aarch64-android for `android`, of pled-harness-src-<version>.tar.gz for `src`.
newest_version() {
    case $1 in
        src) pre='pled-harness-src-' post='\.tar\.gz' ;;
        macos) pre='pled-harness-' post='-aarch64-macos\.dmg' ;;
        android) pre='pled-harness-' post='-aarch64-android' ;;
        *) pre='pled-harness-' post="-x86_64-linux-$1" ;;
    esac
    if [ "$CHANNEL" = nightly ]; then
        ver_re='[0-9][0-9.]*-nightly\.[0-9][0-9.]*'
    else
        ver_re='[0-9][0-9.]*'
    fi
    {
        printf '%s\n' "$LISTING" |
            grep -o "\"name\" *: *\"$pre$ver_re$post\"" |
            sed "s/.*\"$pre\($ver_re\)$post\".*/\1/"
        case $1 in
            src | macos) ;;
            *)
                printf '%s\n' "$LISTING" |
                    grep -o "\"name\" *: *\"$pre$ver_re$post\\.tar\\.gz\"" |
                    sed "s/.*\"$pre\($ver_re\)$post\\.tar\\.gz\".*/\1/"
                ;;
        esac
    } | awk "$AWK_GT"'
        best == "" || cmp_ver($0, best) > 0 { best = $0 }
        END { print best }'
}

# True when version $1 is newer than $2 (supports optional -nightly.<stamp>).
is_newer() { awk -v a="$1" -v b="$2" "$AWK_GT"' BEGIN { exit !(cmp_ver(a, b) > 0) }'; }

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum < "$1" | awk '{ print $1 }'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 < "$1" | awk '{ print $1 }'
    else
        die "need sha256sum or shasum to verify the download"
    fi
}

# Sets SZ to the size of file $1 in bytes (GNU stat, BSD/macOS stat, then wc).
fsize() { SZ=$(stat -c %s "$1" 2>/dev/null || stat -f %z "$1" 2>/dev/null || wc -c < "$1"); SZ=${SZ##* }; }
# Sets MIB to $1 bytes in MiB with one decimal, integer math only.
mib() { t=$(($1 * 10 / 1048576)); MIB="$((t / 10)).$((t % 10))"; }

# Background job: redraws one line about 10 times a second until it is killed. $1 is the file being
# written, $2 its final size in bytes ('' when unknown: a spinner with the bytes so far instead).
progress() {
    n=0 b0=0 rate=0.0
    t0=$(date +%s)
    tot=''
    if [ -n "$2" ]; then mib "$2"; tot=$MIB; fi
    while :; do
        fsize "$1"; cur=$SZ
        if [ -n "$2" ] && [ "$cur" -gt "$2" ]; then cur=$2; fi
        now=$(date +%s)
        # Speed over the last whole second(s), so it does not jitter on every redraw.
        if [ "$now" -gt "$t0" ]; then mib $(((cur - b0) / (now - t0))); rate=$MIB; t0=$now b0=$cur; fi
        mib "$cur"
        if [ -n "$tot" ]; then
            fill=$((cur * BARW / $2))
            on='' off='' i=0
            while [ "$i" -lt "$BARW" ]; do
                if [ "$i" -lt "$fill" ]; then on=$on$BAR_ON; else off=$off$BAR_OFF; fi
                i=$((i + 1))
            done
            printf '\r\033[K  %s%s%s%s%s  %3d%%  %s/%s MiB  %s MiB/s' \
                "$GRN" "$on" "$DIM" "$off" "$RST" $((cur * 100 / $2)) "$MIB" "$tot" "$rate" >&2
        else
            case $((n % 4)) in 0) sp='|' ;; 1) sp='/' ;; 2) sp='-' ;; *) sp='\' ;; esac
            printf '\r\033[K  %s%s%s Downloading  %s MiB  %s MiB/s' "$GRN" "$sp" "$RST" "$MIB" "$rate" >&2
        fi
        n=$((n + 1))
        sleep 0.1 2>/dev/null || sleep 1
    done
}

# Downloads $1 into file $2; $3 is the expected size ('' = unknown). In fancy mode the fetch runs
# in the foreground (so Ctrl-C and its exit status behave natively) while progress() draws the bar
# from a background job that watches the file grow.
download() {
    if [ "$FANCY" != 1 ]; then fetch "$1" > "$2"; return; fi
    printf '%s' "$HIDE" >&2
    progress "$2" "$3" &
    PROG=$!
    rc=0; fetch "$1" > "$2" || rc=$?
    stop_progress; printf '%s' "$SHOW" >&2
    return "$rc"
}

# Downloads the published file $1 into $TMP and checks it against its .sha256.
get_file() {
    file=$1
    # The size comes from the listing's "name":"...","size":N entry; without it the bar is a spinner.
    total=$(printf '%s\n' "$LISTING" | grep -o "\"name\" *: *\"$file\" *, *\"size\" *: *[0-9]*" | sed 's/.*[^0-9]//')
    if [ "$CHANNEL" = nightly ]; then
        dl_prefix="$BASE/download/nightly"
    else
        dl_prefix="$BASE/download"
    fi
    download "$dl_prefix/$file" "$TMP" "$total" || die "download of $file failed"
    fsize "$TMP"; mib "$SZ"
    ok Download "$file $DOT $MIB MiB"
    sumfile=$(fetch "$dl_prefix/$file.sha256") || die "download of $file.sha256 failed"
    expected=$(printf '%s\n' "$sumfile" | awk 'NR == 1 { print $1 }' | tr 'A-F' 'a-f')
    case $expected in
        '' | *[!0-9a-f]*) die "$file.sha256 is not a sha256 digest" ;;
    esac
    [ "${#expected}" = 64 ] || die "$file.sha256 is not a sha256 digest"
    actual=$(sha256_of "$TMP")
    [ "$actual" = "$expected" ] || die "sha256 mismatch for $file (expected $expected, got $actual); nothing installed"
    ok Verify "sha256 ${actual%"${actual#????????????}"}... matches"
}

# Prints the XDG base dir named $1 (default $HOME/$2); nothing when neither is usable.
xdg_dir() {
    eval "xv=\${$1:-}"
    case $xv in
        /*) printf '%s\n' "$xv" ;;
        *) if [ -n "${HOME:-}" ]; then printf '%s\n' "$HOME/$2"; fi ;;
    esac
}

# Sets dir: PLED_INSTALL_DIR, else $PREFIX/bin on Termux, else /usr/local/bin as root, else ~/.local/bin.
pick_dir() {
    dir=${PLED_INSTALL_DIR:-}
    if [ -z "$dir" ]; then
        if [ -n "${TERMUX_VERSION:-}" ] && [ -n "${PREFIX:-}" ]; then
            dir=$PREFIX/bin
        elif [ "$(id -u)" = 0 ]; then
            dir=/usr/local/bin
        else
            [ -n "${HOME:-}" ] || die "HOME is not set; set PLED_INSTALL_DIR"
            dir=$HOME/.local/bin
        fi
    fi
    dir=${dir%/}
    [ -n "$dir" ] || die "bad PLED_INSTALL_DIR"
}

# Sets dest to the installed pled: $PLED_INSTALL_DIR/pled when that is set (and only there,
# so a test or a second install never touches the one on PATH), else the one on PATH, else the
# default dir's. '' when there is none.
find_installed() {
    dest=''
    if [ -n "${PLED_INSTALL_DIR:-}" ]; then
        cand=${PLED_INSTALL_DIR%/}/pled
        if [ -e "$cand" ]; then dest=$cand; fi
        return 0
    fi
    dest=$(command -v pled 2>/dev/null || true)
    case $dest in /*) ;; *) dest='' ;; esac
    if [ -z "$dest" ] || ! ours "$dest"; then
        pick_dir
        if [ -e "$dir/pled" ]; then dest=$dir/pled; fi
    fi
}

# Never probe an unknown `pled` by running it. Both hidden CLI commands are in
# Harness release and source builds, including installs predating this script.
harness_binary() {
    [ -f "$1" ] && [ ! -L "$1" ] &&
        LC_ALL=C grep -aFq 'mcp-bridge' "$1" && LC_ALL=C grep -aFq 'open-url' "$1"
}

harness_app() {
    [ -n "$1" ] && [ ! -L "$1" ] && [ ! -L "$1/Contents" ] && [ ! -L "$1/Contents/MacOS" ] &&
        grep -Fq '<key>CFBundleIdentifier</key><string>sh.pled.harness</string>' "$1/Contents/Info.plist" 2>/dev/null &&
        harness_binary "$1/Contents/MacOS/pled"
}

ours() {
    if [ -L "$1" ]; then
        [ "$(uname -s)" = Darwin ] && harness_app "$(app_of "$1")"
    else
        harness_binary "$1"
    fi
}

absent() { [ ! -e "$1" ] && [ ! -L "$1" ]; }

check_destination() {
    absent "$1" || ours "$1" || die "refusing to replace $1: not a Pled Harness installation"
}

# The Pled pixel P.
ICON_SVG='<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" shape-rendering="crispEdges"><rect width="256" height="256" rx="57" fill="#30362C" shape-rendering="geometricPrecision"/><path d="M64 56H160V72H184V136H168V152H104V200H64V56ZM104 88V120H144V88H104Z" fill="#D6DCAA" fill-rule="evenodd"/><path d="M64 56H104V88H64ZM144 72H184V104H160V88H144ZM104 120H136V152H104ZM64 152H104V184H64Z" fill="#A7B67F"/><path d="M64 104H104V120H64ZM136 56H152V88H136ZM152 120H168V136H152ZM80 136H96V152H80ZM80 184H96V200H80Z" fill="#F0DEB9"/><path d="M64 200H72V208H64ZM80 200H88V216H80ZM96 200H104V208H96Z" fill="#D6DCAA"/></svg>'

our_entry() {
    [ -f "$1" ] && [ ! -L "$1" ] &&
        [ "$(grep '^Name=' "$1")" = "Name=$2" ] && [ "$(grep '^Exec=' "$1")" = "Exec=$3" ]
}

our_icon() {
    [ -f "$1" ] && [ ! -L "$1" ] && printf '%s\n' "$ICON_SVG" | cmp -s - "$1"
}

# Do not follow a .tmp link or overwrite a user's existing temporary file.
write_desktop_file() {
    output=$1
    shift
    tmpfile=$(mktemp "$output.XXXXXX") || return 1
    if printf '%s\n' "$@" > "$tmpfile" && chmod 644 "$tmpfile" && mv -f "$tmpfile" "$output"; then
        return 0
    fi
    rm -f "$tmpfile"
    return 1
}

# Writes $1/applications/pled.desktop (launching $2) and its icon, so app launchers list Pled
# Harness, and next to it the hidden pled-url-handler.desktop that makes `pled://` links (the
# pairing link a phone or a web page shows) run `pled open-url`. The binary is already
# installed: a failure here only warns.
install_desktop_entry() {
    [ "$variant" != musl ] && [ "$variant" != android ] || return 0
    case ${PLED_DESKTOP:-} in
        0) return 0 ;;
        1) ;;
        *) [ -n "${WAYLAND_DISPLAY:-}${DISPLAY:-}" ] || [ -d "$1/applications" ] || return 0 ;;
    esac
    # Exec takes the path quoted; these would need desktop-entry escaping, so skip such a path.
    case $2 in
        *[\"\`\$\\%]*) warn "skipped the app-launcher entry: $2 has characters an Exec line cannot hold"; return 0 ;;
    esac
    icon=$1/icons/hicolor/scalable/apps/pled.svg
    entry=$1/applications/pled.desktop
    if ! absent "$entry" && ! our_entry "$entry" 'Pled Harness' "\"$2\""; then
        warn "left another launcher's $entry alone"; return 0
    fi
    if ! absent "$icon" && ! our_icon "$icon"; then
        warn "left another launcher's $icon alone"; return 0
    fi
    if mkdir -p "${icon%/*}" "${entry%/*}" &&
        write_desktop_file "$icon" "$ICON_SVG" &&
        write_desktop_file "$entry" '[Desktop Entry]' 'Type=Application' 'Name=Pled Harness' 'GenericName=Coding agent' \
            'Comment=Pled your case, not your wallet' "Exec=\"$2\"" "Icon=$icon" \
            'Terminal=false' 'Categories=Development;' 'Keywords=ai;agent;code;pled;'; then
        ok Launcher "$entry"
        info "added the app-launcher entry $entry"
    else
        warn "could not write the app-launcher entry under $1"
        return 0
    fi
    handler=$1/applications/pled-url-handler.desktop
    if ! absent "$handler" && ! our_entry "$handler" 'Pled Harness link handler' "\"$2\" open-url %u"; then
        warn "left another application's $handler alone"; return 0
    fi
    if [ "$(id -u)" != 0 ] && command -v xdg-mime >/dev/null 2>&1; then
        current=$(xdg-mime query default x-scheme-handler/pled 2>/dev/null) || {
            warn "cannot check the pled:// handler; left it alone"; return 0
        }
        case $current in
            '') ;;
            pled-url-handler.desktop)
                if absent "$handler"; then warn "kept the system pled:// handler"; return 0; fi ;;
            *) warn "kept the existing pled:// handler $current"; return 0 ;;
        esac
    fi
    if write_desktop_file "$handler" '[Desktop Entry]' 'Type=Application' 'Name=Pled Harness link handler' \
        'NoDisplay=true' "Exec=\"$2\" open-url %u" "Icon=$icon" 'Terminal=false' \
        'MimeType=x-scheme-handler/pled;'; then
        info "added the pled:// link handler $handler"
        # A root install is for every user: their own mimeapps.list is not ours to write.
        if [ "$(id -u)" != 0 ] && command -v xdg-mime >/dev/null 2>&1; then
            xdg-mime default pled-url-handler.desktop x-scheme-handler/pled >/dev/null 2>&1 ||
                warn "could not make Pled the handler of pled:// links (xdg-mime default failed)"
        fi
        if command -v update-desktop-database >/dev/null 2>&1; then
            update-desktop-database "${handler%/*}" >/dev/null 2>&1 || true
        fi
    else
        warn "could not write the pled:// link handler under $1"
    fi
}

# The closing report: PATH / shadowing hints, then in fancy mode the summary and what to do next.
# $1 install dir, $2 installed path, $3 the version line, $4 the verb (Installed or Updated).
finish() {
    case ":${PATH:-}:" in *":$1:"*) onpath=1 ;; *) onpath=0 ;; esac
    if [ "$onpath" = 0 ] && [ "$FANCY" != 1 ]; then
        say "$1 is not in your PATH; add this to your shell profile:"
        say "  export PATH=\"$1:\$PATH\""
    fi
    found=$(command -v pled 2>/dev/null || true)
    if [ -n "$found" ] && [ "$found" != "$2" ]; then
        warn "$found comes first in your PATH and shadows the new $2"
    fi
    [ "$FANCY" = 1 ] || return 0
    printf '\n  %s%s%s%s %s%s%s at %s\n\n  %sNext:%s\n' "$BLD" "$GRN" "$4" "$RST" "$BLD" "$3" "$RST" "$2" "$BLD" "$RST" >&2
    if [ "$onpath" = 0 ]; then
        printf '    export PATH="%s:$PATH"  %s# add to your shell profile%s\n' "$1" "$DIM" "$RST" >&2
    fi
    if [ "$variant" = musl ] || [ "$variant" = android ]; then
        printf '    %s%-20s%s %s# %s%s\n' "$BLD" 'pled run "prompt"' "$RST" "$DIM" 'run one turn' "$RST" >&2
    else
        printf '    %s%-20s%s %s# %s%s\n' "$BLD" pled "$RST" "$DIM" 'open the desktop app' "$RST" >&2
    fi
    printf '    %s%-20s%s %s# %s%s\n\n' "$BLD" 'pled setup <file>' "$RST" "$DIM" 'apply a shared setup' "$RST" >&2
}

# --- build from source ---------------------------------------------------------------------------

# Prints the command that installs a C and C++ toolchain here; fails when the package manager is
# not one of apt, dnf, pacman, zypper, xbps or apk.
deps_cmd() {
    if command -v apt-get >/dev/null 2>&1; then
        echo 'apt-get update && apt-get install -y build-essential pkg-config'
    elif command -v dnf >/dev/null 2>&1; then
        echo 'dnf install -y gcc gcc-c++ make pkgconf-pkg-config'
    elif command -v pacman >/dev/null 2>&1; then
        echo 'pacman -S --needed --noconfirm base-devel pkgconf'
    elif command -v zypper >/dev/null 2>&1; then
        echo 'zypper --non-interactive install gcc gcc-c++ make pkg-config'
    elif command -v xbps-install >/dev/null 2>&1; then
        echo 'xbps-install -Sy base-devel pkg-config'
    elif command -v apk >/dev/null 2>&1; then
        echo 'apk add build-base pkgconf'
    else
        return 1
    fi
}

# True when one of the names given is a command here.
have_any() { for t in "$@"; do command -v "$t" >/dev/null 2>&1 && return 0; done; return 1; }

# The crates compile C (ring, sqlite, lua, tree-sitter, mimalloc) and the GUI build C++ (FreeType,
# unless the system has it); the window system libraries are loaded at run time, so no -dev
# packages are needed. Missing compilers: show the install command and run it after a yes.
ensure_build_tools() {
    missing=''
    have_any cc gcc clang || missing="$missing C"
    if [ "$variant" != musl ]; then have_any c++ g++ clang++ || missing="$missing C++"; fi
    [ -n "$missing" ] || { ok Tools "C/C++ compilers found"; return 0; }
    cmd=$(deps_cmd) || die "no $missing compiler, and no apt, dnf, pacman, zypper, xbps or apk to install one; install it and run again"
    pre=''
    if [ "$(id -u)" != 0 ]; then
        if command -v sudo >/dev/null 2>&1; then pre='sudo '
        elif command -v doas >/dev/null 2>&1; then pre='doas '
        else die "no$missing compiler; as root run: $cmd"
        fi
    fi
    warn "no$missing compiler; installing the build tools needs:"
    if [ "$FANCY" = 1 ]; then printf '      %s%s%s\n' "$BLD" "$pre$cmd" "$RST" >&2; else say "  $pre$cmd"; fi
    confirm "Run it?" || die "the build tools are missing; nothing was changed"
    if tty_ok; then $pre sh -c "$cmd" </dev/tty >&2; else $pre sh -c "$cmd" </dev/null >&2; fi ||
        die "installing the build tools failed"
    ok Tools "installed"
}

# Makes `cargo` available: ~/.cargo/bin is added to PATH when it is there, else rustup is offered.
ensure_cargo() {
    if ! command -v cargo >/dev/null 2>&1 && [ -x "${HOME:-/nonexistent}/.cargo/bin/cargo" ]; then
        PATH=$HOME/.cargo/bin:$PATH
    fi
    if command -v cargo >/dev/null 2>&1; then ok Rust "$(command -v cargo)"; return 0; fi
    [ -n "${HOME:-}" ] || die "HOME is not set; cannot install Rust"
    warn "cargo is not installed"
    confirm "Install Rust with rustup (https://sh.rustup.rs, minimal profile, into ~/.cargo)?" ||
        die "building needs cargo; install Rust from https://rustup.rs and run again"
    # To a file first: a connection cut short must not run half a script.
    TMP=$(mktemp "${TMPDIR:-/tmp}/pled-rustup.XXXXXX") || die "cannot create a temp file"
    fetch https://sh.rustup.rs > "$TMP" || die "cannot download https://sh.rustup.rs"
    sh "$TMP" -y --profile minimal </dev/null >&2 || die "rustup failed"
    rm -f "$TMP"; TMP=''
    PATH=$HOME/.cargo/bin:$PATH
    command -v cargo >/dev/null 2>&1 || die "rustup finished but cargo is not in $HOME/.cargo/bin"
    ok Rust "installed with rustup"
}

# Downloads and builds the source of $version in $BDIR, leaving the binary in $built.
build_from_source() {
    cache=$(xdg_dir XDG_CACHE_HOME .cache)
    [ -n "$cache" ] || die "HOME is not set; cannot pick a build directory"
    command -v tar >/dev/null 2>&1 || die "need tar to unpack the source"
    ensure_build_tools
    ensure_cargo
    BDIR=$cache/pled-harness-build/$version
    mkdir -p "$BDIR" || die "cannot create $BDIR"
    TMP=$BDIR/.source.tar.gz.tmp
    get_file "pled-harness-src-$version.tar.gz"
    tar -xzf "$TMP" -C "$BDIR" || die "cannot unpack the source of $version"
    rm -f "$TMP"; TMP=''
    [ -f "$BDIR/pled-harness/Cargo.toml" ] || die "the source tarball has no pled-harness/Cargo.toml"
    need=$(sed -n 's/^rust-version *= *"\([0-9.]*\)".*/\1/p' "$BDIR/pled-harness/Cargo.toml" | head -n 1)
    have=$(rustc --version 2>/dev/null | awk '{ print $2 }')
    have=${have%%[!0-9.]*}
    if [ -n "$need" ] && [ -n "$have" ] && is_newer "$need" "$have"; then
        die "rustc $have is older than the $need this source needs; run: rustup update stable"
    fi
    if [ -f "$BDIR/pled-harness/crates/pled-daemon/Cargo.toml" ]; then
        built_split=1
    else
        built_split=0
    fi
    if [ "$built_split" = 0 ]; then
        feat=''
        [ "$variant" != musl ] || feat='--no-default-features --features acp,mimalloc'
        hint "building $name (this takes a while): cargo build --release -p pled-harness --locked $feat"
        (
            cd "$BDIR/pled-harness" || exit 1
            unset CARGO_ENCODED_RUSTFLAGS CARGO_BUILD_RUSTFLAGS
            CARGO_TARGET_DIR=$BDIR/pled-harness/target RUSTFLAGS='-C target-cpu=native' \
                exec cargo build --release -p pled-harness --locked $feat
        ) </dev/null >&2 || die "the build failed; the build tree stays in $BDIR, run again to resume"
    elif [ "$variant" = musl ]; then
        hint "building $name (this takes a while): pled-harness, pled-daemon, pled-doc-worker (musl)"
        (
            cd "$BDIR/pled-harness" || exit 1
            unset CARGO_ENCODED_RUSTFLAGS CARGO_BUILD_RUSTFLAGS
            CARGO_TARGET_DIR=$BDIR/pled-harness/target RUSTFLAGS='-C target-cpu=native' \
                cargo build --release --locked -p pled-harness -p pled-daemon --no-default-features --features acp,mimalloc &&
            CARGO_TARGET_DIR=$BDIR/pled-harness/target RUSTFLAGS='-C target-cpu=native' \
                cargo build --release --locked -p pled-doc-worker --no-default-features --features mimalloc
        ) </dev/null >&2 || die "the build failed; the build tree stays in $BDIR, run again to resume"
    else
        hint "building $name (this takes a while): cargo build --release --locked -p pled-harness -p pled-daemon -p pled-doc-worker"
        # RUSTFLAGS replaces the flags from any cargo config, as in scripts/release.sh. No
        # PLED_BUILD_VARIANT: a source build is `dev` and never replaces itself with a download.
        (
            cd "$BDIR/pled-harness" || exit 1
            unset CARGO_ENCODED_RUSTFLAGS CARGO_BUILD_RUSTFLAGS
            CARGO_TARGET_DIR=$BDIR/pled-harness/target RUSTFLAGS='-C target-cpu=native' \
                exec cargo build --release --locked -p pled-harness -p pled-daemon -p pled-doc-worker
        ) </dev/null >&2 || die "the build failed; the build tree stays in $BDIR, run again to resume"
    fi
    built_dir=$BDIR/pled-harness/target/release
    if [ "$built_split" = 1 ]; then
        for b in pled pled-daemon pled-doc-worker; do
            [ -f "$built_dir/$b" ] || die "the build left no $built_dir/$b"
        done
    else
        [ -f "$built_dir/pled" ] || die "the build left no $built_dir/pled"
    fi
    built=$built_dir/pled
    ok Compiled "$name $DOT target-cpu=native"
}

# --- macOS ---------------------------------------------------------------------------------------

# True on Apple Silicon, also from a Rosetta shell (where uname -m says x86_64).
mac_arm64() {
    [ "$(uname -m)" = arm64 ] || [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ]
}

# Prints the app bundle that link $1 points into (".../Pled Harness.app"), nothing otherwise.
app_of() {
    t=$(readlink "$1" 2>/dev/null || true)
    case $t in /*/"$APPNAME"/Contents/MacOS/pled) printf '%s\n' "${t%/Contents/MacOS/pled}" ;; esac
}

# Sets appdir: where Pled Harness.app lives. An install that is already there stays (the app the
# `pled` link points into), else /Applications as root, else ~/Applications.
pick_appdir() {
    appdir=''
    if [ -L "$dest" ]; then
        a=$(app_of "$dest")
        if [ -n "$a" ]; then appdir=${a%/*}; fi
    fi
    if [ -z "$appdir" ]; then
        if [ "$(id -u)" = 0 ]; then appdir=/Applications
        else
            [ -n "${HOME:-}" ] || die "HOME is not set; cannot pick an Applications folder"
            appdir=$HOME/Applications
        fi
    fi
}

# Downloads the .dmg $name, opens it read-only without a Finder window and installs the app in it:
# `ditto` keeps the code signature, the extended attributes and a stapled notarization ticket
# (cp -R can drop them), the new copy replaces the old one by rename, and $dest becomes a link to
# the binary inside the app, so the CLI and the app are one install. Sets $installed.
install_mac() {
    command -v hdiutil >/dev/null 2>&1 || die "need hdiutil to open the disk image"
    command -v ditto >/dev/null 2>&1 || die "need ditto to copy the app"
    pick_appdir
    absent "$appdir/$APPNAME" || harness_app "$appdir/$APPNAME" || die "refusing to replace a foreign $appdir/$APPNAME"
    mkdir -p "$appdir" || die "cannot create $appdir"
    [ -w "$appdir" ] || die "cannot write to $appdir (run as root to install into /Applications)"
    [ -w "$dir" ] || die "cannot write to $dir (set PLED_INSTALL_DIR, or run as root)"
    TMP=$(mktemp "${TMPDIR:-/tmp}/pled-install.XXXXXX") || die "cannot create a temp file"
    info "installing $name"
    get_file "$name"
    MNT=$(mktemp -d "${TMPDIR:-/tmp}/pled-mount.XXXXXX") || die "cannot create a mount point"
    hdiutil attach -nobrowse -readonly -noautoopen -mountpoint "$MNT" "$TMP" >/dev/null 2>&1 ||
        die "cannot open the disk image $name"
    [ -x "$MNT/$APPNAME/Contents/MacOS/pled" ] || die "$name holds no $APPNAME"
    # The same check as on Linux, before anything is replaced.
    installed=$("$MNT/$APPNAME/Contents/MacOS/pled" --version </dev/null 2>&1) ||
        die "the new $name does not run on this machine"
    installed=$(printf '%s\n' "$installed" | head -n 1)
    ok Check "$installed runs on this machine"
    stage=$(mktemp -d "$appdir/.pled-install.XXXXXX") || die "cannot stage the app in $appdir"
    new=$stage/new old=$stage/old
    ditto "$MNT/$APPNAME" "$new" || { rm -rf "$stage"; die "cannot copy the app to $appdir"; }
    hdiutil detach -quiet "$MNT" >/dev/null 2>&1 || hdiutil detach -quiet -force "$MNT" >/dev/null 2>&1 || true
    rmdir "$MNT" 2>/dev/null || true
    MNT=''
    check_destination "$dest"
    if ! absent "$appdir/$APPNAME"; then
        harness_app "$appdir/$APPNAME" && mv "$appdir/$APPNAME" "$old" ||
            { rm -rf "$stage"; die "cannot replace $appdir/$APPNAME"; }
    fi
    if ! mv "$new" "$appdir/$APPNAME"; then
        if [ -e "$old" ]; then mv "$old" "$appdir/$APPNAME" || true; fi
        rm -rf "$new"; die "cannot install $appdir/$APPNAME"
    fi
    rm -rf "$stage"
    ok Install "$appdir/$APPNAME"
    # A temp link renamed over $dest: there is never a moment without a pled.
    ln -s "$appdir/$APPNAME/Contents/MacOS/pled" "$dest.tmp.$$" && mv -f "$dest.tmp.$$" "$dest" ||
        { rm -f "$dest.tmp.$$"; die "cannot link $dest to the app"; }
    info "installed $installed at $appdir/$APPNAME, linked $dest"
}

# True on Android / Termux aarch64.
is_android() {
    [ "$(uname -s)" = Linux ] && [ "$(uname -m)" = aarch64 ] &&
        { [ -n "${TERMUX_VERSION:-}" ] || [ -e /system/bin/app_process ]; }
}

# --- install / update -------------------------------------------------------------------------

do_install() {
    src=''
    if [ "$BUILD" = 1 ]; then
        [ "$(uname -s)" = Linux ] || die "only Linux is supported; this is $(uname -s)"
        src=src
        variant=${PLED_VARIANT:-}
        case $variant in
            '')
                if needs_static; then variant=musl why="$LIBC $ARROW built without the GUI"
                else variant=native why="from source $ARROW with the GUI"; fi ;;
            musl) why="set by PLED_VARIANT $ARROW built without the GUI" ;;
            v4 | v3) variant=native why="from source $ARROW with the GUI" ;;
            *) die "PLED_VARIANT must be v4, v3 or musl" ;;
        esac
    elif [ "$(uname -s)" = Darwin ]; then
        mac_arm64 || die "only Apple Silicon (arm64) builds exist for macOS; this is $(uname -m)"
        MAC=1 variant=macos why="Apple Silicon $ARROW app bundle"
        src=macos
    elif is_android; then
        ANDROID=1 variant=android why="Android aarch64 $ARROW headless build"
        src=android
    else
        [ "$(uname -s)" = Linux ] && [ "$(uname -m)" = x86_64 ] ||
            die "only Linux x86_64, macOS arm64 and Android aarch64 builds exist; this is $(uname -s) $(uname -m); try --build"
        variant=${PLED_VARIANT:-}
        case $variant in
            '') pick_variant ;;
            v4 | v3 | musl) why="set by PLED_VARIANT" ;;
            *) die "PLED_VARIANT must be v4, v3 or musl" ;;
        esac
        src=$variant
    fi
    if [ "$MAC" = 1 ]; then sys='macOS arm64'
    elif [ "$ANDROID" = 1 ]; then sys='Android aarch64'
    else sys="Linux $(uname -m)"; fi
    if [ -n "$LIBC" ]; then sys="$sys $DOT $LIBC"; fi
    ok System "$sys"
    ok Build "$why"

    version=${PLED_VERSION:-}
    found_by="pinned by PLED_VERSION"
    if [ -z "$version" ]; then
        if [ "$CHANNEL" = nightly ]; then
            LISTING=$(fetch "$BASE/download/nightly/") || die "cannot read $BASE/download/nightly/"
        else
            LISTING=$(fetch "$BASE/downloads.json") || die "cannot read $BASE/downloads.json"
        fi
        version=$(newest_version "$src")
        found_by="newest published ($CHANNEL)"
    elif [ "$FANCY" = 1 ]; then
        # Only for the download size; a pinned version works without the listing.
        if [ "$CHANNEL" = nightly ]; then
            LISTING=$(fetch "$BASE/download/nightly/" 2>/dev/null) || LISTING=''
        else
            LISTING=$(fetch "$BASE/downloads.json" 2>/dev/null) || LISTING=''
        fi
    fi
    case $version in
        '') die "no pled $( [ "$BUILD" = 1 ] && echo source || echo "build for $variant") is published at $BASE" ;;
        *[!0-9A-Za-z._-]*) die "bad version: $version" ;;
    esac
    is_bundle=0
    if [ "$BUILD" = 1 ]; then name=pled-harness-$version-src
    elif [ "$MAC" = 1 ]; then name=pled-harness-$version-aarch64-macos.dmg
    elif [ "$ANDROID" = 1 ]; then
        bare=pled-harness-$version-aarch64-android
        bundle=$bare.tar.gz
        if printf '%s\n' "$LISTING" | grep -q "\"name\" *: *\"$bundle\""; then
            name=$bundle
            is_bundle=1
        else
            name=$bare
        fi
    else
        bare=pled-harness-$version-x86_64-linux-$variant
        bundle=$bare.tar.gz
        if printf '%s\n' "$LISTING" | grep -q "\"name\" *: *\"$bundle\""; then
            name=$bundle
            is_bundle=1
        elif [ -z "$LISTING" ] && ! is_newer 1.3.0 "$version"; then
            name=$bundle
            is_bundle=1
        else
            name=$bare
        fi
    fi
    ok Version "$version ($found_by)"

    verb=Installed
    if [ "$CMD" = update ]; then
        find_installed
        if [ -z "$dest" ]; then
            die "pled is not installed (looked in ${PLED_INSTALL_DIR:-PATH and the default directory}); run without update to install it"
        fi
        check_destination "$dest"
        cur=$("$dest" --version </dev/null 2>/dev/null | head -n 1) || cur=''
        curv=$(printf '%s\n' "$cur" | awk '{ print $2 }')
        curv=${curv%%+*}
        curv=${curv%%[!0-9A-Za-z.-]*}
        ok Installed "${cur:-$dest}"
        cur_ch=stable
        case $curv in *-nightly.*) cur_ch=nightly ;; esac
        current=0
        if [ -z "$curv" ]; then
            warn "cannot read the version of $dest; installing $version over it"
        elif [ -n "${PLED_VERSION:-}" ] || [ "$cur_ch" != "$CHANNEL" ]; then
            # A pinned version or channel switch is installed unless it is the exact version already there.
            [ "$curv" != "$version" ] || current=1
        else
            is_newer "$version" "$curv" || current=1
        fi
        if [ "$current" = 1 ]; then
            ok Update "pled $curv is up to date"
            info "pled $curv is up to date"
            return 0
        fi
        dir=${dest%/*}
        verb=Updated
    else
        pick_dir
        dest=$dir/pled
        check_destination "$dest"
    fi
    mkdir -p "$dir" || die "cannot create $dir"
    [ ! -d "$dest" ] || die "$dest is a directory"

    trap cleanup EXIT
    trap 'exit 1' HUP INT TERM
    if [ "$MAC" = 1 ]; then
        install_mac
    elif [ "$BUILD" = 1 ] || [ "$is_bundle" = 1 ]; then
        STAGE=$(mktemp -d "$dir/.pled-bundle.XXXXXX") ||
            die "cannot write to $dir (set PLED_INSTALL_DIR, or run as root)"
        if [ "$BUILD" = 1 ]; then
            build_from_source
            if [ "$built_split" = 1 ]; then
                bins="pled pled-daemon pled-doc-worker"
            else
                bins="pled"
            fi
            for b in $bins; do
                cp "$built_dir/$b" "$STAGE/$b" || die "cannot copy $b to $dir"
            done
        else
            bins="pled pled-daemon pled-doc-worker"
            command -v tar >/dev/null 2>&1 || die "need tar to unpack $name"
            TMP=$(mktemp "$dir/.pled-install.XXXXXX") ||
                die "cannot write to $dir (set PLED_INSTALL_DIR, or run as root)"
            info "installing $name"
            get_file "$name"
            tar -xzf "$TMP" -C "$STAGE" || die "cannot unpack $name"
            rm -f "$TMP"; TMP=''
        fi
        for b in $bins; do
            [ -f "$STAGE/$b" ] && [ ! -L "$STAGE/$b" ] || die "$name is missing $b"
            chmod 755 "$STAGE/$b"
        done
        installed=$("$STAGE/pled" --version </dev/null 2>&1) ||
            die "the new $name does not run on this machine$([ "$BUILD" = 1 ] || [ "$ANDROID" = 1 ] || echo "; try PLED_VARIANT=musl")"
        installed=$(printf '%s\n' "$installed" | head -n 1)
        if [ "$bins" != pled ]; then
            "$STAGE/pled-daemon" --version </dev/null >/dev/null 2>&1 ||
                die "the new pled-daemon in $name does not run on this machine"
            "$STAGE/pled-doc-worker" --version </dev/null >/dev/null 2>&1 ||
                die "the new pled-doc-worker in $name does not run on this machine"
        fi
        ok Check "$installed runs on this machine"

        check_destination "$dest"
        if [ "$bins" != pled ]; then
            mv -f "$STAGE/pled-daemon" "$dir/pled-daemon" || die "cannot install pled-daemon to $dir"
            mv -f "$STAGE/pled-doc-worker" "$dir/pled-doc-worker" || die "cannot install pled-doc-worker to $dir"
        fi
        mv -f "$STAGE/pled" "$dest" || die "cannot install to $dest"
        rm -rf "$STAGE"; STAGE=''
        ok Install "$dir"
        info "installed $installed at $dest"
    else
        TMP=$(mktemp "$dir/.pled-install.XXXXXX") ||
            die "cannot write to $dir (set PLED_INSTALL_DIR, or run as root)"
        info "installing $name"
        get_file "$name"

        chmod 755 "$TMP"
        # Catches an illegal-instruction build, or a noexec mount, before anything is replaced.
        installed=$("$TMP" --version </dev/null 2>&1) ||
            die "the new $name does not run on this machine$([ "$BUILD" = 1 ] || [ "$ANDROID" = 1 ] || echo "; try PLED_VARIANT=musl")"
        installed=$(printf '%s\n' "$installed" | head -n 1)
        ok Check "$installed runs on this machine"

        check_destination "$dest"
        mv -f "$TMP" "$dest" || die "cannot install to $dest"
        TMP=''
        ok Install "$dir"
        info "installed $installed at $dest"
    fi
    link=$dir/pled-harness
    if absent "$link"; then
        ln -s pled "$link" 2>/dev/null || warn "could not link $link"
    elif [ "$(readlink "$link" 2>/dev/null || true)" != pled ]; then
        warn "$link already exists; left alone"
    fi
    if [ -n "$BDIR" ]; then
        rm -rf "$BDIR"; rmdir "${BDIR%/*}" 2>/dev/null || true
    fi

    if [ "$MAC" = 1 ] || [ "$ANDROID" = 1 ]; then
        : # the app is the launcher entry; Android is headless
    elif [ "$(id -u)" = 0 ]; then
        install_desktop_entry /usr/local/share "$dest"
    elif [ -n "${XDG_DATA_HOME:-}" ] || [ -n "${HOME:-}" ]; then
        data=$(xdg_dir XDG_DATA_HOME .local/share)
        if [ -n "$data" ]; then install_desktop_entry "$data" "$dest"; fi
    fi
    finish "$dir" "$dest" "$installed" "$verb"
}

# --- uninstall -----------------------------------------------------------------------------------

# Removes file or link $1 when it is there; $2 = fatal (a root-owned file needs root, and this
# script never uses sudo) or only a warning.
remove_path() {
    [ -e "$1" ] || [ -L "$1" ] || return 0
    if rm -f "$1" 2>/dev/null; then
        REMOVED=$((REMOVED + 1))
        ok Removed "$1"
        info "removed $1"
    elif [ "$2" = fatal ]; then
        die "cannot remove $1 (owned by another user?); this installer never uses sudo: run it as root, or run: rm $1"
    else
        warn "cannot remove $1; remove it as its owner"
    fi
}

# Removes the app bundle $1; $2 = fatal or only a warning (a root-owned one needs root: this script
# never uses sudo).
remove_app() {
    if rm -rf "$1" 2>/dev/null && [ ! -e "$1" ]; then
        REMOVED=$((REMOVED + 1))
        ok Removed "$1"
        info "removed $1"
    elif [ "$2" = fatal ]; then
        die "cannot remove $1 (owned by another user?); this installer never uses sudo: run it as root, or run: rm -rf '$1'"
    else
        warn "cannot remove $1; remove it as its owner"
    fi
}

# xdg-mime has no unset. Remove just our desktop id from the scheme's lists,
# never a different default, another association or the whole mimeapps file.
unregister_mime() {
    [ -f "$1" ] && [ ! -L "$1" ] || return 0
    grep -Eq '^x-scheme-handler/pled=([^;]*;)*pled-url-handler\.desktop(;|$)' "$1" || return 0
    tmpfile=$(mktemp "$1.XXXXXX") || { warn "cannot update $1"; return 0; }
    if awk '
        /^x-scheme-handler\/pled=([^;]*;)*pled-url-handler\.desktop(;|$)/ {
            prefix = "x-scheme-handler/pled="
            n = split(substr($0, length(prefix) + 1), ids, ";")
            kept = ""
            for (i = 1; i <= n; i++)
                if (ids[i] != "" && ids[i] != "pled-url-handler.desktop") kept = kept ids[i] ";"
            if (kept != "") print prefix kept
            next
        }
        { print }
    ' "$1" > "$tmpfile" && mv -f "$tmpfile" "$1"; then return 0; fi
    rm -f "$tmpfile"
    warn "cannot update $1"
}

remove_desktop_entry() {
    [ -n "$1" ] || return 0
    entry=$1/applications/pled.desktop
    icon=$1/icons/hicolor/scalable/apps/pled.svg
    handler=$1/applications/pled-url-handler.desktop
    if our_entry "$entry" 'Pled Harness' "\"$2\""; then
        remove_path "$entry" warn
        if our_icon "$icon"; then remove_path "$icon" warn; fi
    fi
    if our_entry "$handler" 'Pled Harness link handler' "\"$2\" open-url %u"; then
        if [ "$(id -u)" != 0 ]; then
            config=$(xdg_dir XDG_CONFIG_HOME .config)
            if [ -n "$config" ]; then unregister_mime "$config/mimeapps.list"; fi
            unregister_mime "$1/applications/mimeapps.list"
        fi
        remove_path "$handler" warn
        if command -v update-desktop-database >/dev/null 2>&1; then
            update-desktop-database "${handler%/*}" >/dev/null 2>&1 || true
        fi
    fi
}

# The trailing slash marks an exclusive Harness subtree. Never recurse into
# a file slot, a shared root (including themes), or through a symlink.
purge_items() {
    root=$1
    shift
    for item do
        path=$root/${item%/}
        [ ! -L "$path" ] || continue
        case $item in
            */) if [ -d "$path" ]; then rm -rf "$path" || warn "cannot remove $path"; fi ;;
            *) if [ -f "$path" ] || [ -S "$path" ]; then remove_path "$path" warn; fi ;;
        esac
    done
    rmdir "$root" 2>/dev/null || true
}

# Keep in step with pled-harness-config/src/paths.rs. Pass paths as arguments,
# not a newline-delimited deletion list: an XDG path can itself contain a newline.
profile_dir() {
    [ -n "$3" ] && [ ! -L "$3" ] && [ -d "$3" ] || return 0
    if [ "$1" = list ]; then printf '%s\n' "$3"; return 0; fi
    case $2 in
        config) purge_items "$3" config.toml config.toml.bak config.toml.migrated providers.toml \
            keybindings.toml memory.md memory.db memory.db-wal memory.db-shm memory.db-journal \
            locales/ skills/ commands/ agents/ ;;
        data) purge_items "$3" pled.db pled.db-wal pled.db-shm pled.db-journal pled.db.pre-nightly images/ antigravity/ ;;
        state) purge_items "$3" auth.json prefs.toml gui_prefs.json \
            daemon.log daemon.log.1 client.log client.log.1 acp.log acp.log.1 history.jsonl \
            dns-pick.json update.json update-pending.json http1-hosts.json remote-device.json telemetry-id telemetry-state.json \
            telemetry-crashes.json heartbeat-token render-metrics.json gui-render-metrics.json \
            tasks/ tool-output/ remote/ remotes/ calibration/ ;;
        cache)
            # Legacy git caches use a decimal u64 fingerprint, not arbitrary git-* files.
            for git_cache in "$3"/git-[0-9]*.v1.json; do
                fingerprint=${git_cache##*/git-}
                fingerprint=${fingerprint%.v1.json}
                case $fingerprint in *[!0-9]*) continue ;; esac
                if [ -f "$git_cache" ] && [ ! -L "$git_cache" ]; then remove_path "$git_cache" warn; fi
            done
            purge_items "$3" catalog.json reference-models.json.zst promos.json \
                models.v1.json plugins.v1.json marketplace.v1.json mcp.v1.json sessions.v1.json commands.v1.json \
                mcp/ marketplace/ plugins/ ;;
        run) purge_items "$3" daemon.sock daemon.pid claude/ ;;
    esac
}

pled_dirs() {
    config=$(xdg_dir XDG_CONFIG_HOME .config)
    data=$(xdg_dir XDG_DATA_HOME .local/share)
    state=$(xdg_dir XDG_STATE_HOME .local/state)
    cache=$(xdg_dir XDG_CACHE_HOME .cache)
    case ${XDG_RUNTIME_DIR:-} in
        /*) profile_dir "$1" run "$XDG_RUNTIME_DIR/pled" ;;
        *) if [ "$(uname -s)" = Darwin ]; then
               if [ -n "$state" ] && [ ! -L "$state/pled" ]; then profile_dir "$1" run "$state/pled/run"; fi
           elif [ -n "${TMPDIR:-}" ]; then
               profile_dir "$1" run "${TMPDIR%/}/pled-$(id -u)"
           else
               profile_dir "$1" run "/tmp/pled-$(id -u)"
           fi ;;
    esac
    profile_dir "$1" config "${config:+$config/pled}"
    profile_dir "$1" data "${data:+$data/pled}"
    profile_dir "$1" state "${state:+$state/pled}"
    profile_dir "$1" cache "${cache:+$cache/pled}"
}

do_uninstall() {
    purge=''
    if [ "$PURGE" = 1 ]; then
        dirs=$(pled_dirs list)
        if [ -z "$dirs" ]; then
            hint "no pled config, data, state or cache directories to delete"
        else
            if [ "$YES" != 1 ] && ! tty_ok; then die "--purge asks before deleting your settings and sessions, and there is no terminal; pass --yes"; fi
            say "--purge would delete known Pled Harness files under:"
            printf '%s\n' "$dirs" | sed 's/^/    /' >&2
            if confirm "Delete Harness settings, logins and sessions?"; then purge=yes
            else hint "kept those directories"; fi
        fi
    fi

    find_installed
    if [ -n "$dest" ] && ! ours "$dest"; then
        warn "$dest is not Pled Harness; left it and its launchers alone"
    elif [ -n "$dest" ]; then
        dir=${dest%/*}
        # A running daemon holds the binary and its socket; failure to stop it is not fatal.
        if command -v timeout >/dev/null 2>&1; then
            timeout 20 "$dest" daemon stop --force </dev/null >/dev/null 2>&1 || true
        else
            "$dest" daemon stop --force </dev/null >/dev/null 2>&1 || true
        fi
        # The app the link points into (macOS), read before the link goes.
        app=$(app_of "$dest")
        if ! ours "$dest"; then die "$dest changed during uninstall; left it alone"; fi
        remove_path "$dest" fatal
        for companion in pled-daemon pled-doc-worker; do
            cpath=$dir/$companion
            if [ -f "$cpath" ] && [ ! -L "$cpath" ]; then
                remove_path "$cpath" fatal
            fi
        done
        link=$dir/pled-harness
        if [ -L "$link" ]; then
            target=$(readlink "$link" 2>/dev/null || true)
            case $target in pled | "$dest") remove_path "$link" fatal ;; esac
        fi
        if [ "$(uname -s)" != Darwin ]; then
            remove_desktop_entry "$(xdg_dir XDG_DATA_HOME .local/share)" "$dest"
            if [ "$(id -u)" = 0 ]; then remove_desktop_entry /usr/local/share "$dest"; fi
        fi
    else
        pick_dir
        hint "no pled binary found${PLED_INSTALL_DIR:+ in $PLED_INSTALL_DIR}"
    fi
    if [ "$(uname -s)" = Darwin ]; then
        if harness_app "${app:-}"; then remove_app "$app" fatal; fi
        # No link to follow: look in the default spots (not when PLED_INSTALL_DIR names another install).
        if [ -z "${app:-}" ] && [ -z "${PLED_INSTALL_DIR:-}" ]; then
            for a in "${HOME:-/nonexistent}/Applications/$APPNAME" "/Applications/$APPNAME"; do
                if harness_app "$a"; then remove_app "$a" warn; fi
            done
        fi
    fi
    if [ -n "$purge" ]; then
        pled_dirs purge
    elif [ "$PURGE" != 1 ] && [ -n "$(pled_dirs list)" ]; then
        hint "kept your settings, logins and sessions; add --purge to delete them"
    fi
    if [ "$REMOVED" = 0 ] && [ -z "$purge" ]; then
        say "nothing to remove: pled is not installed"
    elif [ "$FANCY" = 1 ]; then
        printf '\n  %s%sUninstalled%s Pled Harness\n\n' "$BLD" "$GRN" "$RST" >&2
    else
        say "uninstalled"
    fi
}

# Git Bash / MSYS / Cygwin: there is no build for them, the Windows one is installed by install.ps1.
# Hands the same command and flags to PowerShell (exec: this script ends here).
windows_handoff() {
    case $(uname -s) in
        MINGW* | MSYS* | CYGWIN*) ;;
        *) return 0 ;;
    esac
    if [ "$BUILD" = 1 ]; then die "--build is not supported on Windows; build from source in WSL2"; fi
    if [ "$PEEK" = 1 ]; then die "--peek is not supported on Windows; read $BASE/install.ps1 instead"; fi
    command -v powershell.exe >/dev/null 2>&1 ||
        die "powershell.exe not found; run this in PowerShell: irm https://pled.sh | iex"
    wargs=$CMD
    if [ "$CHANNEL" != stable ]; then wargs="$wargs --channel $CHANNEL"; fi
    if [ "$YES" = 1 ]; then wargs="$wargs --yes"; fi
    if [ "$PURGE" = 1 ]; then wargs="$wargs --purge"; fi
    hint "Windows detected; handing over to install.ps1 in PowerShell"
    exec powershell.exe -NoProfile -Command "iex \"& {\$(irm $BASE/install.ps1)} $wargs\""
}

main() {
    parse_args "$@"
    init_ui
    if [ "$FANCY" = 1 ]; then printf '\n  %sPled Harness%s  %sinstaller%s\n\n' "$BLD" "$RST" "$DIM" "$RST" >&2; fi
    case ${PLED_DESKTOP:-} in
        '' | 0 | 1) ;;
        *) die "PLED_DESKTOP must be 0 or 1" ;;
    esac
    case $BASE in
        https://*) ;;
        http://*) warn "$BASE is plain http; the sha256 comes from the same server" ;;
        *) die "PLED_INSTALL_BASE must start with https:// or http://" ;;
    esac
    BASE=${BASE%/}
    windows_handoff
    if [ "$PEEK" = 1 ]; then peek; fi
    if [ "$CMD" = uninstall ]; then do_uninstall; else do_install; fi
}

main "$@"
