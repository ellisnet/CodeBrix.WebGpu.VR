#!/usr/bin/env bash
# ==============================================================================================
# container-build.sh - COMPILES libcodebrix_hmd.so inside the codebrix-hmd-build-x86_64 image,
#                      WITH THE NETWORK DISABLED, from the vendored crates only
# ==============================================================================================
#
# Do not run this on your workstation. build.sh runs it as
#
#     podman run --rm --pull=never --network none \
#         -v build-scratch/linux/stage:/work:ro               (the staged copy of the repository)
#         -v build-scratch/linux/target:/work/hmd-native-tools/target   (cargo's target folder)
#         -v output/linux-x64:/out
#         codebrix-hmd-build-x86_64 bash /work/hmd-native-tools/linux/container-build.sh
#
# Every crate comes from /work/hmd-native-tools/vendor/ (.cargo/config.toml replaces crates.io
# with it and sets net.offline); cargo runs --offline --locked. There is NO cargo cache volume and
# no fetch step: step 0 proves there is no network interface, step 1 that the image's cargo home
# holds no registry, git checkout or configuration, before and after the build.
#
# Output (/out = output/linux-x64/):
#   libcodebrix_hmd.so              stripped (--strip-unneeded): the file the package ships
#   unstripped/libcodebrix_hmd.so   the same build before strip (debug information, compressed):
#                                   for crash triage, never shipped
#   probe/link_probe                the link probe (stripped; examples/link_probe.rs), for the gate
#   LICENSE-CodeBrixHmd.txt         licenses/LICENSE-CodeBrixHmd.txt, checked current
#   cargo.log, BUILD-INFO.txt       the build's log and record (container-gate.sh appends to it)
# Everything it needs comes from pins.env (read from the staged copy).
# ==============================================================================================
set -euo pipefail
trap 'rc=$?; echo "ERROR: container-build.sh failed (exit $rc) at line $LINENO: $BASH_COMMAND" >&2' ERR

WS=/work/hmd-native-tools
# shellcheck source=pins.env
. "$WS/linux/pins.env"
OUT=/out
STARTED_AT="$(date -u '+%Y-%m-%d %H:%M:%S UTC')"
START_SECONDS="$SECONDS"

echo "=============================================================================="
echo " libcodebrix_hmd compile - $RID ($RUST_TARGET)"
echo "=============================================================================="

# --- 0. no network ------------------------------------------------------------------------------
IFACES="$(ls /sys/class/net 2>/dev/null | tr '\n' ' ' | sed 's/ *$//')"
echo "--- 0. network ---"
echo "  interfaces: ${IFACES:-none}"
if [ "$IFACES" = "lo" ] || [ -z "$IFACES" ]; then
    echo "  [ok] no network interface but loopback - this build cannot reach outside"
else
    echo "  [FAIL] this container HAS a network interface ($IFACES) - build.sh must pass --network none" >&2
    exit 1
fi

# --- 1. the cargo home is the image's, untouched -------------------------------------------------
# Prints what is wrong with the cargo home (nothing = clean). A registry/ folder holding only
# CACHEDIR.TAG is allowed AFTER the build: cargo 1.100 creates that marker file even when every
# crate comes from the vendored directory source; anything else in registry/ (index/, cache/,
# src/) would mean crates were fetched or unpacked there.
cargo_home_state() {
    local bad="" extra
    if [ -e "$CARGO_HOME/registry" ]; then
        if [ "${1:-before}" = before ]; then bad="registry/"
        else
            extra="$(ls -A "$CARGO_HOME/registry" | grep -v -x 'CACHEDIR.TAG' | tr '\n' ' ' | sed 's/ *$//' || true)"
            [ -z "$extra" ] || bad="registry/{$extra}"
        fi
    fi
    [ ! -e "$CARGO_HOME/git" ] || bad="$bad git/"
    for f in config config.toml credentials credentials.toml; do [ ! -e "$CARGO_HOME/$f" ] || bad="$bad $f"; done
    printf '%s' "${bad# }"
}
echo "--- 1. cargo home ($CARGO_HOME) ---"
BAD="$(cargo_home_state)"
[ -z "$BAD" ] || { echo "  [FAIL] the cargo home is not clean before the build: $BAD" >&2; exit 1; }
CARGO_HOME_BEFORE="clean (no registry/, git/, config or credentials; contents: $(ls -A "$CARGO_HOME" | tr '\n' ' ' | sed 's/ *$//'))"
echo "  [ok] $CARGO_HOME_BEFORE"
grep -q '^replace-with = "vendored-sources"' "$WS/.cargo/config.toml" && grep -q '^directory = "vendor"' "$WS/.cargo/config.toml" \
    || { echo "  [FAIL] $WS/.cargo/config.toml does not replace crates.io with vendor/" >&2; exit 1; }
echo "  [ok] .cargo/config.toml: crates.io replaced by vendor/, net.offline"

# --- 2. what is compiled: content hashes -----------------------------------------------------------
# A tree hash: sha256 of the sorted "sha256  path" lines of every file (paths relative to the
# workspace). SOURCE = the workspace manifest and lock, .cargo/config.toml and crates/ (the
# library's own source and its workspace dependencies); VENDOR = vendor/.
tree_hash() { ( cd "$WS" && find "$@" -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum | sha256sum | cut -d' ' -f1 ); }
echo "--- 2. source ---"
SOURCE_HASH="$(tree_hash Cargo.toml Cargo.lock .cargo/config.toml crates)"
VENDOR_HASH="$(tree_hash vendor)"
VENDOR_DIRS="$(ls -d "$WS"/vendor/*/ | wc -l)"
LOCK_HASH="$(sha256sum "$WS/Cargo.lock" | cut -d' ' -f1)"
BUILD_STAMP="source ${SOURCE_HASH:0:16}"
echo "  source tree sha256 : $SOURCE_HASH"
echo "  vendored set sha256: $VENDOR_HASH ($VENDOR_DIRS crate folders)"
echo "  Cargo.lock sha256  : $LOCK_HASH"
echo "  build stamp        : $BUILD_STAMP"

# --- 3. licence text current, graph as recorded ------------------------------------------------------
echo "--- 3. licence composition ---"
LICENSE_CHECK="$(bash "$WS/licenses/compose-license-codebrixhmd.sh" --check)"
echo "  [ok] $LICENSE_CHECK"

# --- 4. compile ----------------------------------------------------------------------------------------
export CARGO_TARGET_DIR="$WS/target"
export CARGO_ENCODED_RUSTFLAGS="$RUSTFLAGS_REMAP"
export CODEBRIX_HMD_BUILD_STAMP="$BUILD_STAMP"
CARGO_ARGS=(build --release --locked --offline --message-format=short -p "$CRATE" --lib --example "$LINK_PROBE")
echo "--- 4. cargo ${CARGO_ARGS[*]} (in $WS) ---"
cd "$WS"
if ! cargo "${CARGO_ARGS[@]}" > "$OUT/cargo.log" 2>&1; then
    echo "ERROR: cargo failed - see output/$RID/cargo.log" >&2; tail -40 "$OUT/cargo.log" >&2; exit 1
fi
WARNINGS="$(grep -c '^warning' "$OUT/cargo.log" || true)"
if [ "$WARNINGS" -ne 0 ]; then
    grep -E '^warning' "$OUT/cargo.log" | sed 's/^/  /' >&2
    echo "ERROR: the build has $WARNINGS warning(s); the shipped build must have none" >&2; exit 1
fi
COMPILED_CRATES="$(grep -c '^ *Compiling ' "$OUT/cargo.log" || true)"
BAD="$(cargo_home_state after)"
[ -z "$BAD" ] || { echo "  [FAIL] the build changed the cargo home: $BAD (something was fetched or configured)" >&2; exit 1; }
CARGO_HOME_AFTER="still clean (nothing fetched: no registry index, cache or sources, no git/; contents: $(ls -A "$CARGO_HOME" | tr '\n' ' ' | sed 's/ *$//'); registry/: $(ls -A "$CARGO_HOME/registry" 2>/dev/null | tr '\n' ' ' | sed 's/ *$//'))"
echo "  [ok] $COMPILED_CRATES crates compiled, 0 warnings; cargo home $CARGO_HOME_AFTER"

# --- 5. collect: unstripped twin, stripped file, probe, licence ------------------------------------
echo "--- 5. strip and collect ---"
BUILT="$CARGO_TARGET_DIR/release/$LIB_NAME"
PROBE="$CARGO_TARGET_DIR/release/examples/$LINK_PROBE"
rm -rf "$OUT/unstripped" "$OUT/probe" "$OUT/$LIB_NAME" "$OUT/$LICENSE_NAME"
mkdir -p "$OUT/unstripped" "$OUT/probe"
cp "$BUILT" "$OUT/unstripped/$LIB_NAME"
cp "$BUILT" "$OUT/$LIB_NAME"
strip --strip-unneeded "$OUT/$LIB_NAME"
cp "$PROBE" "$OUT/probe/$LINK_PROBE"
strip --strip-all "$OUT/probe/$LINK_PROBE"
chmod 0755 "$OUT/$LIB_NAME" "$OUT/unstripped/$LIB_NAME" "$OUT/probe/$LINK_PROBE"
cp "$WS/licenses/$LICENSE_NAME" "$OUT/$LICENSE_NAME"
SIZE_UNSTRIPPED="$(stat -c %s "$OUT/unstripped/$LIB_NAME")"
SIZE_STRIPPED="$(stat -c %s "$OUT/$LIB_NAME")"
SIZE_PROBE_UNSTRIPPED="$(stat -c %s "$PROBE")"
ELAPSED=$(( SECONDS - START_SECONDS ))
echo "  $LIB_NAME: $SIZE_UNSTRIPPED bytes unstripped -> $SIZE_STRIPPED bytes stripped; link probe $SIZE_PROBE_UNSTRIPPED bytes unstripped"

# --- 6. record ---------------------------------------------------------------------------------------
cat > "$OUT/BUILD-INFO.txt" <<INFO
libcodebrix_hmd native library - build information
==============================================================================
RID              : $RID ($RUST_TARGET)
Built by         : hmd-native-tools/linux/build.sh -> container-build.sh (compile, in
                   $DERIVED_IMAGE) + container-gate.sh (gate, in the base image)

Pins (linux/pins.env)
------------------------------------------------------------------------------
$(grep -E '^[A-Z_0-9]+=' "$WS/linux/pins.env" | sed 's/^/  /')

Compile (container-build.sh)
------------------------------------------------------------------------------
Compiled         : $STARTED_AT (${ELAPSED}s)
Network          : DISABLED (interfaces: ${IFACES:-none}); every crate from the vendored
                   set, cargo --offline --locked; no cargo cache volume, no fetch step
Cargo home       : before: $CARGO_HOME_BEFORE
                   after : $CARGO_HOME_AFTER
cargo            : cargo ${CARGO_ARGS[*]}
Rust flags       : $RUSTFLAGS_REMAP
Profile          : release (workspace Cargo.toml: opt-level 3, debug true, no LTO,
                   panic unwind); stripped by this script, never by cargo
Crates compiled  : $COMPILED_CRATES
Warnings         : $WARNINGS
Source tree      : sha256 $SOURCE_HASH
                   (Cargo.toml, Cargo.lock, .cargo/config.toml, crates/ of hmd-native-tools)
Vendored set     : sha256 $VENDOR_HASH ($VENDOR_DIRS crate folders in vendor/)
Cargo.lock       : sha256 $LOCK_HASH
Build stamp      : $BUILD_STAMP (in cbhmd_build_info)
Licence check    : $LICENSE_CHECK
Size             : $SIZE_UNSTRIPPED bytes unstripped -> $SIZE_STRIPPED bytes stripped
Link probe       : examples/$LINK_PROBE.rs, $SIZE_PROBE_UNSTRIPPED bytes unstripped (gated, never shipped)
Build image probe:
$(sed 's/^/  /' /usr/local/share/codebrix-hmd-build/toolchain.txt)
INFO
echo "  built in ${ELAPSED}s; output/$RID/BUILD-INFO.txt written"
