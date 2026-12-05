#!/usr/bin/env bash
# ==============================================================================================
# container-gate.sh - VERIFIES libcodebrix_hmd.so inside the pinned manylinux_2_28_x86_64 base
#                     image (the glibc 2.28 userland the library promises to run on),
#                     WITH THE NETWORK DISABLED
# ==============================================================================================
#
# Do not run this on your workstation. build.sh runs it, after container-build.sh, as
#
#     podman run --rm --pull=never --network none \
#         -v build-scratch/linux/stage/hmd-native-tools:/tools:ro  -v output/linux-x64:/out \
#         <the pinned manylinux_2_28_x86_64 image> bash /tools/linux/container-gate.sh
#
# FAILS (exit 1; build.sh then adopts nothing) unless ALL of these hold for the shipped
# (stripped) file:
#   * an x86-64 ELF64 shared object (type DYN) with SONAME LIB_SONAME;
#   * its defined dynamic symbols are EXACTLY specs/expected-exports.txt (no Rust std or crate
#     symbol exported);
#   * the highest GLIBC symbol version it requires is <= GLIBC_MAX (the highest found is printed);
#   * NEEDED is a subset of ALLOWED_DEPS; ldd -r finds no undefined symbol;
#   * no executable stack (GNU_STACK RW), no TEXTREL, no RPATH / RUNPATH;
#   * no absolute path of the build machine is embedded: neither the stripped file nor the
#     unstripped twin's (decompressed) debug information holds /home/, /root/, /tmp/ (except the
#     X server's socket folder /tmp/.X11-unix/, a constant of the X11 client code), the staging
#     path /work/ or the cargo / rustup homes;
#   * the stripped file and its unstripped twin share one build-id;
#   * the compile recorded a clean, untouched cargo home and network-free build (BUILD-INFO.txt);
#   * the licence text beside it is licenses/LICENSE-CodeBrixHmd.txt, byte for byte;
#   * smoke-test.c, compiled here against the header (its _Static_asserts pin the struct
#     layouts), dlopens the file, resolves every function of the header and calls them: ABI
#     version ABI_VERSION, build information naming wgpu WGPU_VERSION and this build's stamp, a
#     headless session without a GPU opened, stepped, given a batch and a panel, and closed;
# and for the LINK PROBE (the whole VR runtime linked; see examples/link_probe.rs): NEEDED a
# subset of ALLOWED_DEPS, glibc <= GLIBC_MAX, no RPATH / RUNPATH, no embedded machine path.
# Results are appended to /out/BUILD-INFO.txt; /out/SHA256SUMS.txt lists the outputs.
# ==============================================================================================
set -euo pipefail
trap 'rc=$?; echo "ERROR: container-gate.sh failed (exit $rc) at line $LINENO: $BASH_COMMAND" >&2' ERR
first_line() { sed -n '1p'; }

TOOLS=/tools
OUT=/out
# shellcheck source=pins.env
. "$TOOLS/linux/pins.env"
LIB="$OUT/$LIB_NAME"
TWIN="$OUT/unstripped/$LIB_NAME"
PROBE="$OUT/probe/$LINK_PROBE"
CONTAINER_OS="$(grep PRETTY_NAME /etc/os-release 2>/dev/null | first_line | cut -d= -f2- | tr -d '"')"
IFACES="$(ls /sys/class/net 2>/dev/null | tr '\n' ' ' | sed 's/ *$//')"
echo "=============================================================================="
echo " libcodebrix_hmd gate - $RID   ($CONTAINER_OS, $(uname -m), network: ${IFACES:-none})"
echo "=============================================================================="
[ "$IFACES" = "lo" ] || [ -z "$IFACES" ] || { echo "ERROR: the gate container has a network ($IFACES)" >&2; exit 1; }
for f in "$LIB" "$TWIN" "$PROBE" "$OUT/$LICENSE_NAME" "$OUT/BUILD-INFO.txt"; do
    [ -f "$f" ] || { echo "ERROR: $f is missing - run container-build.sh first" >&2; exit 1; }
done

FAILED=0
fail() { echo "  [FAIL] $1"; FAILED=1; }
pass() { echo "  [ok] $1"; }

# --- the shipped file ------------------------------------------------------------------------------
echo "--- $LIB_NAME (stripped, the shipped file) ---"
FILE_OUT="$(file -b "$LIB")"
ELF_CLASS="$(readelf -h "$LIB" | awk -F: '/Class:/{gsub(/^ +/,"",$2); print $2}')"
ELF_MACHINE="$(readelf -h "$LIB" | awk -F: '/Machine:/{gsub(/^ +/,"",$2); print $2}')"
ELF_TYPE="$(readelf -h "$LIB" | awk -F: '/Type:/{gsub(/^ +/,"",$2); print $2}' | cut -d' ' -f1)"
if [ "$ELF_CLASS" = "ELF64" ] && [ "$ELF_MACHINE" = "Advanced Micro Devices X86-64" ] && [ "$ELF_TYPE" = "DYN" ]; then
    pass "x86-64 ELF64 shared object ($FILE_OUT)"
else
    fail "ELF: got '$ELF_CLASS' / '$ELF_MACHINE' / '$ELF_TYPE', expected ELF64 / X86-64 / DYN"
fi

SONAME="$(readelf -d "$LIB" | sed -n 's/.*(SONAME).*\[\(.*\)\].*/\1/p')"
if [ "$SONAME" = "$LIB_SONAME" ]; then pass "SONAME: $SONAME"; else fail "SONAME: got '$SONAME', expected '$LIB_SONAME'"; fi

# EXACT export set
EXPORTS="$(nm -D --defined-only "$LIB" | awk '{n=$NF; sub(/@.*/, "", n); print n}' | LC_ALL=C sort -u)"
WANT="$(grep -v -e '^#' -e '^[[:space:]]*$' "$TOOLS/$EXPECTED_EXPORTS_FILE" | LC_ALL=C sort -u)"
MISSING="$(LC_ALL=C comm -23 <(printf '%s\n' "$WANT") <(printf '%s\n' "$EXPORTS") | tr '\n' ' ' | sed 's/ *$//')"
EXTRA="$(LC_ALL=C comm -13 <(printf '%s\n' "$WANT") <(printf '%s\n' "$EXPORTS") | tr '\n' ' ' | sed 's/ *$//')"
EXPORT_COUNT="$(printf '%s\n' "$EXPORTS" | grep -c . || true)"
if [ -n "$MISSING" ]; then fail "missing exports: $MISSING"; else pass "every symbol of $EXPECTED_EXPORTS_FILE exported: $(printf '%s ' $WANT)"; fi
if [ -n "$EXTRA" ]; then fail "unexpected exports: $(printf '%s' "$EXTRA" | cut -c1-400)"; else pass "nothing else exported ($EXPORT_COUNT defined dynamic symbols in total; no Rust symbols)"; fi

# glibc floor
glibc_max_of() { { objdump -T "$1" | grep -oE 'GLIBC_[0-9]+\.[0-9]+(\.[0-9]+)?' | sed 's/GLIBC_//' | sort -V -u | tail -1; } || true; }
glibc_ok() { [ "$1" = "none" ] || printf '%s\n%s\n' "$1" "$GLIBC_MAX" | sort -V -C; }
GLIBC_FLOOR="$(glibc_max_of "$LIB")"; GLIBC_FLOOR="${GLIBC_FLOOR:-none}"
if glibc_ok "$GLIBC_FLOOR"; then pass "highest GLIBC symbol version required: $GLIBC_FLOOR (allowed <= $GLIBC_MAX)"
else fail "highest GLIBC symbol version required is $GLIBC_FLOOR, NEWER than the allowed $GLIBC_MAX"; fi
GLIBC_VERSIONS="$(objdump -T "$LIB" | grep -oE 'GLIBC_[0-9.]+' | sort -V -u | tr '\n' ' ' | sed 's/ *$//' || true)"

# NEEDED
needed_of() { objdump -p "$1" | awk '/NEEDED/ {print $2}' | sort; }
not_allowed() { local d u=""; for d in $1; do case " $ALLOWED_DEPS " in *" $d "*) ;; *) u="$u $d" ;; esac; done; printf '%s' "${u# }"; }
DEPS="$(needed_of "$LIB")"
UNEXPECTED="$(not_allowed "$DEPS")"
if [ -n "$UNEXPECTED" ]; then fail "unexpected NEEDED: $UNEXPECTED (allowed: $ALLOWED_DEPS)"
else pass "NEEDED: $(printf '%s ' $DEPS)(all in the allowed set)"; fi
LDD_OUT="$(ldd -r "$LIB" 2>&1 || true)"
UNDEFINED="$(printf '%s\n' "$LDD_OUT" | grep -i 'undefined symbol' || true)"
if [ -n "$UNDEFINED" ]; then fail "ldd -r reports undefined symbols:"; printf '%s\n' "$UNDEFINED" | sed 's/^/         /'
else pass "ldd -r: no undefined symbols"; fi

# stack, text relocations, run paths
STACK_FLAGS="$(readelf -lW "$LIB" | awk '/GNU_STACK/{print $7}')"
if [ "$STACK_FLAGS" = "RW" ]; then pass "GNU_STACK is RW (no executable stack)"; else fail "GNU_STACK flags '$STACK_FLAGS' (expected RW)"; fi
if readelf -d "$LIB" | grep -q TEXTREL; then fail "TEXTREL present (non-PIC code)"; else pass "no TEXTREL"; fi
RPATHS="$(readelf -d "$LIB" | grep -E '\((RPATH|RUNPATH)\)' || true)"
if [ -z "$RPATHS" ]; then pass "no RPATH / RUNPATH"; else fail "RPATH/RUNPATH present: $RPATHS"; fi

# embedded machine paths (the twin's debug sections are compressed: decompress a copy first)
PATH_PATTERN='/home/|/root/|/tmp/|/work/|/work$|/usr/local/cargo|/usr/local/rustup|build-scratch'
SCRATCH_DIR="$(mktemp -d)"
objcopy --decompress-debug-sections "$TWIN" "$SCRATCH_DIR/twin.so"
# /tmp/.X11-unix/ is the X server's socket folder, a constant of x11rb (the display's RandR lease),
# not a path of any build machine.
paths_in() { strings -a "$1" | grep -E "$PATH_PATTERN" | grep -v -F '/tmp/.X11-unix/' | sort -u | head -5 || true; }
P_LIB="$(paths_in "$LIB")"; P_TWIN="$(paths_in "$SCRATCH_DIR/twin.so")"
if [ -z "$P_LIB" ]; then pass "no machine path embedded in the shipped file (strings: none of $PATH_PATTERN)"
else fail "machine paths embedded in the shipped file: $(printf '%s' "$P_LIB" | tr '\n' ' ')"; fi
if [ -z "$P_TWIN" ]; then pass "no machine path in the unstripped twin's decompressed debug information either"
else fail "machine paths in the unstripped twin: $(printf '%s' "$P_TWIN" | tr '\n' ' ')"; fi
# The path roots the debug information does hold: the remapped compilation folder
# (hmd-native-tools) and rustc's own /rustc/<commit>/ for the standard library.
SOURCE_PATHS="$(strings -a "$SCRATCH_DIR/twin.so" | grep -oE '^(hmd-native-tools$|/rustc/[0-9a-f]+)' | sort -u | tr '\n' ' ' | sed 's/ *$//' || true)"

# build-id
build_id_of() { { readelf -n "$1" 2>/dev/null || true; } | awk '/Build ID/{print $3}' | first_line; }
BUILD_ID="$(build_id_of "$LIB")"; BUILD_ID_TWIN="$(build_id_of "$TWIN")"
if [ -n "$BUILD_ID" ] && [ "$BUILD_ID" = "$BUILD_ID_TWIN" ]; then pass "build-id $BUILD_ID identical in the stripped file and its unstripped twin"
else fail "build-id mismatch or missing: stripped '$BUILD_ID', unstripped '$BUILD_ID_TWIN'"; fi

# the compile's own record: network off, cargo home clean
if grep -q '^Network          : DISABLED' "$OUT/BUILD-INFO.txt" && grep -q '^Cargo home       : before: clean' "$OUT/BUILD-INFO.txt" \
   && grep -q '^                   after : still clean' "$OUT/BUILD-INFO.txt" && grep -q '^Warnings         : 0$' "$OUT/BUILD-INFO.txt"; then
    pass "compiled with no network, from a clean cargo home that stayed clean (nothing fetched), 0 warnings"
else
    fail "BUILD-INFO.txt does not record a network-free build from a clean cargo home with 0 warnings"
fi
BUILD_STAMP="$(sed -n 's/^Build stamp      : \(source [0-9a-f]*\) .*/\1/p' "$OUT/BUILD-INFO.txt")"
[ -n "$BUILD_STAMP" ] || fail "BUILD-INFO.txt names no build stamp"

# licence text
if cmp -s "$OUT/$LICENSE_NAME" "$TOOLS/licenses/$LICENSE_NAME"; then
    pass "$LICENSE_NAME beside it is licenses/$LICENSE_NAME byte for byte (sha256 $(sha256sum "$OUT/$LICENSE_NAME" | cut -d' ' -f1))"
else
    fail "$LICENSE_NAME differs from licenses/$LICENSE_NAME"
fi

# dlopen smoke test
echo "  --- smoke test (smoke-test.c, compiled here, against the stripped file) ---"
cc -std=c11 -O1 -Wall -Wextra -Werror -I "$TOOLS/crates/codebrix-hmd/include" -o "$SCRATCH_DIR/smoke-test" "$TOOLS/linux/smoke-test.c" -ldl
SMOKE_OUT="$("$SCRATCH_DIR/smoke-test" "$LIB" "$ABI_VERSION" "$WGPU_VERSION" "$BUILD_STAMP" 2>&1)" && SMOKE_RC=0 || SMOKE_RC=$?
SMOKE_SHOWN="$(printf '%s\n' "$SMOKE_OUT" | grep -v '^ok:' || true)"
printf '%s\n' "$SMOKE_SHOWN" | sed 's/^/    /'
if [ "$SMOKE_RC" -eq 0 ]; then pass "smoke test: $(printf '%s\n' "$SMOKE_OUT" | tail -1)"
else fail "smoke test exited $SMOKE_RC"; fi
SMOKE_CC="$(cc --version | first_line)"

# --- the link probe (the whole runtime linked) -------------------------------------------------------
echo "--- link probe ($LINK_PROBE: the whole VR runtime linked; never shipped) ---"
PROBE_DEPS="$(needed_of "$PROBE")"
PROBE_UNEXPECTED="$(not_allowed "$PROBE_DEPS")"
if [ -n "$PROBE_UNEXPECTED" ]; then fail "link probe: unexpected NEEDED: $PROBE_UNEXPECTED (allowed: $ALLOWED_DEPS)"
else pass "link probe NEEDED: $(printf '%s ' $PROBE_DEPS)(all in the allowed set)"; fi
PROBE_GLIBC="$(glibc_max_of "$PROBE")"; PROBE_GLIBC="${PROBE_GLIBC:-none}"
if glibc_ok "$PROBE_GLIBC"; then pass "link probe: highest GLIBC symbol version required: $PROBE_GLIBC (allowed <= $GLIBC_MAX)"
else fail "link probe requires GLIBC $PROBE_GLIBC, NEWER than the allowed $GLIBC_MAX"; fi
PROBE_RPATHS="$(readelf -d "$PROBE" | grep -E '\((RPATH|RUNPATH)\)' || true)"
if [ -z "$PROBE_RPATHS" ]; then pass "link probe: no RPATH / RUNPATH"; else fail "link probe: RPATH/RUNPATH present: $PROBE_RPATHS"; fi
P_PROBE="$(paths_in "$PROBE")"
if [ -z "$P_PROBE" ]; then pass "link probe: no machine path embedded"; else fail "link probe: machine paths embedded: $(printf '%s' "$P_PROBE" | tr '\n' ' ')"; fi
PROBE_RUN="$("$PROBE" 2>&1 | first_line || true)"
case "$PROBE_RUN" in "libcodebrix_hmd ABI $ABI_VERSION: "*) pass "link probe runs here (glibc 2.28): $PROBE_RUN" ;; *) fail "link probe did not run here: $PROBE_RUN" ;; esac
rm -rf "$SCRATCH_DIR"

if [ "$FAILED" -ne 0 ]; then
    echo
    echo "VERIFICATION FAILED. output/$RID is left in place for inspection, but this build must not"
    echo "be adopted into the package."
    exit 1
fi
echo

# --- record --------------------------------------------------------------------------------------------
SHA="$(sha256sum "$LIB" | cut -d' ' -f1)"
SHA_TWIN="$(sha256sum "$TWIN" | cut -d' ' -f1)"
( cd "$OUT" && sha256sum "$LIB_NAME" "unstripped/$LIB_NAME" "$LICENSE_NAME" > SHA256SUMS.txt )
cat >> "$OUT/BUILD-INFO.txt" <<INFO

Gate (container-gate.sh): PASSED
------------------------------------------------------------------------------
Gate image       : ${IMAGE_X64%%:*}@$IMAGE_X64_DIGEST
Gate container   : $CONTAINER_OS ($(uname -m)), network: ${IFACES:-none}
binutils         : $(readelf --version | first_line)
Smoke test cc    : $SMOKE_CC

Result
------------------------------------------------------------------------------
File             : $LIB_NAME ($FILE_OUT)
SONAME           : $SONAME
Build-id         : $BUILD_ID
Size (stripped)  : $(stat -c %s "$LIB") bytes
Size (unstripped): $(stat -c %s "$TWIN") bytes -> unstripped/$LIB_NAME
SHA256           : $SHA
SHA256 unstripped: $SHA_TWIN
Exports          : $EXPORT_COUNT, exactly $EXPECTED_EXPORTS_FILE: $(printf '%s ' $EXPORTS)
GLIBC versions   : $GLIBC_VERSIONS (highest $GLIBC_FLOOR; allowed <= $GLIBC_MAX)
NEEDED           : $(printf '%s ' $DEPS)
Stack / relocs   : GNU_STACK $STACK_FLAGS; no TEXTREL; no RPATH / RUNPATH
Machine paths    : none (stripped file and decompressed unstripped twin); the twin's
                   debug information has the path roots: ${SOURCE_PATHS:-none}
Licence beside   : $LICENSE_NAME, sha256 $(sha256sum "$OUT/$LICENSE_NAME" | cut -d' ' -f1)

Link probe (examples/$LINK_PROBE.rs: the whole VR runtime linked; never shipped)
------------------------------------------------------------------------------
NEEDED           : $(printf '%s ' $PROBE_DEPS)
Highest GLIBC    : $PROBE_GLIBC (allowed <= $GLIBC_MAX)
Runs on 2.28     : $PROBE_RUN

Smoke test (smoke-test.c against the stripped file, in the gate container)
------------------------------------------------------------------------------
$SMOKE_SHOWN
INFO
echo "--- gate passed ---"
echo "  $LIB"
echo "  $(stat -c %s "$LIB") bytes, sha256 $SHA"
