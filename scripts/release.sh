#!/usr/bin/env bash
# Portable, profile-guided Pled Harness release binaries for x86_64 Linux, plus the Windows
# cross builds (win-v3, win-v2).
#
#   scripts/release.sh [--no-pgo] [--levels v3,v4,musl,win-v3,win-v2,win-setup]
#                      [--step all|instrument|train|final] [--no-gui-training] [-h]
#
# For each CPU level (x86-64-v3, x86-64-v4) it builds with `cargo zigbuild` against glibc 2.28
# (so the binary runs on old distributions) in its own target dir, and unless --no-pgo:
#   instrumented build -> scripts/pgo/train.sh (offline, mock model) -> llvm-profdata merge
#   -> profile-guided build. Each level trains on its own profile: a profile recorded for one
#   target-cpu matches code built for another poorly.
# The result is checked (glibc symbols, NEEDED libraries, target-cpu evidence, --version) and
# copied to dist/pled-harness-<version>-x86_64-linux-<level> with a .sha256 next to it.
#
# The level `musl` (opt in: --levels musl, or v3,v4,musl for everything) is a different kind of
# artifact: a fully static x86_64-unknown-linux-musl binary for Alpine and any other Linux. It is
# built with cargo-zigbuild too, but WITHOUT the GPUI GUI (`--no-default-features --features
# acp,mimalloc`): a static executable cannot dlopen the window libraries (xkbcommon, xcb, wayland,
# vulkan). This headless build includes the daemon, `pled run`, ACP and remote control.
# mimalloc replaces musl's malloc, which is slow under contention. Code targets x86-64-v3, thin
# LTO comes from the release profile. No PGO: profiles are per binary, and training needs the
# GUI path and the glibc runtime of the instrumented build; the musl binary is built once (and
# only in --step all or final). Output: dist/pled-harness-<version>-x86_64-linux-musl + .sha256,
# checked as static (no NEEDED entries, `file` says statically linked) and that --version runs.
#
# The levels `win-v3` and `win-v2` (in the default list) are the Windows client builds:
# bare .exe files for x86_64-pc-windows-msvc, cross-built on Linux with cargo-xwin (which
# fetches the MSVC CRT and SDK once). win-v3 targets x86-64-v3 (AVX2), win-v2 the baseline
# x86-64-v2 for older CPUs. Same release profile as the Linux builds, no PGO (no profile for
# another target), no runtime check (a Windows binary does not run here): the output is
# dist/pled-harness-<version>-x86_64-windows-v3(.exe) and ...-v2(.exe) + .sha256, checked for
# the target-cpu in the build fingerprint and the matching instruction set. The installer
# (install.ps1) puts them at %LOCALAPPDATA%\Programs\Pled\pled.exe.
#
# The level `win-setup` (in the default list) is Pled Setup, the graphical Windows installer
# (crates/pled-harness-installer, binary pled-installer.exe): cross-built with cargo-xwin like
# the client, for the baseline x86-64 so it starts on every CPU it installs for. It is published
# as dist/pled-harness-<version>-x86_64-windows-setup.exe + .sha256 and checked to be a GUI
# subsystem executable. It downloads the win-v3 or win-v2 build itself; self-update never picks it.
#
# The build env carries PLED_BUILD_VARIANT=v3|v4|musl: the binary reads it with option_env!
# (pled_harness_config::BUILD_VARIANT) to know which published file an update replaces it with.
# Builds without it are `dev` and never update themselves.
#
# Needs: cargo + rustc, zig and cargo-zigbuild (see the hints printed when missing),
# cargo-xwin (install.ps1's Windows builds), llvm-objdump (llvm-tools), llvm-profdata,
# objdump/readelf, python3, git, and a host CPU that runs the level being
# trained (v4 needs AVX-512). A full run builds the workspace several times (thin LTO): expect
# most of an hour. --step runs one PGO step per level (instrument, train, final) so each fits a
# time-boxed job; a step that needs an earlier one's output says so. A cargo build cut short
# resumes where it stopped when the same step runs again. Other env: CARGO_TARGET_DIR (base for the per-level
# dirs, default ./target), PGO_TRAIN_ARGS (extra train.sh options, e.g. --require-gui).
set -euo pipefail
# A failure inside `$(…)` must stop the script too (bash drops errexit in substitutions).
shopt -s inherit_errexit

readonly GLIBC_FLOOR=2.28
readonly TRIPLE=x86_64-unknown-linux-gnu
readonly PROFILE=release
readonly MUSL_TRIPLE=x86_64-unknown-linux-musl
readonly WIN_TRIPLE=x86_64-pc-windows-msvc
# The default features of crates/pled-harness minus `gui` (keep in sync), plus the allocator.
readonly MUSL_FEATURES=acp,mimalloc
# Libraries a dist binary may list as NEEDED; anything else (xcb, xkbcommon, ...) is a bug.
readonly ALLOWED_NEEDED='libgcc_s.so.1|libm.so.6|libc.so.6|ld-linux-x86-64.so.2|libdl.so.2|libpthread.so.0|librt.so.1|libutil.so.1'
readonly ALLOWED_NEEDED_WEBVIEW="${ALLOWED_NEEDED}|libwebkit2gtk-4.1.so.0|libjavascriptcoregtk-4.1.so.0|libsoup-3.0.so.0|libgtk-3.so.0|libgdk-3.so.0|libpangocairo-1.0.so.0|libpango-1.0.so.0|libcairo-gobject.so.2|libcairo.so.2|libgdk_pixbuf-2.0.so.0|libatk-1.0.so.0|libharfbuzz.so.0|libgio-2.0.so.0|libgobject-2.0.so.0|libgmodule-2.0.so.0|libglib-2.0.so.0|libz.so.1|libX11.so.6"

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
base="$(realpath -m "${CARGO_TARGET_DIR:-$repo_root/target}")"
pgo=1
step=all
gui_training=1
channel=stable
version_override=""
extra_features=""
levels=(v3 v4 win-v3 win-v2 win-setup)

die() { echo "release: $*" >&2; exit 1; }
log() { printf '\n==> %s\n' "$*"; }

while [ $# -gt 0 ]; do
    case "$1" in
        --no-pgo) pgo=0 ;;
        --no-gui-training) gui_training=0 ;;
        --step) shift; step="${1:?--step needs all, instrument, train or final}" ;;
        --channel) shift; channel="${1:?--channel needs stable or nightly}" ;;
        --version-override) shift; version_override="${1:?--version-override needs a version}" ;;
        --features) shift; extra_features="${1:?--features needs a comma list}" ;;
        --levels) shift; IFS=, read -r -a levels <<<"${1:?--levels needs a list like v3,v4,musl,win-v3}" ;;
        -h|--help) sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" | sed '$d; s/^# \{0,1\}//'; exit 0 ;;
        *) die "unknown argument: $1" ;;
    esac
    shift
done
case "$channel" in stable|nightly) ;; *) die "unknown channel '$channel' (stable or nightly)" ;; esac
for level in "${levels[@]}"; do
    case "$level" in v3|v4|musl|relay|win-v3|win-v2|win-setup) ;; *) die "unknown level '$level' (v3, v4, musl, relay, win-v3, win-v2 or win-setup)" ;; esac
done
glibc_levels=()
for level in "${levels[@]}"; do
    case "$level" in v3|v4) glibc_levels+=("$level") ;; esac
done
case "$step" in all|instrument|train|final) ;; *) die "unknown step '$step'" ;; esac
[ "$pgo" = 1 ] || [ "$step" = all ] || die "--step needs PGO (drop --no-pgo)"
# PGO only concerns the glibc levels; a musl-only run needs none of its tools.
[ ${#glibc_levels[@]} -gt 0 ] || pgo=0

# --- preflight -------------------------------------------------------------------------------

for game in dota2 cs2; do
    if pgrep -x "$game" >/dev/null; then
        die "$game is running; a release build would compete with it."
    fi
done

missing=()
need() { command -v "$1" >/dev/null 2>&1 || missing+=("$1: $2"); }
need cargo "install rustup (https://rustup.rs)"
need rustc "install rustup (https://rustup.rs)"
need zig "install zig 0.13 or newer from https://ziglang.org/download/ into ~/.local/bin"
need objdump "install binutils"
need readelf "install binutils"
need file "install file"
need python3 "install python 3"
need git "install git"
need sha256sum "install coreutils"
command -v cargo-zigbuild >/dev/null 2>&1 || missing+=("cargo-zigbuild: cargo install --locked cargo-zigbuild")
# The Windows cross builds: cargo-xwin and an LLVM objdump to inspect the .exe.
if printf '%s\n' "${levels[@]}" | grep -q '^win-'; then
    command -v cargo-xwin >/dev/null 2>&1 || missing+=("cargo-xwin: cargo install --locked cargo-xwin")
    command -v llvm-objdump >/dev/null 2>&1 || missing+=("llvm-objdump: rustup component add llvm-tools")
fi
if [ "$pgo" = 1 ]; then
    # Prefer the rustup component (same LLVM as rustc); fall back to the system tool.
    sysroot="$(rustc --print sysroot 2>/dev/null || true)"
    profdata="$sysroot/lib/rustlib/$TRIPLE/bin/llvm-profdata"
    [ -x "$profdata" ] || profdata="$(command -v llvm-profdata || true)"
    [ -n "$profdata" ] || missing+=("llvm-profdata: rustup component add llvm-tools, or install llvm")
fi
if [ ${#missing[@]} -gt 0 ]; then
    printf 'release: missing tools:\n' >&2
    printf '  %s\n' "${missing[@]}" >&2
    exit 1
fi
real_zig="$(command -v zig)"
rustup target list --installed 2>/dev/null | grep -qx "$TRIPLE" \
    || echo "release: note: could not confirm the $TRIPLE target is installed (rustup target add $TRIPLE)" >&2
if printf '%s\n' "${levels[@]}" | grep -qE '^(musl|relay)$'; then
    rustup target list --installed 2>/dev/null | grep -qx "$MUSL_TRIPLE" \
        || die "the $MUSL_TRIPLE target is not installed (rustup target add $MUSL_TRIPLE)"
fi
if printf '%s\n' "${levels[@]}" | grep -q '^win-'; then
    rustup target list --installed 2>/dev/null | grep -qx "$WIN_TRIPLE" \
        || die "the $WIN_TRIPLE target is not installed (rustup target add $WIN_TRIPLE)"
fi

if [ "$pgo" = 1 ]; then
    rustc_llvm="$(rustc -vV | sed -n 's/^LLVM version: //p')"
    profdata_llvm="$("$profdata" --version | sed -n 's/.*LLVM version \([0-9.]*\).*/\1/p')"
    [ "${rustc_llvm%%.*}" = "${profdata_llvm%%.*}" ] \
        || die "$profdata is LLVM $profdata_llvm but rustc uses LLVM $rustc_llvm: use the llvm-tools component"
fi

# The instrumented binary is trained on this machine, so the machine must run its level.
cpu_flags="$(grep -m1 '^flags' /proc/cpuinfo)"
host_has() { for flag in "$@"; do grep -qw "$flag" <<<"$cpu_flags" || return 1; done; }
if [ "$pgo" = 1 ]; then
    for level in "${glibc_levels[@]}"; do
        case "$level" in
            v3) host_has avx2 bmi2 fma movbe || die "this CPU cannot run x86-64-v3 code, so it cannot train it" ;;
            v4) host_has avx512f avx512bw avx512cd avx512dq avx512vl || die "this CPU has no AVX-512, so it cannot train x86-64-v4" ;;
        esac
    done
fi

cd "$repo_root"
version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
[ -n "$version" ] || die "cannot read the version from Cargo.toml"
if [ -n "$version_override" ]; then
    version="$version_override"
elif [ "$channel" = nightly ]; then
    version="${version}-nightly.$(date -u +%Y%m%d)"
fi
if [ "$channel" = nightly ]; then
    out_dir="dist/nightly"
else
    out_dir="dist"
fi
if [ -n "$(git status --porcelain --untracked-files=no 2>/dev/null)" ]; then
    echo "release: warning: uncommitted changes, the version string will carry .dirty" >&2
fi
mkdir -p "$out_dir"

# --- build -----------------------------------------------------------------------------------

# Every rustc flag of a dist build is assembled here and nowhere else. RUSTFLAGS replaces
# (not extends) the flags from .cargo/config.toml, so target-cpu must live in this string;
# `verify` proves it reached the compiler. The profile flags differ per phase, the rest does not:
# a profile only matches code built with the same flags.
rustflags() { # level phase [profile dir]
    local flags="-C target-cpu=x86-64-$1 --remap-path-prefix=$repo_root=pled-harness --remap-path-prefix=$HOME=~"
    case "$2" in
        plain) ;;
        # The static pool of value-profile nodes (indirect-call targets) overflows in a binary
        # this size: the runtime then writes a profile llvm-profdata rejects ("too much profile
        # data") and crashes at exit. rustc's own PGO builds pass the same setting.
        generate) flags="$flags -C profile-generate=$3 -C llvm-args=-vp-counters-per-site=4" ;;
        use) flags="$flags -C profile-use=$3" ;;
        *) die "bad phase $2" ;;
    esac
    echo "$flags"
}

# The cc crate copies -Cprofile-generate/-Cprofile-use from rustc's flags onto C/C++ builds.
# zig's clang (another LLVM) would then instrument sqlite, lua, ring and the tree-sitter
# grammars in its own profile format, and the mixed binary writes a profile llvm-profdata
# rejects ("too much profile data") and crashes at exit. C code stays out of PGO.
readonly c_profile_flags="-fno-profile-generate -fno-profile-use"

build() { # level phase [profile arg]; prints the profile output directory
    local level="$1" phase="$2" dir="$base/dist-$1" flags
    local feat_args=()
    [ -n "$extra_features" ] && feat_args=(--features "$extra_features")
    flags="$(rustflags "$level" "$phase" "${3:-}")"
    echo "  RUSTFLAGS=$flags (channel=$channel version=$version)" >&2
    unset CARGO_ENCODED_RUSTFLAGS CARGO_BUILD_RUSTFLAGS
    # Own wrapper cache: cargo-zigbuild bakes the zig command into cached linker wrappers, and a
    # wrapper generated before the shim existed would keep calling zig directly.
    if [ -n "$extra_features" ]; then
        local pkg_env=()
        local pled_flags="$flags"
        local norm_features=",${extra_features// /,},"
        case "$norm_features" in
            *,webview,*)
                pkg_env=(PKG_CONFIG_ALLOW_CROSS=1)
                pled_flags="$flags -C link-arg=-Wl,--allow-shlib-undefined"
                ;;
        esac
        env "${pkg_env[@]}" \
            PLED_REAL_ZIG="$real_zig" CARGO_ZIGBUILD_ZIG_PATH="$repo_root/scripts/zig-cc-shim.sh" \
            CARGO_ZIGBUILD_CACHE_DIR="$base/zigbuild-cache" \
            TARGET_CFLAGS="$c_profile_flags" TARGET_CXXFLAGS="$c_profile_flags" \
            PLED_BUILD_VARIANT="$level" PLED_BUILD_CHANNEL="$channel" PLED_RELEASE_VERSION="$version" \
            RUSTFLAGS="$pled_flags" cargo zigbuild --locked --profile "$PROFILE" \
            -p pled-harness "${feat_args[@]}" \
            --target "$TRIPLE.$GLIBC_FLOOR" --target-dir "$dir" >&2 || return 1
        PLED_REAL_ZIG="$real_zig" CARGO_ZIGBUILD_ZIG_PATH="$repo_root/scripts/zig-cc-shim.sh" \
            CARGO_ZIGBUILD_CACHE_DIR="$base/zigbuild-cache" \
            TARGET_CFLAGS="$c_profile_flags" TARGET_CXXFLAGS="$c_profile_flags" \
            PLED_BUILD_VARIANT="$level" PLED_BUILD_CHANNEL="$channel" PLED_RELEASE_VERSION="$version" \
            RUSTFLAGS="$flags" cargo zigbuild --locked --profile "$PROFILE" \
            -p pled-daemon -p pled-doc-worker \
            --target "$TRIPLE.$GLIBC_FLOOR" --target-dir "$dir" >&2 || return 1
    else
        PLED_REAL_ZIG="$real_zig" CARGO_ZIGBUILD_ZIG_PATH="$repo_root/scripts/zig-cc-shim.sh" \
            CARGO_ZIGBUILD_CACHE_DIR="$base/zigbuild-cache" \
            TARGET_CFLAGS="$c_profile_flags" TARGET_CXXFLAGS="$c_profile_flags" \
            PLED_BUILD_VARIANT="$level" PLED_BUILD_CHANNEL="$channel" PLED_RELEASE_VERSION="$version" \
            RUSTFLAGS="$flags" cargo zigbuild --locked --profile "$PROFILE" \
            -p pled-harness -p pled-daemon -p pled-doc-worker \
            --target "$TRIPLE.$GLIBC_FLOOR" --target-dir "$dir" >&2 || return 1
    fi
    echo "$dir/$TRIPLE/$PROFILE"
}

count_insns() { # binary -> "zmm ymm bmi_fma"
    objdump -d -j .text --no-show-raw-insn "$1" | awk '
        /%zmm/ { zmm++ }
        /%ymm/ { ymm++ }
        $0 ~ /[ \t](shlx|shrx|sarx|rorx|andn|blsr|blsi|blsmsk|bzhi|mulx)[ \t]/ || $0 ~ /[ \t]vfn?m(add|sub)[0-9]+[sp][sd][ \t]/ { bmi++ }
        END { print zmm + 0, ymm + 0, bmi + 0 }'
}

# The fingerprint files of the pled-harness crates under a cargo profile dir that mention $2: cargo
# up to 1.99 keeps them in .fingerprint/pled-harness-*/, the build-dir layout of 1.100 in
# build/pled-harness*/<hash>/fingerprint/.
harness_fingerprints() { # profile dir, pattern -> paths
    grep -rl --include='*.json' -- "$2" "$1/.fingerprint" "$1"/build/pled-harness*/*/fingerprint 2>/dev/null \
        | grep -E '/pled-harness[-/]' || true
}

verify() { # level binary
    local level="$1" bin="$2" needed glibc
    needed="$(readelf -d "$bin" | sed -n 's/.*Shared library: \[\(.*\)\]/\1/p')"
    local unexpected
    local allowed="$ALLOWED_NEEDED"
    if [ "$(basename "$bin")" = "pled" ]; then
        local norm_features=",${extra_features// /,},"
        case "$norm_features" in *,webview,*) allowed="$ALLOWED_NEEDED_WEBVIEW" ;; esac
    fi
    unexpected="$(grep -vxE "$allowed" <<<"$needed" || true)"
    [ -z "$unexpected" ] || die "$level: unexpected NEEDED libraries: $(tr '\n' ' ' <<<"$unexpected")"

    glibc="$(objdump -T "$bin" | grep -o 'GLIBC_[0-9][0-9.]*' | sed 's/GLIBC_//' | sort -uV | tail -1)"
    [ -n "$glibc" ] || die "$level: no versioned glibc symbols found: is this a glibc binary?"
    [ "$(printf '%s\n%s\n' "$glibc" "$GLIBC_FLOOR" | sort -V | tail -1)" = "$GLIBC_FLOOR" ] \
        || die "$level: needs GLIBC_$glibc, the floor is $GLIBC_FLOOR"

    # target-cpu: cargo's fingerprint records the rustflags it gave rustc for the pled-harness crate
    # (and, after the profile-guided build, the profile-use flag along with it).
    local want=target-cpu
    [ "$pgo" = 1 ] && want=profile-use
    [ -n "$(harness_fingerprints "$base/dist-$level/$TRIPLE/$PROFILE" "target-cpu=x86-64-$level" \
            | xargs -r grep -l -- "$want" || true)" ] \
        || die "$level: the build fingerprint of pled-harness lacks target-cpu=x86-64-$level${want/target-cpu/} (flags lost?)"
    local zmm ymm bmi
    read -r zmm ymm bmi < <(count_insns "$bin")
    case "$level" in
        v3) [ "$bmi" -gt 0 ] || die "$level: no BMI/FMA instructions in the binary: target-cpu was not applied" ;;
        v4) [ "$zmm" -gt 0 ] || die "$level: no zmm (AVX-512) instructions in the binary: target-cpu was not applied" ;;
    esac
    local ver_out
    ver_out="$("$bin" --version)" || die "$level: '$bin --version' failed"
    grep -Fq "$version" <<<"$ver_out" || die "$level: '$bin --version' returned '$ver_out', expected '$version'"
    printf '%s\t%s\t%s\t%s\n' "$glibc" "$(tr '\n' ' ' <<<"$needed")" "zmm=$zmm ymm=$ymm bmi/fma=$bmi" "$(du -h "$bin" | cut -f1)"
}

# The static musl build: pled + pled-daemon + pled-doc-worker (no GUI, mimalloc, x86-64-v3, no PGO).
build_musl() { # prints the profile output directory
    local dir="$base/dist-musl" flags
    flags="-C target-cpu=x86-64-v3 --remap-path-prefix=$repo_root=pled-harness --remap-path-prefix=$HOME=~"
    echo "  RUSTFLAGS=$flags" >&2
    unset CARGO_ENCODED_RUSTFLAGS CARGO_BUILD_RUSTFLAGS
    CARGO_ZIGBUILD_CACHE_DIR="$base/zigbuild-cache" \
        PLED_BUILD_VARIANT=musl PLED_BUILD_CHANNEL="$channel" PLED_RELEASE_VERSION="$version" \
        RUSTFLAGS="$flags" cargo zigbuild --locked --profile "$PROFILE" \
        -p pled-harness -p pled-daemon \
        --no-default-features --features "$MUSL_FEATURES" \
        --target "$MUSL_TRIPLE" --target-dir "$dir" >&2 || return 1
    CARGO_ZIGBUILD_CACHE_DIR="$base/zigbuild-cache" \
        PLED_BUILD_VARIANT=musl PLED_BUILD_CHANNEL="$channel" PLED_RELEASE_VERSION="$version" \
        RUSTFLAGS="$flags" cargo zigbuild --locked --profile "$PROFILE" \
        -p pled-doc-worker \
        --no-default-features --features mimalloc \
        --target "$MUSL_TRIPLE" --target-dir "$dir" >&2 || return 1
    echo "$dir/$MUSL_TRIPLE/$PROFILE"
}

verify_musl() { # profile_dir
    local outdir="$1" bin needed
    for name in pled pled-daemon pled-doc-worker; do
        bin="$outdir/$name"
        [ -x "$bin" ] || die "musl: missing $bin"
        needed="$(readelf -d "$bin" | sed -n 's/.*Shared library: \[\(.*\)\]/\1/p')"
        [ -z "$needed" ] || die "musl: $name is not static, NEEDED: $(tr '\n' ' ' <<<"$needed")"
        file "$bin" | grep -qE 'statically linked|static-pie linked' || die "musl: file does not report $name as static: $(file "$bin")"
        grep -aq 'mimalloc' "$bin" || die "musl: no mimalloc in $name (feature lost?)"
        local ver_out
        ver_out="$("$bin" --version)" || die "musl: '$bin --version' failed"
        grep -Fq "$version" <<<"$ver_out" || die "musl: '$bin --version' returned '$ver_out', expected '$version'"
    done
    [ -n "$(harness_fingerprints "$outdir" "target-cpu=x86-64-v3")" ] \
        || die "musl: the build fingerprint of pled-harness lacks target-cpu=x86-64-v3 (flags lost?)"
    local zmm ymm bmi
    read -r zmm ymm bmi < <(count_insns "$outdir/pled-daemon")
    [ "$bmi" -gt 0 ] || die "musl: no BMI/FMA instructions in pled-daemon: target-cpu was not applied"
    # No GUI: the dependency graph of the musl build has neither the GUI crate nor pgpui.
    ! cargo tree --locked -p pled-harness -p pled-daemon --no-default-features --features "$MUSL_FEATURES" \
            --target "$MUSL_TRIPLE" -e normal --prefix none | grep -qE '^(pled-harness-gui|pgpui) ' \
        || die "musl: the build graph contains the GUI (pled-harness-gui or pgpui)"
    printf '%s\t%s\n' "zmm=$zmm ymm=$ymm bmi/fma=$bmi" "$(du -shc "$outdir/pled" "$outdir/pled-daemon" "$outdir/pled-doc-worker" | tail -1 | cut -f1)"
}

build_relay() { # prints the binary path
    local dir="$base/dist-relay" flags
    flags="-C target-cpu=x86-64-v3 --remap-path-prefix=$repo_root=pled-harness --remap-path-prefix=$HOME=~"
    echo "  RUSTFLAGS=$flags" >&2
    unset CARGO_ENCODED_RUSTFLAGS CARGO_BUILD_RUSTFLAGS
    CARGO_ZIGBUILD_CACHE_DIR="$base/zigbuild-cache" \
        RUSTFLAGS="$flags" cargo zigbuild --locked --profile "$PROFILE" \
        -p pled-harness-relay --bin pled-relay \
        --target "$MUSL_TRIPLE" --target-dir "$dir" >&2 || return 1
    echo "$dir/$MUSL_TRIPLE/$PROFILE/pled-relay"
}

verify_relay() { # binary
    local bin="$1" needed
    [ -x "$bin" ] || die "relay: missing $bin"
    needed="$(readelf -d "$bin" | sed -n 's/.*Shared library: \[\(.*\)\]/\1/p')"
    [ -z "$needed" ] || die "relay: binary is not static, NEEDED: $(tr '\n' ' ' <<<"$needed")"
    file "$bin" | grep -qE 'statically linked|static-pie linked' || die "relay: file does not report a static binary: $(file "$bin")"
    "$bin" --version >/dev/null || die "relay: '$bin --version' failed"
    du -h "$bin" | cut -f1
}

pack_tarball() { # outdir out_tarball
    local outdir="$1" out="$2" stamp
    stamp="$(git -C "$repo_root" log -1 --format=%ct HEAD)"
    tar -C "$outdir" --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$stamp" \
        -cf - pled pled-daemon pled-doc-worker | gzip -9n >"$out.tmp"
    mv "$out.tmp" "$out"
    (cd "$(dirname "$out")" && sha256sum "$(basename "$out")" >"$(basename "$out").sha256")
}

# The Windows client builds (win-v3, win-v2): pled.exe + pled-daemon.exe + pled-doc-worker.exe.
build_win() { # level -> prints the profile output directory
    local level="$1" cpu="x86-64-${1#win-}" dir="$base/dist-$1" flags
    flags="-C target-cpu=$cpu --remap-path-prefix=$repo_root=pled-harness --remap-path-prefix=$HOME=~"
    echo "  RUSTFLAGS=$flags (channel=$channel version=$version)" >&2
    unset CARGO_ENCODED_RUSTFLAGS CARGO_BUILD_RUSTFLAGS
    # The variant the binary bakes in names the published file for self-update, like on Linux.
    PLED_BUILD_VARIANT="${level#win-}" PLED_BUILD_CHANNEL="$channel" PLED_RELEASE_VERSION="$version" \
        RUSTFLAGS="$flags" \
        cargo xwin build --locked --profile "$PROFILE" \
        -p pled-harness -p pled-daemon -p pled-doc-worker \
        --target "$WIN_TRIPLE" --target-dir "$dir" >&2 || return 1
    echo "$dir/$WIN_TRIPLE/$PROFILE"
}

# Cheap checks of a Windows bundle: all 3 exes exist, target-cpu reached the compiler, and v3 has AVX2/BMI/FMA.
verify_win() { # level outdir
    local level="$1" outdir="$2" bin="$2/pled-daemon.exe" cpu="x86-64-${1#win-}" ymm bmi
    for name in pled.exe pled-daemon.exe pled-doc-worker.exe; do
        [ -f "$outdir/$name" ] || die "$level: the build left no $outdir/$name"
    done
    [ -n "$(harness_fingerprints "$outdir" "target-cpu=$cpu")" ] \
        || die "$level: the build fingerprint of pled-harness lacks target-cpu=$cpu (flags lost?)"
    # AVX2 code uses ymm registers; the v3 build also emits BMI/FMA instructions.
    read -r ymm bmi < <(llvm-objdump -d --no-show-raw-insn "$bin" | awk '
        /%ymm/ { ymm++ }
        $0 ~ /[ \t](shlx|shrx|sarx|rorx|andn|blsr|blsi|blsmsk|bzhi|mulx)[ \t]/ || $0 ~ /[ \t]vfn?m(add|sub)[0-9]+[sp][sd][ \t]/ { bmi++ }
        END { print ymm + 0, bmi + 0 }')
    if [ "$level" = win-v3 ]; then
        [ "$ymm" -gt 0 ] || die "$level: no ymm (AVX2) instructions in pled-daemon.exe: target-cpu was not applied"
        [ "$bmi" -gt 0 ] || die "$level: no BMI/FMA instructions in pled-daemon.exe: target-cpu was not applied"
    fi
    printf '%s\t%s\n' "ymm=$ymm bmi/fma=$bmi" "$(du -shc "$outdir/pled.exe" "$outdir/pled-daemon.exe" "$outdir/pled-doc-worker.exe" | tail -1 | cut -f1)"
}

# Pled Setup (win-setup): the installer, baseline x86-64, no variant of its own.
build_win_setup() { # -> prints the binary path
    local dir="$base/dist-win-setup" flags
    flags="--remap-path-prefix=$repo_root=pled-harness --remap-path-prefix=$HOME=~"
    echo "  RUSTFLAGS=$flags (channel=$channel version=$version)" >&2
    unset CARGO_ENCODED_RUSTFLAGS CARGO_BUILD_RUSTFLAGS
    PLED_BUILD_CHANNEL="$channel" PLED_RELEASE_VERSION="$version" \
        RUSTFLAGS="$flags" cargo xwin build --locked --profile "$PROFILE" -p pled-harness-installer \
        --target "$WIN_TRIPLE" --target-dir "$dir" >&2 || return 1
    echo "$dir/$WIN_TRIPLE/$PROFILE/pled-installer.exe"
}

# The installer is a window program: the PE header says GUI subsystem, or it would open a console.
verify_win_setup() { # binary
    local bin="$1"
    [ -f "$bin" ] || die "win-setup: the build left no $bin"
    llvm-objdump -p "$bin" | grep -qi 'subsystem.*windows gui' \
        || die "win-setup: $bin is not a Windows GUI subsystem executable"
    du -h "$bin" | cut -f1
}

summary=()
for level in "${levels[@]}"; do
    started=$SECONDS
    if [ "$level" = relay ]; then
        if [ "$step" != all ] && [ "$step" != final ]; then
            echo "release: relay has no PGO steps, skipped in --step $step" >&2
            continue
        fi
        log "relay: build (static musl, no PGO)"
        bin="$(build_relay)"
        log "relay: verifying"
        size="$(verify_relay "$bin")"
        out="$out_dir/pled-relay-$version-x86_64-linux-musl"
        cp "$bin" "$out"
        (cd "$out_dir" && sha256sum "$(basename "$out")" >"$(basename "$out").sha256")
        summary+=("relay  $out  static  size $size  $((SECONDS - started))s")
        continue
    fi
    if [ "$level" = musl ]; then
        if [ "$step" != all ] && [ "$step" != final ]; then
            echo "release: musl has no PGO steps, skipped in --step $step" >&2
            continue
        fi
        log "musl: build (no GUI, no PGO)"
        outdir="$(build_musl)"
        log "musl: verifying"
        result="$(verify_musl "$outdir")"
        out="$out_dir/pled-harness-$version-x86_64-linux-musl.tar.gz"
        pack_tarball "$outdir" "$out"
        summary+=("musl  $out  static  size $(cut -f2 <<<"$result")  $(cut -f1 <<<"$result")  no GUI, no PGO  $((SECONDS - started))s")
        continue
    fi
    if [ "$level" = win-setup ]; then
        if [ "$step" != all ] && [ "$step" != final ]; then
            echo "release: win-setup has no PGO steps, skipped in --step $step" >&2
            continue
        fi
        log "win-setup: build (Pled Setup, cargo-xwin)"
        bin="$(build_win_setup)"
        log "win-setup: verifying"
        size="$(verify_win_setup "$bin")"
        out="$out_dir/pled-harness-$version-x86_64-windows-setup.exe"
        cp "$bin" "$out"
        (cd "$out_dir" && sha256sum "$(basename "$out")" >"$(basename "$out").sha256")
        summary+=("win-setup  $out  msvc  size $size  installer  $((SECONDS - started))s")
        continue
    fi
    if [ "${level#win-}" != "$level" ]; then
        if [ "$step" != all ] && [ "$step" != final ]; then
            echo "release: $level has no PGO steps, skipped in --step $step" >&2
            continue
        fi
        log "$level: build (Windows, cargo-xwin, no PGO)"
        outdir="$(build_win "$level")"
        log "$level: verifying"
        result="$(verify_win "$level" "$outdir")"
        v="${level#win-}"
        out="$out_dir/pled-harness-$version-x86_64-windows-$v.zip"
        python3 -I -c '
import os, sys, zipfile
outdir, out = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(out + ".tmp", "w", zipfile.ZIP_DEFLATED) as zf:
    for name in ("pled.exe", "pled-daemon.exe", "pled-doc-worker.exe"):
        zf.write(os.path.join(outdir, name), name)
os.replace(out + ".tmp", out)
' "$outdir" "$out"
        (cd "$out_dir" && sha256sum "$(basename "$out")" >"$(basename "$out").sha256")
        summary+=("win-$v  $out  msvc  size $(cut -f2 <<<"$result")  $(cut -f1 <<<"$result")  no PGO  $((SECONDS - started))s")
        continue
    fi
    dir="$base/dist-$level"
    if [ "$pgo" = 1 ]; then
        raw="$dir/pgo/raw"
        merged="$dir/pgo/merged.profdata"
        instrumented="$dir/pled-instrumented"
        # The instrumented binary embeds the raw-profile dir it was built with, so that path is
        # fixed per level; a fresh instrumented build invalidates every earlier profile.
        if [ "$step" = all ] || [ "$step" = instrument ]; then
            rm -rf "$dir/pgo" "$instrumented"
            mkdir -p "$raw"
            log "$level: instrumented build"
            # Not `cp "$(build …)"`: a failed build inside an argument does not stop the script,
            # and the copy would pick up whatever binary an earlier build left there.
            built_dir="$(build "$level" generate "$raw")"
            cp "$built_dir/pled" "$instrumented"
        fi

        if [ "$step" = all ] || [ "$step" = train ]; then
            [ -x "$instrumented" ] || die "$level: no instrumented binary: run --step instrument first"
            rm -rf "$raw" "$merged"
            mkdir -p "$raw"
            log "$level: training"
            train_args=(${PGO_TRAIN_ARGS:-})
            [ "$gui_training" = 1 ] || train_args+=(--no-gui)
            LLVM_PROFILE_FILE="$raw/pled-%p-%m.profraw" "$repo_root/scripts/pgo/train.sh" "${train_args[@]}" "$instrumented"
            shopt -s nullglob
            profraw=("$raw"/*.profraw)
            shopt -u nullglob
            [ ${#profraw[@]} -ge 3 ] || die "$level: training left ${#profraw[@]} profile files (the daemon and clients must exit cleanly)"

            log "$level: merging ${#profraw[@]} profiles"
            "$profdata" merge -o "$merged" "${profraw[@]}"
        fi

        if [ "$step" = instrument ] || [ "$step" = train ]; then
            continue
        fi
        [ -f "$merged" ] || die "$level: no merged profile: run --step train first"
        profile_note="profile $(du -h "$merged" | cut -f1)"

        log "$level: profile-guided build"
        outdir="$(build "$level" use "$merged")"
    else
        log "$level: build (no PGO)"
        outdir="$(build "$level" plain)"
        profile_note="no PGO"
    fi

    log "$level: verifying"
    for bname in pled pled-daemon pled-doc-worker; do
        [ -x "$outdir/$bname" ] || die "$level: missing $outdir/$bname"
        result="$(verify "$level" "$outdir/$bname")"
        echo "  $bname: glibc<=$(cut -f1 <<<"$result") $(cut -f3 <<<"$result") $(cut -f4 <<<"$result")"
        echo "  $bname NEEDED: $(cut -f2 <<<"$result")"
    done
    out="$out_dir/pled-harness-$version-x86_64-linux-$level.tar.gz"
    pack_tarball "$outdir" "$out"
    summary+=("$level  $out  glibc<=$(cut -f1 <<<"$result")  bundle $(du -h "$out" | cut -f1)  $profile_note  $((SECONDS - started))s")
done

log "done: step $step (glibc floor $GLIBC_FLOOR)"
[ ${#summary[@]} -eq 0 ] && exit 0
printf '%s\n' "${summary[@]}"
(cd "$out_dir" && cat -- *"$version"*.sha256)
