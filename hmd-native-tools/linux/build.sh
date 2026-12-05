#!/usr/bin/env bash
# ==============================================================================================
# build.sh - build, gate and adopt libcodebrix_hmd.so for linux-x64
# ==============================================================================================
#
#   ./build.sh
#
# Options (environment variables):
#   FORCE_IMAGE_REBUILD=1   rebuild the build image even if it exists (after a pin change in
#                           pins.env, or to refresh it deliberately; uses the network)
#   ADOPT=0                 do NOT copy the gated result into the package (default ADOPT=1)
#
# WHAT THIS DOES
#   1. IMAGE. Makes sure the build image codebrix-hmd-build-x86_64 exists (Containerfile.x86_64:
#      the digest-pinned manylinux_2_28_x86_64 base + rustup + Rust RUST_TOOLCHAIN, minimal).
#      Building it is THE ONE STEP THAT USES THE NETWORK: rustup and the toolchain, and the base
#      image if it is not on this machine yet (pulled by its digest). Once it exists it is reused;
#      a reused image whose Rust toolchain differs from pins.env stops the build.
#   2. STAGE. Copies what the compile needs (the repository's LICENSE; from hmd-native-tools/:
#      the workspace manifest and lock, .cargo/, crates/, tools/ (cargo loads every workspace
#      member's manifest), vendor/, licenses/, specs/, linux/, THIRD-PARTY-NOTICES.txt) into
#      build-scratch/linux/stage/. The containers mount that COPY read-only at /work, so edits in
#      the working tree during a build cannot disturb it. The target folder starts empty: every
#      build compiles everything from scratch.
#   3. COMPILE. `podman run --network none --pull=never` of the build image: container-build.sh
#      (proves there is no network, that the cargo home is clean; checks the licence text;
#      cargo build --release --locked --offline from the vendored crates only; strips; records
#      BUILD-INFO.txt with every pin and the source / vendored-set hashes).
#   4. GATE. `podman run --network none --pull=never` of the pinned BASE image (the glibc 2.28
#      userland itself): container-gate.sh (exports, glibc floor, NEEDED, ELF checks, embedded
#      paths, build-id, licence text, dlopen smoke test, the link probe). Any failure stops here.
#   5. ADOPT (ADOPT=1): ../../src/CodeBrix.WebGpu.VR.LinuxX64/runtimes/linux-x64/native/
#      {libcodebrix_hmd.so, LICENSE-CodeBrixHmd.txt} and ../unstripped/linux-x64/libcodebrix_hmd.so.
#      Before copying, the new file is compared with the one already adopted (REPRODUCIBILITY:
#      the same source must give the same bytes). Record the build in ../BUILD-PROVENANCE.txt
#      from output/linux-x64/BUILD-INFO.txt.
#
# NEEDS: podman. THIS SCRIPT NEVER INSTALLS ANYTHING ON YOUR MACHINE. If a prerequisite is
# missing it names it and stops.
# ==============================================================================================

set -euo pipefail
trap 'rc=$?; echo "ERROR: build.sh failed (exit $rc) at line $LINENO: $BASH_COMMAND" >&2' ERR

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
TOOLS_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"           # hmd-native-tools/
REPO_DIR="$(cd "$TOOLS_DIR/.." && pwd)"
SCRATCH="$TOOLS_DIR/build-scratch/linux"
STAGE="$SCRATCH/stage"
TARGET_DIR="$SCRATCH/target"
ENGINE=podman

# shellcheck source=pins.env
. "$SCRIPT_DIR/pins.env"
OUT="$TOOLS_DIR/output/$RID"
NATIVE_DIR="$REPO_DIR/src/CodeBrix.WebGpu.VR.LinuxX64/runtimes/$RID/native"
UNSTRIPPED_DIR="$TOOLS_DIR/unstripped/$RID"
BASE="${IMAGE_X64%%:*}@$IMAGE_X64_DIGEST"
STARTED="$SECONDS"

# ----------------------------------------------------------------------------------------------
# Prerequisites - checked, never installed
# ----------------------------------------------------------------------------------------------
command -v podman > /dev/null 2>&1 || { echo "ERROR: podman is not installed. Debian: sudo apt install podman (this script installs nothing)." >&2; exit 1; }
[ "$(uname -m)" = x86_64 ] || { echo "ERROR: this build runs the x86_64 image natively; this machine is $(uname -m)." >&2; exit 1; }
for f in "$REPO_DIR/LICENSE" "$TOOLS_DIR/Cargo.toml" "$TOOLS_DIR/Cargo.lock" "$TOOLS_DIR/.cargo/config.toml" \
         "$TOOLS_DIR/crates/$CRATE/Cargo.toml" "$TOOLS_DIR/crates/$CRATE/include/codebrix_hmd.h" \
         "$TOOLS_DIR/$EXPECTED_EXPORTS_FILE" "$TOOLS_DIR/licenses/$LICENSE_NAME" "$TOOLS_DIR/licenses/compose-license-codebrixhmd.sh" \
         "$TOOLS_DIR/licenses/crates.tsv" "$TOOLS_DIR/THIRD-PARTY-NOTICES.txt" "$SCRIPT_DIR/Containerfile.x86_64" \
         "$SCRIPT_DIR/container-build.sh" "$SCRIPT_DIR/container-gate.sh" "$SCRIPT_DIR/smoke-test.c"; do
    [ -f "$f" ] || { echo "ERROR: $f is missing. It is part of this repository - restore it from git." >&2; exit 1; }
done
[ -d "$TOOLS_DIR/vendor" ] || { echo "ERROR: $TOOLS_DIR/vendor is missing (README.txt, VENDORED CRATES)." >&2; exit 1; }

# ----------------------------------------------------------------------------------------------
# 1. The build image (the one network step)
# ----------------------------------------------------------------------------------------------
ensure_image() {
    if [ "${FORCE_IMAGE_REBUILD:-0}" != "1" ] && "$ENGINE" image exists "$DERIVED_IMAGE" 2>/dev/null; then
        local have
        have="$("$ENGINE" image inspect --format '{{index .Labels "codebrix.webgpu.vr.rust-toolchain"}}' "$DERIVED_IMAGE")"
        if [ "$have" != "$RUST_TOOLCHAIN" ]; then
            echo "ERROR: the image $DERIVED_IMAGE holds Rust '$have', pins.env says $RUST_TOOLCHAIN." >&2
            echo "       Rebuild it deliberately:   FORCE_IMAGE_REBUILD=1 $0" >&2
            exit 1
        fi
        echo "  image     : $DERIVED_IMAGE (already built - reusing; Rust $have)"
        return 0
    fi
    if ! "$ENGINE" image exists "$BASE" 2>/dev/null; then
        echo "  base      : $BASE is not on this machine - pulling it by its digest (network)"
        "$ENGINE" pull "$BASE"
    fi
    local ctx="$SCRATCH/image-context"
    rm -rf "$ctx"; mkdir -p "$ctx"
    cp "$SCRIPT_DIR/Containerfile.x86_64" "$ctx/"
    echo "  image     : $DERIVED_IMAGE - building it now (rustup + Rust $RUST_TOOLCHAIN: the one network step)"
    local t0="$SECONDS"
    "$ENGINE" build --pull=never --platform linux/amd64 -f "$ctx/Containerfile.x86_64" -t "$DERIVED_IMAGE" \
        --label "$LABEL_PREFIX=1" \
        --build-arg BASE_IMAGE="$BASE" --build-arg RUST_TOOLCHAIN="$RUST_TOOLCHAIN" \
        --build-arg RUST_TOOLCHAIN_COMMIT="$RUST_TOOLCHAIN_COMMIT" --build-arg RUSTUP_PROFILE="$RUSTUP_PROFILE" \
        --build-arg RUST_TARGET="$RUST_TARGET" "$ctx"
    rm -rf "$ctx"
    echo "  image     : built in $(( SECONDS - t0 ))s, id $("$ENGINE" image inspect --format '{{.Id}}' "$DERIVED_IMAGE")"
}

# ----------------------------------------------------------------------------------------------
# 2. Stage a copy of what the compile needs
# ----------------------------------------------------------------------------------------------
stage_source() {
    rm -rf "$STAGE" "$TARGET_DIR"
    mkdir -p "$STAGE/hmd-native-tools" "$TARGET_DIR"
    cp -p "$REPO_DIR/LICENSE" "$STAGE/LICENSE"
    local item
    for item in Cargo.toml Cargo.lock .cargo crates tools vendor licenses specs linux THIRD-PARTY-NOTICES.txt; do
        cp -a "$TOOLS_DIR/$item" "$STAGE/hmd-native-tools/$item"
    done
    mkdir -p "$STAGE/hmd-native-tools/target"     # mount point of the target folder (the stage is read-only)
    echo "  staged    : LICENSE + hmd-native-tools/{Cargo.toml, Cargo.lock, .cargo, crates, tools, vendor, licenses, specs, linux, THIRD-PARTY-NOTICES.txt}"
    echo "              -> build-scratch/linux/stage ($(du -sh "$STAGE" | cut -f1)), mounted read-only at $STAGE_PATH"
}

# ----------------------------------------------------------------------------------------------
# 5. Adopt
# ----------------------------------------------------------------------------------------------
REPRODUCIBLE="not compared (nothing adopted before)"
compare_with_adopted() {
    if [ -f "$NATIVE_DIR/$LIB_NAME" ]; then
        if cmp -s "$OUT/$LIB_NAME" "$NATIVE_DIR/$LIB_NAME"; then
            REPRODUCIBLE="IDENTICAL to the library adopted before (sha256 $(sha256sum "$OUT/$LIB_NAME" | cut -d' ' -f1))"
        else
            REPRODUCIBLE="DIFFERENT from the library adopted before ($(sha256sum "$NATIVE_DIR/$LIB_NAME" | cut -d' ' -f1) -> $(sha256sum "$OUT/$LIB_NAME" | cut -d' ' -f1)); expected only when the source, the vendored set or a pin changed"
        fi
    fi
    echo "  compared  : $REPRODUCIBLE"
    printf '\nAgainst adopted  : %s\n' "$REPRODUCIBLE" >> "$OUT/BUILD-INFO.txt"
}

adopt() {
    if [ "${ADOPT:-1}" = "0" ]; then echo "  adopt     : skipped (ADOPT=0) - the result stays in output/$RID"; return 0; fi
    for f in "$LIB_NAME" "$LICENSE_NAME" "unstripped/$LIB_NAME"; do
        [ -f "$OUT/$f" ] || { echo "ERROR: output/$RID/$f is missing; not adopting." >&2; exit 1; }
    done
    mkdir -p "$NATIVE_DIR" "$UNSTRIPPED_DIR"
    cp "$OUT/$LIB_NAME" "$OUT/$LICENSE_NAME" "$NATIVE_DIR/"
    cp "$OUT/unstripped/$LIB_NAME" "$UNSTRIPPED_DIR/$LIB_NAME"
    echo "  adopt     : -> src/CodeBrix.WebGpu.VR.LinuxX64/runtimes/$RID/native/ ($LIB_NAME + $LICENSE_NAME)"
    echo "              -> hmd-native-tools/unstripped/$RID/$LIB_NAME"
}

# ----------------------------------------------------------------------------------------------
# Main
# ----------------------------------------------------------------------------------------------
mkdir -p "$SCRATCH"
echo "container engine : $ENGINE $("$ENGINE" --version | awk '{print $NF}')"
echo "tools folder     : hmd-native-tools/"
echo "base image       : $BASE"
echo "Rust toolchain   : $RUST_TOOLCHAIN (in $DERIVED_IMAGE)"
echo "adopt into src   : $([ "${ADOPT:-1}" = "0" ] && echo no || echo yes)"
ensure_image
stage_source

echo
echo "--- compile ($DERIVED_IMAGE, --network none) ---"
rm -rf "$OUT"; mkdir -p "$OUT"
t0="$SECONDS"
"$ENGINE" run --rm --pull=never --network none --platform linux/amd64 --label "$LABEL_PREFIX=1" \
    -v "$STAGE":"$STAGE_PATH":ro,Z -v "$TARGET_DIR":"$STAGE_PATH/hmd-native-tools/target":Z -v "$OUT":/out:Z \
    "$DERIVED_IMAGE" bash "$STAGE_PATH/hmd-native-tools/linux/container-build.sh"
COMPILE_SECONDS=$(( SECONDS - t0 ))
rm -rf "$TARGET_DIR"

echo
echo "--- gate ($BASE, --network none) ---"
"$ENGINE" run --rm --pull=never --network none --platform linux/amd64 --label "$LABEL_PREFIX=1" \
    -v "$STAGE/hmd-native-tools":/tools:ro,Z -v "$OUT":/out:Z \
    "$BASE" bash /tools/linux/container-gate.sh

echo
echo "--- adopt ---"
compare_with_adopted
adopt
printf 'Build image      : %s (id %s)\nTimings          : compile container %ss; whole build.sh run %ss\n' \
    "$DERIVED_IMAGE" "$("$ENGINE" image inspect --format '{{.Id}}' "$DERIVED_IMAGE")" "$COMPILE_SECONDS" "$(( SECONDS - STARTED ))" >> "$OUT/BUILD-INFO.txt"
rm -rf "$STAGE"

echo
echo "=============================================================================="
echo " Done in $(( SECONDS - STARTED ))s. Outputs are in hmd-native-tools/output/$RID/"
echo "   $LIB_NAME            stripped, the file the package ships"
echo "   $LICENSE_NAME   licenses/$LICENSE_NAME, shipped beside it"
echo "   BUILD-INFO.txt                pins, toolchain, hashes, gate results, reproducibility"
echo "   unstripped/$LIB_NAME the pre-strip twin, for crash triage; never shipped"
echo " Record the build in ../BUILD-PROVENANCE.txt from its BUILD-INFO.txt."
echo "=============================================================================="
