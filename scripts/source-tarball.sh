#!/usr/bin/env bash
# Source tarball for `install.sh --build`: dist/pled-harness-src-<version>.tar.gz (+ .sha256), published
# next to the binaries.
#
#   scripts/source-tarball.sh            # write the tarball
#   scripts/source-tarball.sh --verify   # ... then build the extracted sources and run pled --version
#
# Layout: pled-harness/ = `git archive HEAD` of this repo; pgpui/ and rush-p/ = the crates of the
# sibling forks (../pgpui, our GPUI fork, and ../rush-p, our brush fork) that this workspace depends
# on by path, plus each fork's root Cargo.toml and Cargo.lock (the crates inherit package fields
# with `workspace = true`). Only committed files of this repo are included (`git archive HEAD`):
# commit first, a dirty tree only warns.
#
# Those workspaces list members the tarball leaves out (pgpui: the other platforms' crates and the
# examples; rush-p: the shell binary, tests, fuzz, xtask); cargo loads the members of a path
# dependency's workspace, so `members` in the tarball's pgpui/Cargo.toml and rush-p/Cargo.toml is
# rewritten to the crates that are included (and `exclude`/`default-members` dropped).
#
# All scratch space, including the verification target, belongs to one private temp dir.
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
pgpui="$(cd "$repo/../pgpui" && pwd)" || { echo "source-tarball: ../pgpui not found" >&2; exit 1; }
rush_p="$(cd "$repo/../rush-p" && pwd)" || { echo "source-tarball: ../rush-p not found" >&2; exit 1; }
verify=0
case "${1:-}" in
    '') ;;
    --verify) verify=1 ;;
    *) echo "usage: scripts/source-tarball.sh [--verify]" >&2; exit 2 ;;
esac

die() { echo "source-tarball: $*" >&2; exit 1; }
[ -z "$(git -C "$repo" status --porcelain --untracked-files=no)" ] ||
    echo "source-tarball: warning: uncommitted changes are not in the tarball (git archive HEAD)" >&2

cd "$repo"
stage="$(mktemp -d "${TMPDIR:-/tmp}/pled-harness-src.XXXXXX")"
trap 'rm -rf -- "$stage"' EXIT
if [ "$verify" = 1 ]; then
    unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS CARGO_BUILD_RUSTFLAGS PLED_BUILD_VARIANT
    CARGO_TARGET_DIR="$(cd "$stage" && pwd)/target"
    export CARGO_TARGET_DIR
fi
meta="$(cargo metadata --format-version 1 --offline --locked)"
# One JSON read per fork: the directory (relative to the fork) of every package under it, nested ones dropped.
crate_dirs() {
    python3 -I -c '
import json, os, sys
meta = json.load(sys.stdin); root = os.path.realpath(sys.argv[1]) + os.sep
rel = sorted({os.path.relpath(os.path.dirname(os.path.realpath(p["manifest_path"])), root)
              for p in meta["packages"]
              if os.path.realpath(p["manifest_path"]).startswith(root)})
print("\n".join(d for d in rel if not any(d.startswith(o + os.sep) for o in rel)))
' "$1" <<< "$meta"
}
version="$(python3 -I -c '
import json, sys
print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"] == "pled-harness"))
' <<< "$meta")"
dirs="$(crate_dirs "$pgpui")"
rush_dirs="$(crate_dirs "$rush_p")"
[ -n "$dirs" ] || die "no pgpui crates in the dependency graph"
[ -n "$rush_dirs" ] || die "no rush-p crates in the dependency graph"

out="$repo/dist/pled-harness-src-$version.tar.gz"
mkdir -p "$stage/pled-harness" "$stage/pgpui" "$stage/rush-p" "$repo/dist"

# members = the included crates; the rest of the workspace is not in the tarball.
members() {
    python3 -I - "$1" "${@:2}" <<'PY'
import sys
path, members = sys.argv[1], sys.argv[2:]
out, skipping, seen = [], False, False
for line in open(path).read().splitlines(keepends=True):
    if skipping:  # inside a multi-line array being dropped or replaced
        skipping = line.strip() != "]"
        continue
    key = line.split("=", 1)[0].strip() if "=" in line else ""
    if key in ("members", "exclude", "default-members") and not line.startswith((" ", "\t")):
        if key == "members":
            seen = True
            out.append("members = [\n" + "".join(f'    "{m}",\n' for m in members) + "]\n")
        skipping = "]" not in line.split("=", 1)[1]
        continue
    out.append(line)
if not seen:
    sys.exit(path + ": no `members = [...]` array found")
open(path, "w").write("".join(out))
PY
}

git -C "$repo" archive HEAD | tar -x -C "$stage/pled-harness"
# shellcheck disable=SC2086 # one directory per line, no spaces in the crate paths
for fork in pgpui rush-p; do
    src="$pgpui"; list="$dirs"
    [ "$fork" = pgpui ] || { src="$rush_p"; list="$rush_dirs"; }
    cp "$src/Cargo.toml" "$src/Cargo.lock" "$stage/$fork/"
    (cd "$src" && tar -c --exclude=target --exclude=.git $list) | tar -x -C "$stage/$fork"
    members "$stage/$fork/Cargo.toml" $list
done

# Reproducible: sorted, no owners, the commit's time, no gzip name/time.
stamp="$(git -C "$repo" log -1 --format=%ct HEAD)"
tar -C "$stage" --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$stamp" -cf - pled-harness pgpui rush-p |
    gzip -9n > "$out.tmp"
mv "$out.tmp" "$out"
(cd "$repo/dist" && sha256sum "$(basename "$out")" > "$(basename "$out").sha256")
echo "source-tarball: $out ($(du -h "$out" | cut -f1)), $(echo "$dirs" | wc -l) pgpui and $(echo "$rush_dirs" | wc -l) rush-p crates"

if [ "$verify" = 1 ]; then
    mkdir "$stage/check"
    tar -xzf "$out" -C "$stage/check"
    (
        cd "$stage/check/pled-harness"
        cargo metadata --locked --format-version 1 > /dev/null
        cargo build --release --locked -p pled-harness -p pled-daemon -p pled-doc-worker
        for bin in pled pled-daemon pled-doc-worker; do
            said="$("$CARGO_TARGET_DIR/release/$bin" --version)"
            case " $said " in
                *" $version "*) echo "source-tarball: verified ($said)" ;;
                *) die "built $bin says '$said', expected version $version" ;;
            esac
        done
    )
fi
