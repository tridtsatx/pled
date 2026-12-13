#!/usr/bin/env bash
# Pled Harness for macOS (Apple Silicon): a signed `Pled Harness.app` in a signed .dmg, built on the
# Mac and copied back to dist/.
#
#   scripts/release-macos.sh [--step build|notarize|all] [--notary-profile NAME] [--no-sync]
#                            [--host HOST] [--plain-dmg] [-h]
#
# --step build (the default): syncs HEAD to the Mac, `cargo build --release -p pled-harness --locked`
#   there with PLED_BUILD_VARIANT=macos, assembles the .app (binary, Info.plist, .icns rendered
#   here from the icon in install.sh), signs it with the "Developer ID Application" identity and
#   the hardened runtime, wraps it in a .dmg (the app plus an Applications link on a background
#   with an arrow, window and icon positions fixed by dmgbuild, which is installed once into a
#   venv under ~/pled-harness-build; --plain-dmg: the old image without a layout), signs that,
#   checks everything on the Mac (codesign, spctl, the image layout, --version) and copies
#   dist/pled-harness-<version>-aarch64-macos.dmg + .sha256 back. spctl says "Unnotarized Developer ID"
#   at this point: that is expected until notarization.
# --step notarize: notarizes the app and then the image already built on the Mac (a build step
#   must have run for this version), staples both tickets, copies the stapled .dmg back.
#   Needs a notarytool keychain profile on the Mac, named by --notary-profile or $NOTARY_PROFILE;
#   without one it stops before doing anything, saying what the owner has to provide.
# --step all: build, then notarize.
#
# The Mac (`ssh mac`, passwordless, no sudo needed) keeps ~/pled-harness-build/codeapp (git: HEAD is sent as
# a `git bundle` of the commits it lacks, then `git reset --hard`) and ~/pled-harness-build/pgpui and
# ~/pled-harness-build/rush-p (pgpui, our GPUI fork, and rush-p, our brush fork, next to this repo:
# `git archive HEAD` unpacked into a fresh directory that replaces the old one, only when its commit
# changed). Only committed work is built: uncommitted changes are not
# sent. Everything the script leaves on the Mac is under ~/pled-harness-build. Other env:
# PLED_MAC_HOST (ssh host, default mac), PLED_MAC_ROOT (the build root under the Mac's home,
# default pled-harness-build), PLED_MAC_SSH_CONFIG (an ssh config file for reaching it),
# PLED_MAC_TOOLCHAIN (a rustup toolchain on the Mac, e.g. 1.100.1), PLED_SIGN_IDENTITY (hash or name; default: the first
# "Developer ID Application" identity of the Mac's keychain; "-" signs ad hoc, no notarization), PGPUI_DIR (default ../pgpui), RUSH_P_DIR (default ../rush-p),
# PLED_KEYCHAIN_PASSWORD_FILE (a file on the Mac with the signing keychain's password, and
# PLED_KEYCHAIN its path, default: the default keychain): an ssh session cannot unlock a
# keychain by itself, and codesign fails with errSecInternalComponent while it is locked.
#
# Needs here: git, ssh, scp, tar, sha256sum, rsvg-convert and magick (the icon, the dmg background).
# Needs on the Mac: python3 with venv and pip, and network for the first dmgbuild install.
set -euo pipefail

host="${PLED_MAC_HOST:-mac}"
step=build
sync=1
plain_dmg=0
profile="${NOTARY_PROFILE:-}"
# The build root on the Mac, relative to its home (PLED_MAC_ROOT, default pled-harness-build).
readonly remote_rel="${PLED_MAC_ROOT:-pled-harness-build}"
readonly remote_root="\$HOME/$remote_rel"

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
pgpui_dir="$(realpath -m "${PGPUI_DIR:-$repo_root/../pgpui}")"
rush_p_dir="$(realpath -m "${RUSH_P_DIR:-$repo_root/../rush-p}")"

die() { echo "release-macos: $*" >&2; exit 1; }
# PLED_MAC_SSH_CONFIG: an ssh config file for reaching the Mac (a jump host, a port), passed to
# ssh and scp with -F, so ~/.ssh/config needs no entry for it.
mac_ssh() { ssh ${PLED_MAC_SSH_CONFIG:+-F "$PLED_MAC_SSH_CONFIG"} "$@"; }
mac_scp() { scp ${PLED_MAC_SSH_CONFIG:+-F "$PLED_MAC_SSH_CONFIG"} "$@"; }
log() { printf '\n==> %s\n' "$*"; }

while [ $# -gt 0 ]; do
    case "$1" in
        --step) shift; step="${1:?--step needs build, notarize or all}" ;;
        --notary-profile) shift; profile="${1:?--notary-profile needs a profile name}" ;;
        --no-sync) sync=0 ;;
        --plain-dmg) plain_dmg=1 ;;
        --host) shift; host="${1:?--host needs an ssh host}" ;;
        -h|--help) sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" | sed '$d; s/^# \{0,1\}//'; exit 0 ;;
        *) die "unknown argument: $1" ;;
    esac
    shift
done
case "$step" in build|notarize|all) ;; *) die "unknown step '$step' (build, notarize or all)" ;; esac

# --- preflight -------------------------------------------------------------------------------

if [ "$step" != build ] && [ -z "$profile" ]; then
    cat >&2 <<EOF
release-macos: notarization needs a notarytool keychain profile, and none is configured.
What the owner has to provide (once, on the Mac, as the build user), either:
  xcrun notarytool store-credentials <profile> --apple-id <Apple ID> --team-id B64T2NF5RF \\
      --password <app-specific password from appleid.apple.com>
or an App Store Connect API key (Users and Access, Keys):
  xcrun notarytool store-credentials <profile> --key <AuthKey_XXXX.p8> --key-id <ID> --issuer <issuer UUID>
Then run again with NOTARY_PROFILE=<profile> (or --notary-profile <profile>).
EOF
    exit 2
fi

missing=()
for tool in git ssh scp tar sha256sum rsvg-convert magick; do
    command -v "$tool" >/dev/null 2>&1 || missing+=("$tool")
done
if [ ${#missing[@]} -gt 0 ]; then
    die "missing tools: ${missing[*]} (rsvg-convert: librsvg, magick: ImageMagick 7)"
fi
mac_ssh -o BatchMode=yes -o ConnectTimeout=10 "$host" true 2>/dev/null || die "cannot ssh to '$host' without a password"

cd "$repo_root"
head="$(git rev-parse HEAD)"
# The version of HEAD, the commit that is built (not of a working tree that may have moved on).
version="$(git show HEAD:Cargo.toml | sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' | head -1)"
[ -n "$version" ] || die "cannot read the version from Cargo.toml"
[ -z "$(git status --porcelain --untracked-files=no)" ] ||
    echo "release-macos: warning: uncommitted changes are not part of the build (HEAD ${head:0:7})" >&2

work="$(mktemp -d "${TMPDIR:-/tmp}/release-macos.XXXXXX")"
trap 'rm -rf "$work"' EXIT
mkdir -p dist

# --- icon ------------------------------------------------------------------------------------

# The Pled icon is embedded in install.sh (ICON_SVG='...'). Apple's grid: the 256-unit rounded
# square becomes an 824 px body on a transparent 1024 px canvas, then scaled to every iconset size.
make_iconset() { # dir
    local set="$1/pled-harness.iconset" master="$1/master.png" svg size px
    svg="$(sed -n "s/^ICON_SVG='\(.*\)'\$/\1/p" crates/pled-harness-relay/src/install.sh)"
    [ -n "$svg" ] || die "cannot find ICON_SVG in install.sh"
    mkdir -p "$set"
    printf '%s' "$svg" | rsvg-convert -w 824 -h 824 | magick png:- -background none -gravity center -extent 1024x1024 "PNG32:$master"
    for size in 16 32 128 256 512; do
        for px in "$size" "$((size * 2))"; do
            local name="icon_${size}x${size}.png"
            [ "$px" = "$size" ] || name="icon_${size}x${size}@2x.png"
            magick "$master" -filter Lanczos -resize "${px}x${px}" "PNG32:$set/$name"
        done
    done
}

# The disk image's background: scripts/macos/dmg-background.svg at 1x and 2x (dmgbuild finds the
# @2x file next to the 1x one and makes the Retina TIFF).
make_dmg_background() { # dir
    mkdir -p "$1/dmg"
    rsvg-convert -w 600 scripts/macos/dmg-background.svg >"$1/dmg/background.png"
    rsvg-convert -w 1200 scripts/macos/dmg-background.svg >"$1/dmg/background@2x.png"
}

# --- sync ------------------------------------------------------------------------------------

sync_codeapp() {
    local remote_head range bundle="$work/sync.bundle"
    remote_head="$(mac_ssh "$host" "git -C $remote_root/codeapp rev-parse HEAD 2>/dev/null" || true)"
    if [ "$remote_head" = "$head" ]; then
        echo "  codeapp: the Mac is at ${head:0:7}"
    else
        # Only the missing commits when the Mac's HEAD is an ancestor of ours, else all of HEAD.
        range=HEAD
        if [ -n "$remote_head" ] && git merge-base --is-ancestor "$remote_head" HEAD 2>/dev/null; then
            range="$remote_head..HEAD"
        fi
        git bundle create -q "$bundle" "$range"
        # A fresh build root gets an empty repository to fetch into.
        mac_ssh "$host" "mkdir -p $remote_root/codeapp && { git -C $remote_root/codeapp rev-parse --git-dir >/dev/null 2>&1 || git -C $remote_root/codeapp init -q; }"
        mac_scp -q "$bundle" "$host:$remote_rel/sync.bundle"
        mac_ssh "$host" "cd $remote_root/codeapp && git fetch -q $remote_root/sync.bundle HEAD && git reset -q --hard FETCH_HEAD && rm -f $remote_root/sync.bundle"
        echo "  codeapp: ${remote_head:0:7} -> ${head:0:7} ($(du -h "$bundle" | cut -f1) bundle)"
    fi
    [ "$(mac_ssh "$host" "git -C $remote_root/codeapp rev-parse HEAD")" = "$head" ] ||
        die "the Mac's codeapp is not at ${head:0:7} after the sync"
}

sync_pgpui() {
    [ -d "$pgpui_dir/.git" ] || [ -f "$pgpui_dir/.git" ] || die "no pgpui checkout at $pgpui_dir (PGPUI_DIR)"
    local rev
    rev="$(git -C "$pgpui_dir" rev-parse HEAD)"
    if [ "$(mac_ssh "$host" "cat $remote_root/pgpui/.synced-rev 2>/dev/null" || true)" = "$rev" ]; then
        echo "  pgpui: the Mac is at ${rev:0:7}"
        return
    fi
    mac_ssh "$host" "rm -rf $remote_root/pgpui.new && mkdir -p $remote_root/pgpui.new"
    # -m: files get the unpack time. git archive stamps them with the commit time, which can be
    # older than the last build: cargo would then call the changed sources fresh.
    git -C "$pgpui_dir" archive HEAD | mac_ssh "$host" "tar -x -m -C $remote_root/pgpui.new"
    mac_ssh "$host" "echo $rev > $remote_root/pgpui.new/.synced-rev && rm -rf $remote_root/pgpui.old &&
        { [ ! -e $remote_root/pgpui ] || mv $remote_root/pgpui $remote_root/pgpui.old; } &&
        mv $remote_root/pgpui.new $remote_root/pgpui && rm -rf $remote_root/pgpui.old"
    echo "  pgpui: now ${rev:0:7}"
}

sync_rush_p() {
    [ -d "$rush_p_dir/.git" ] || [ -f "$rush_p_dir/.git" ] || die "no rush-p checkout at $rush_p_dir (RUSH_P_DIR)"
    local rev
    rev="$(git -C "$rush_p_dir" rev-parse HEAD)"
    if [ "$(mac_ssh "$host" "cat $remote_root/rush-p/.synced-rev 2>/dev/null" || true)" = "$rev" ]; then
        echo "  rush-p: the Mac is at ${rev:0:7}"
        return
    fi
    mac_ssh "$host" "rm -rf $remote_root/rush-p.new && mkdir -p $remote_root/rush-p.new"
    # -m: files get the unpack time. git archive stamps them with the commit time, which can be
    # older than the last build: cargo would then call the changed sources fresh.
    git -C "$rush_p_dir" archive HEAD | mac_ssh "$host" "tar -x -m -C $remote_root/rush-p.new"
    mac_ssh "$host" "echo $rev > $remote_root/rush-p.new/.synced-rev && rm -rf $remote_root/rush-p.old &&
        { [ ! -e $remote_root/rush-p ] || mv $remote_root/rush-p $remote_root/rush-p.old; } &&
        mv $remote_root/rush-p.new $remote_root/rush-p && rm -rf $remote_root/rush-p.old"
    echo "  rush-p: now ${rev:0:7}"
}

# --- run -------------------------------------------------------------------------------------

remote_env="VERSION=$version BUILD_ROOT=$remote_root"
[ -z "${PLED_SIGN_IDENTITY:-}" ] || remote_env="$remote_env SIGN_IDENTITY=$(printf '%q' "$PLED_SIGN_IDENTITY")"
[ -z "${PLED_KEYCHAIN_PASSWORD_FILE:-}" ] || remote_env="$remote_env KEYCHAIN_PASSWORD_FILE=$(printf '%q' "$PLED_KEYCHAIN_PASSWORD_FILE")"
[ -z "${PLED_KEYCHAIN:-}" ] || remote_env="$remote_env KEYCHAIN=$(printf '%q' "$PLED_KEYCHAIN")"
[ -z "${PLED_MAC_TOOLCHAIN:-}" ] || remote_env="$remote_env RUSTUP_TOOLCHAIN=$(printf '%q' "$PLED_MAC_TOOLCHAIN")"
[ "$plain_dmg" = 0 ] || remote_env="$remote_env PLAIN_DMG=1"
[ -z "$profile" ] || remote_env="$remote_env NOTARY_PROFILE=$(printf '%q' "$profile")"
remote_steps=()
case "$step" in
    build) remote_steps=(build bundle verify) ;;
    notarize) remote_steps=(notarize verify) ;;
    all) remote_steps=(build bundle notarize verify) ;;
esac

log "release-macos $version (HEAD ${head:0:7}), step $step, host $host"
if [ "$step" != notarize ]; then
    if [ "$sync" = 1 ]; then
        log "sync"
        sync_codeapp
        sync_pgpui
        sync_rush_p
    fi
fi

log "upload the bundle scripts, the icon and the dmg background"
make_iconset "$work/macos"
make_dmg_background "$work/macos"
cp scripts/macos/bundle.sh scripts/macos/Info.plist.in scripts/macos/entitlements.plist \
    scripts/macos/dmg-settings.py "$work/macos/"
mac_ssh "$host" "mkdir -p $remote_root/dist-macos && rm -rf $remote_root/dist-macos/macos"
tar -c -C "$work" macos | mac_ssh "$host" "tar -x -C $remote_root/dist-macos"

mac_ssh "$host" "env $remote_env bash $remote_root/dist-macos/macos/bundle.sh ${remote_steps[*]}"

log "copy back"
name="pled-harness-$version-aarch64-macos.dmg"
mac_scp -q "$host:$remote_rel/dist-macos/$name" "dist/$name"
remote_sum="$(mac_ssh "$host" "shasum -a 256 $remote_root/dist-macos/$name" | awk '{ print $1 }')"
(cd dist && sha256sum "$name" >"$name.sha256")
[ "$(awk '{ print $1 }' "dist/$name.sha256")" = "$remote_sum" ] || die "the copy in dist/ differs from the one on the Mac"

log "done: $step"
ls -l "dist/$name"
cat "dist/$name.sha256"
if [ "$step" = build ]; then
    echo "not notarized: run with --step notarize and a notarytool profile (see -h) before publishing"
fi
