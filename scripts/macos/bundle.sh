#!/bin/bash
# Runs ON THE MAC, started by scripts/release-macos.sh (macOS ships bash 3.2: no mapfile,
# no associative arrays). Steps, one per argument:
#   build     cargo build --release -p pled-harness --locked in $SRC (PLED_BUILD_VARIANT=macos)
#   bundle    Pled Harness.app (binary, Info.plist, icon), signed with the Developer ID Application
#             identity and the hardened runtime; then the signed .dmg (the app and an Applications
#             link on a background with an arrow, laid out by dmgbuild: see make_dmg)
#   verify    the checks printed in the report: codesign, spctl, the dmg layout, --version
#   notarize  notarytool + stapler for the app, the dmg rebuilt around the stapled app, notarytool +
#             stapler for the dmg
# Env: VERSION (required), SIGN_IDENTITY (default: the first "Developer ID Application" identity
# of the keychain; "-" signs ad hoc: Gatekeeper then asks the user once, nothing can be notarized),
# BUILD_ROOT (default ~/pled-harness-build: codeapp/, pgpui/, rush-p/, dist-macos/ live there), NOTARY_PROFILE (a `notarytool store-credentials` profile; notarize only),
# KEYCHAIN_PASSWORD_FILE (+ KEYCHAIN, default: the default keychain): a file on the Mac that holds
# the keychain's password, used to unlock it for codesign. An ssh session has no GUI login, so a
# locked keychain makes codesign fail with errSecInternalComponent. The password is read by
# `security` on the Mac and never printed or sent anywhere.
# PLAIN_DMG=1: the old plain image (hdiutil, no background, Finder's default layout) instead of
# dmgbuild's, for when dmgbuild cannot be installed (no network on the Mac, no python3).
set -euo pipefail

die() { echo "bundle: $*" >&2; exit 1; }
log() { printf '\n==> %s\n' "$*"; }

: "${VERSION:?VERSION is required}"
here="$(cd "$(dirname "$0")" && pwd)"
root="${BUILD_ROOT:-$HOME/pled-harness-build}"
src="$root/codeapp"
stage="$root/dist-macos"
app="$stage/Pled Harness.app"
dmg="$stage/pled-harness-$VERSION-aarch64-macos.dmg"
volname="Pled Harness"
venv="$root/venv-dmgbuild"

unlock_keychain() {
    local file="${KEYCHAIN_PASSWORD_FILE:-}" kc
    [ -n "$file" ] || return 0
    file="${file/#\~/$HOME}"
    [ -r "$file" ] || die "KEYCHAIN_PASSWORD_FILE $file is not readable"
    kc="${KEYCHAIN:-$(security default-keychain | tr -d ' "')}"
    kc="${kc/#\~/$HOME}"
    security unlock-keychain -p "$(cat "$file")" "$kc" || die "cannot unlock $kc"
}

identity() {
    local id="${SIGN_IDENTITY:-}"
    # "-" is an ad-hoc signature: no Developer ID, so no keychain and no secure timestamp.
    [ "$id" != "-" ] || { echo "-"; return; }
    [ -n "$id" ] || id="$(security find-identity -v -p codesigning | awk '/Developer ID Application/ { print $2; exit }')"
    [ -n "$id" ] || die "no 'Developer ID Application' identity in the keychain (security find-identity -v -p codesigning)"
    echo "$id"
}

# Apple's secure timestamp needs a Developer ID; an ad-hoc signature has none.
timestamp_flag() { if [ "$1" = "-" ]; then echo "--timestamp=none"; else echo "--timestamp"; fi; }

do_build() {
    log "build (variant macos)"
    cd "$src"
    PLED_BUILD_VARIANT=macos cargo build --release -p pled-harness --locked
    local said
    said="$(target/release/pled --version)"
    case "$said" in
        *" $VERSION"*) echo "  $said" ;;
        *) die "target/release/pled says '$said', expected version $VERSION" ;;
    esac
}

# dmgbuild (https://github.com/dmgbuild/dmgbuild) in a venv under ~/pled-harness-build: it writes the
# Finder's .DS_Store (window size, background, icon positions) without Finder, which an ssh
# session has no GUI for. pip picks the newest release the Mac's python3 supports (the system
# one is 3.9; dmgbuild 2.x wants 3.11, 1.6.5 is the last for 3.9). Installed once, kept.
ensure_dmgbuild() {
    if [ ! -x "$venv/bin/dmgbuild" ]; then
        log "install dmgbuild (venv $venv)"
        python3 -m venv "$venv" || die "cannot create a python venv (python3 missing? PLAIN_DMG=1 skips dmgbuild)"
        "$venv/bin/pip" install --quiet dmgbuild ||
            die "pip cannot install dmgbuild (no network? PLAIN_DMG=1 skips it)"
    fi
    echo "  dmgbuild $("$venv/bin/pip" show dmgbuild | awk '/^Version:/ { print $2 }')"
}

# The disk image around $app, signed: the app and a link to /Applications (drag to install) on
# the background of dmg-background.svg, laid out by dmg-settings.py. PLAIN_DMG=1: no layout.
make_dmg() {
    local id="$1" dir="$stage/dmg-root"
    rm -rf "$dmg"
    if [ "${PLAIN_DMG:-}" = 1 ]; then
        rm -rf "$dir"
        mkdir -p "$dir"
        ditto "$app" "$dir/Pled Harness.app"
        ln -s /Applications "$dir/Applications"
        hdiutil create -quiet -volname "$volname" -srcfolder "$dir" -fs HFS+ -format UDZO -ov "$dmg"
        rm -rf "$dir"
    else
        ensure_dmgbuild
        [ -f "$here/dmg/background.png" ] && [ -f "$here/dmg/background@2x.png" ] ||
            die "the dmg background is missing in $here/dmg (scripts/release-macos.sh renders it)"
        "$venv/bin/dmgbuild" -s "$here/dmg-settings.py" \
            -D "app=$app" -D "background=$here/dmg/background.png" "$volname" "$dmg"
    fi
    codesign --force --sign "$id" "$(timestamp_flag "$id")" "$dmg"
    codesign --verify --verbose=2 "$dmg"
}

do_bundle() {
    local id minos
    unlock_keychain
    id="$(identity)"
    log "bundle (identity $id)"
    mkdir -p "$stage"
    rm -rf "$app"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
    cp "$src/target/release/pled" "$app/Contents/MacOS/pled"
    # The lowest macOS the binary itself declares, so Info.plist and the binary agree.
    minos="$(otool -l "$app/Contents/MacOS/pled" | awk '/LC_BUILD_VERSION/ { f = 1 } f && /minos/ { print $2; exit }')"
    [ -n "$minos" ] || die "cannot read the minimum macOS version from the binary"
    sed "s/@VERSION@/$VERSION/g; s/@MINOS@/$minos/g" "$here/Info.plist.in" >"$app/Contents/Info.plist"
    plutil -lint "$app/Contents/Info.plist"
    iconutil -c icns "$here/pled-harness.iconset" -o "$app/Contents/Resources/pled-harness.icns"
    # Hardened runtime + secure timestamp (both are notarization requirements). The entitlements
    # file says why each entitlement is there. No --deep: the bundle has one executable.
    codesign --force --sign "$id" --options runtime "$(timestamp_flag "$id")" \
        --entitlements "$here/entitlements.plist" "$app"
    codesign --verify --deep --strict --verbose=2 "$app"
    make_dmg "$id"
    echo "  $dmg ($(du -h "$dmg" | cut -f1))"
}

do_verify() {
    log "codesign: app"
    codesign --verify --deep --strict --verbose=2 "$app" 2>&1
    codesign -dvv --entitlements - "$app" 2>&1 | grep -E 'Identifier|Authority|TeamIdentifier|flags|Timestamp|allow-' || true
    log "spctl: app (exec)"
    spctl -a -vv -t exec "$app" 2>&1 || true
    log "codesign + spctl: dmg"
    codesign --verify --verbose=2 "$dmg" 2>&1
    spctl -a -vv -t install "$dmg" 2>&1 || true
    log "dmg layout"
    local mnt
    mnt="$(mktemp -d "$stage/mnt.XXXXXX")"
    hdiutil attach -nobrowse -readonly -noautoopen -mountpoint "$mnt" "$dmg" >/dev/null
    ls -la "$mnt"
    if [ "${PLAIN_DMG:-}" = 1 ]; then
        echo "  Finder layout: none (plain image)"
    else
        # dmgbuild 1.x stores the background in a .background/ directory, 2.x as .background.tiff.
        [ -f "$mnt/.DS_Store" ] && { [ -d "$mnt/.background" ] || [ -f "$mnt/.background.tiff" ]; } ||
            die "the image has no .DS_Store or background: the Finder layout is missing"
        echo "  Finder layout: .DS_Store and the background present; icon positions (Iloc):"
        "$venv/bin/python" - "$mnt/.DS_Store" <<'PY' || echo "  (could not read the .DS_Store back; not fatal)"
import sys
from ds_store import DSStore
with DSStore.open(sys.argv[1], "r") as store:
    for entry in store:
        if entry.code == b"Iloc":
            print("   ", entry.filename, entry.value)
PY
    fi
    codesign --verify --deep --strict "$mnt/Pled Harness.app" && echo "  app inside the image: signature valid"
    "$mnt/Pled Harness.app/Contents/MacOS/pled" --version
    hdiutil detach -quiet "$mnt"
    rmdir "$mnt"
}

# notarytool submit --wait on $1; a verdict other than Accepted prints Apple's log and fails.
notarize() {
    local out id
    out="$(xcrun notarytool submit "$1" --keychain-profile "$NOTARY_PROFILE" --wait 2>&1)" || true
    echo "$out"
    case "$out" in
        *"status: Accepted"*) ;;
        *)
            id="$(echo "$out" | awk '/^ *id:/ { print $2; exit }')"
            [ -z "$id" ] || xcrun notarytool log "$id" --keychain-profile "$NOTARY_PROFILE" 2>&1 || true
            die "notarization of $1 was not accepted"
            ;;
    esac
}

do_notarize() {
    [ -n "${NOTARY_PROFILE:-}" ] || die "NOTARY_PROFILE is not set"
    xcrun notarytool history --keychain-profile "$NOTARY_PROFILE" >/dev/null 2>&1 ||
        die "no notarytool keychain profile '$NOTARY_PROFILE' on this Mac (xcrun notarytool store-credentials)"
    [ -d "$app" ] || die "$app is missing: run the build and bundle steps first"
    local id
    unlock_keychain
    id="$(identity)"
    log "notarize: the app"
    rm -f "$stage/app.zip"
    ditto -c -k --keepParent "$app" "$stage/app.zip"
    notarize "$stage/app.zip"
    rm -f "$stage/app.zip"
    xcrun stapler staple "$app"
    # The image is rebuilt around the stapled app, so the ticket travels with a dragged-out copy.
    log "notarize: the disk image"
    make_dmg "$id"
    notarize "$dmg"
    xcrun stapler staple "$dmg"
    xcrun stapler validate "$dmg"
}

[ $# -gt 0 ] || die "usage: bundle.sh build|bundle|verify|notarize..."
for step in "$@"; do
    case "$step" in
        build) do_build ;;
        bundle) do_bundle ;;
        verify) do_verify ;;
        notarize) do_notarize ;;
        *) die "unknown step '$step'" ;;
    esac
done
