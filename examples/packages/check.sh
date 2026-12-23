#!/bin/sh
# Proves that the two packages work with a released pscat, without a package
# manager: lays them out by hand, renders both examples, and shows what
# happens when demo/water is missing.
#
#   examples/packages/check.sh path/to/pscat
#
# Not part of scripts/gate.sh, because CI has no pscat.
set -eu

[ $# -eq 1 ] || { echo "usage: $0 path/to/pscat" >&2; exit 2; }
pscat=$(cd "$(dirname "$1")" && pwd -P)/$(basename "$1")
[ -x "$pscat" ] || { echo "not an executable: $1" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd -P)

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM
work=$(cd "$work" && pwd -P)
unset PSCAT_LIB PSCAT_ROOT

fail() { echo "FAIL: $*" >&2; exit 1; }

mkdir -p "$work/env/lib" "$work/without/lib" "$work/empty"
cp -R "$here/water" "$work/env/lib/demo-water"
cp -R "$here/lake" "$work/env/lib/demo-lake"
cp -R "$here/lake" "$work/without/lib/demo-lake"
# An empty current directory, so that nothing there can shadow lib/.
cd "$work/empty"

"$pscat" --version

# render <example under lib/> <WxH> <dpi> <output name>
render() {
    PSCAT_HOME="$work/env" "$pscat" --read-root "$work/env" --page "$2" --dpi "$3" \
        --lint --png "$work/$4" "$work/env/lib/$1" >"$work/log" 2>&1 ||
        { cat "$work/log" >&2; fail "$1 did not render"; }
    grep -q 'lint: clean' "$work/log" || { cat "$work/log" >&2; fail "$1 is not lint clean"; }
    [ "$(head -c 4 "$work/$4" | tail -c 3)" = PNG ] || fail "$4 is not a PNG"
    # A blank page of this size is a few kB; lint reports one too.
    size=$(wc -c <"$work/$4" | tr -d ' ')
    [ "$size" -gt 50000 ] || fail "$4 looks empty ($size bytes)"
    echo "ok: $1, lint clean, $size bytes"
}

render demo-water/examples/morning-sail.ps 720x480 120 water.png
render demo-lake/examples/four-hours.ps 840x660 68 lake.png
render demo-lake/examples/four-hours.ps 840x660 68 again.png
cmp "$work/lake.png" "$work/again.png" || fail "two renders of the same file differ"
echo "ok: the second render is byte for byte the same"

# without <expected text> <pscat arguments...>: must fail and say why.
without() {
    want=$1; shift
    if PSCAT_HOME="$work/without" "$pscat" --read-root "$work/without" "$@" >"$work/log" 2>&1; then
        fail "demo/lake loaded without demo/water"
    fi
    grep -qF "$want" "$work/log" || { cat "$work/log" >&2; fail "expected: $want"; }
    sed -n 's/^%%\[ \(Error: .*\); Line:.*/    \1/p' "$work/log"
}

echo "ok: without demo/water, the drawing stops at the missing file:"
without undefinedfilename --headless "$work/without/lib/demo-lake/examples/four-hours.ps"
echo "ok: and lake.ps itself names the package it needs:"
without 'demo/lake needs the package demo/water' \
    -e '(lib/artkit.ps) run (lib/paintkit.ps) run (lib/demo-lake/lake.ps) run'

echo "all checks passed"
