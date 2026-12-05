#!/usr/bin/env bash
# ==============================================================================================
# compose-license-codebrixhmd.sh - THE generator of licenses/LICENSE-CodeBrixHmd.txt
# ==============================================================================================
#
#   ./compose-license-codebrixhmd.sh               print the composed text to stdout
#   ./compose-license-codebrixhmd.sh --write       (re)write licenses/LICENSE-CodeBrixHmd.txt
#   ./compose-license-codebrixhmd.sh --check       exit 1 unless LICENSE-CodeBrixHmd.txt is exactly
#                                                  what the inputs compose AND the graph column of
#                                                  crates.tsv is exactly the crate graph cargo
#                                                  reports now (needs cargo; offline)
#   ./compose-license-codebrixhmd.sh --update-tsv  rewrite the graph column of crates.tsv from the
#                                                  crate graph (needs cargo; offline), then --write
#
# LICENSE-CodeBrixHmd.txt ships beside libcodebrix_hmd.so (the CodeBrix.WebGpu.VR.LinuxX64
# package). It is made of three parts:
#
#   PART 1  this project's own licence: ../../LICENSE (Apache-2.0), verbatim;
#   PART 2  the notices of the third-party code PORTED into the library: from reference drivers
#           (Monado, OpenHMD as a cross-check, linuxvideo; sections 1 to 4 and 7), and into the 2D
#           crate from vello, Skia and .NET (section 12) and from the feTurbulence reference code
#           of SVG 1.1 (W3C; section 13), and into the 3D scene three published tone curves
#           (section 14) of ../THIRD-PARTY-NOTICES.txt, verbatim (sections 5, 6, 8 to 11 are
#           facts, the crate list, crate licence texts PART 3 carries, published methods with no
#           code taken, and the tool-only sound crate: not part of the library);
#   PART 3  every third-party crate in the library's dependency GRAPH, grouped by the licence it
#           is used under, each licence text taken FROM THE VENDORED CRATE ITSELF
#           (../vendor/NAME-VERSION/); for a crate that publishes no licence file, the standard
#           text of the licence its manifest declares, from texts/ (said so in the file).
#
# THE GRAPH, NOT THE LINK. The crates are those of
#     cargo tree -p codebrix-hmd --target x86_64-unknown-linux-gnu -e normal,no-proc-macro
# (normal dependencies; build scripts, build-only crates and procedural macros run while
# compiling and are not part of the library, so they are left out). The linker may drop unused
# parts of a crate, but the graph is what the library is made of, so the licence text describes
# every crate the library is built from, used or not. The
# graph is recorded in crates.tsv (last column, "in libcodebrix_hmd"); --check proves that column
# equals the graph cargo reports, so the composition cannot drift from the build.
#
# FAILS (exit 1) when a crate of the graph is missing from crates.tsv, has a verdict that is not
# "accepted", is used under a licence that is not cleared below, or has no licence text: a file
# in its vendored folder matching the licence it is used under, or (only for a crate crates.tsv
# records as publishing no licence file) a standard text in texts/.
#
# Deterministic: LC_ALL=C sorting, no dates, no paths of this machine; the same inputs give the
# same bytes on any machine. Needs bash, awk, sed, sort, sha256sum (and cargo for --check and
# --update-tsv). Reads only this repository.
# ==============================================================================================
set -euo pipefail
trap 'rc=$?; echo "ERROR: compose-license-codebrixhmd.sh failed (exit $rc) at line $LINENO: $BASH_COMMAND" >&2' ERR
export LC_ALL=C

LIC="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
TOOLS_DIR="$(cd "$LIC/.." && pwd)"                 # hmd-native-tools/
REPO_DIR="$(cd "$TOOLS_DIR/.." && pwd)"
TARGET_FILE="$LIC/LICENSE-CodeBrixHmd.txt"
TSV="$LIC/crates.tsv"
VENDOR="$TOOLS_DIR/vendor"
NOTICES="$TOOLS_DIR/THIRD-PARTY-NOTICES.txt"
OWN_LICENSE="$REPO_DIR/LICENSE"
TRIPLE=x86_64-unknown-linux-gnu
# The licences a crate of the shipped library may be used under (licenses/crates.tsv verdicts:
# the standard permissive set and the decisions recorded for CodeBrix.WebGpu). Printed in this
# order.
CLEARED="MIT Apache-2.0 BSD-2-Clause BSD-3-Clause 0BSD Zlib ISC Unicode-3.0 CC0-1.0"
# The workspace crates the library's graph must hold - no more (never codebrix-hmd-audio, never
# a tool), no fewer.
WORKSPACE_GRAPH="codebrix-hmd codebrix-hmd-animation codebrix-hmd-constellation codebrix-hmd-core codebrix-hmd-display codebrix-hmd-gpu codebrix-hmd-graphics codebrix-hmd-hidraw codebrix-hmd-profile codebrix-hmd-record codebrix-hmd-runtime codebrix-hmd-session codebrix-hmd-tracking codebrix-hmd-v4l2 codebrix-hmd-vio codebrix-hmd-vision codebrix-hmd-wmr"
TAB="$(printf '\t')"

die() { echo "ERROR: $*" >&2; exit 1; }
rule() { printf '%s\n' '--------------------------------------------------------------------------------'; }
banner() { printf '%s\n' '================================================================================'; }

# ----------------------------------------------------------------------------------------------
# The graph (cargo): "name version<TAB>declared expression" per third-party crate, sorted.
# ----------------------------------------------------------------------------------------------
cargo_graph() {
    command -v cargo > /dev/null 2>&1 || die "cargo is needed for --check / --update-tsv (this script installs nothing)"
    local raw
    raw="$(cd "$TOOLS_DIR" && cargo tree --offline --locked -p codebrix-hmd --target "$TRIPLE" \
            -e normal,no-proc-macro --prefix none -f '{p}|{l}')" || die "cargo tree failed"
    raw="$(printf '%s\n' "$raw" | sed -e 's/ (\*)$//' | sort -u)"
    # workspace members carry their path in parentheses
    local members
    members="$(printf '%s\n' "$raw" | grep ' (/' | sed -e 's/ v.*//' | sort -u | tr '\n' ' ' | sed 's/ $//')"
    [ "$members" = "$WORKSPACE_GRAPH" ] || die "the workspace crates in codebrix-hmd's graph are '$members', expected '$WORKSPACE_GRAPH' (codebrix-hmd-audio and the tools must never be in it)"
    printf '%s\n' "$raw" | grep -v ' (/' | awk -F'|' '{ split($1, p, " "); v = p[2]; sub(/^v/, "", v); print p[1] " " v "\t" $2 }' | sort -u
}

# ----------------------------------------------------------------------------------------------
# crates.tsv (columns: name, version, declared, licence files, in vendor/, verdict,
# in libcodebrix_hmd). The graph = the rows whose last column is "yes".
# ----------------------------------------------------------------------------------------------
tsv_rows() { grep -v '^#' "$TSV" | grep .; }
tsv_graph_rows() { tsv_rows | awk -F'\t' '$7 == "yes"' | sort -t "$TAB" -k1,1 -k2,2; }

used_under() {   # verdict -> the licence(s) used, " AND "-joined
    printf '%s\n' "$1" | sed -n 's/.*used under \([^);]*\).*/\1/p' | sed 's/ *$//'
}

# The licence file of a vendored crate for one SPDX identifier, by name, then by content.
find_licence_file() {   # $1 crate dir, $2 SPDX -> file name or nothing
    local dir="$1" spdx="$2" f lower marker
    for f in $(ls -1 "$dir" | sort); do
        [ -f "$dir/$f" ] || continue
        lower="$(printf '%s' "$f" | tr 'A-Z' 'a-z')"
        case "$spdx:$lower" in
            MIT:licen[cs]e-mit|MIT:licen[cs]e-mit.*|MIT:licen[cs]e.mit|MIT:licen[cs]e_mit*|MIT:mit-licen[cs]e*) echo "$f"; return ;;
            Apache-2.0:licen[cs]e-apache|Apache-2.0:licen[cs]e-apache.*|Apache-2.0:licen[cs]e.apache|Apache-2.0:licen[cs]e_apache*|Apache-2.0:apache-licen[cs]e*) echo "$f"; return ;;
            Zlib:licen[cs]e-zlib*|Zlib:licen[cs]e.zlib*) echo "$f"; return ;;
            Unicode-3.0:licen[cs]e-unicode*|Unicode-3.0:licen[cs]e.unicode*) echo "$f"; return ;;
            BSD-2-Clause:licen[cs]e-bsd*|BSD-3-Clause:licen[cs]e-bsd*) echo "$f"; return ;;
        esac
    done
    case "$spdx" in
        MIT) marker='Permission is hereby granted, free of charge' ;;
        Apache-2.0) marker='Apache License' ;;
        Zlib) marker="This software is provided 'as-is'" ;;
        ISC|0BSD) marker='Permission to use, copy, modify, and/or distribute' ;;
        BSD-2-Clause|BSD-3-Clause) marker='Redistribution and use in source and binary forms' ;;
        CC0-1.0) marker='CC0' ;;
        Unicode-3.0) marker='UNICODE LICENSE' ;;
        *) return ;;
    esac
    for f in $(ls -1 "$dir" | sort); do
        lower="$(printf '%s' "$f" | tr 'A-Z' 'a-z')"
        case "$lower" in licen[cs]e|licen[cs]e.md|licen[cs]e.txt|copying|copying.md|copying.txt) ;; *) continue ;; esac
        grep -q -F "$marker" "$dir/$f" && { echo "$f"; return; }
    done
}

# Copyright / notice files a crate publishes beside its licence (printed with its licence text).
notice_files() { ls -1 "$1" | grep -i -E '^(copyright|notice)([.-].*)?$' | sort || true; }

authors_of() {   # the authors array of a vendored Cargo.toml, as one line
    awk '/^\[package\]/{p=1; next} /^\[/{p=0} p && /^authors = \[/{a=1} a{print} a && /\]/{exit}' "$1/Cargo.toml" | \
        tr '\n' ' ' | sed -e 's/^authors = \[//' -e 's/\][[:space:]]*$//' -e 's/"//g' -e 's/,[[:space:]]*$//' -e 's/[[:space:]]\+/ /g' -e 's/^ //' -e 's/ $//'
}

# Validates every graph row; prints "name<TAB>version<TAB>used<TAB>declared<TAB>files" rows.
graph_entries() {
    local rows name version declared files invendor verdict ingraph used term dir
    rows="$(tsv_graph_rows)"
    [ -n "$rows" ] || die "crates.tsv marks no crate as in libcodebrix_hmd's graph - run --update-tsv"
    printf '%s\n' "$rows" | while IFS="$TAB" read -r name version declared files invendor verdict ingraph; do
        case "$verdict" in accepted*) ;; *) die "$name $version: verdict '$verdict' is not accepted" ;; esac
        case "$invendor" in vendored*) ;; *) die "$name $version is in the graph but '$invendor' in vendor/ (a placeholder cannot be built)" ;; esac
        used="$(used_under "$verdict")"
        [ -n "$used" ] || die "$name $version: the verdict names no licence it is used under: '$verdict'"
        for term in $(printf '%s' "$used" | sed 's/ AND / /g'); do
            case " $CLEARED " in *" $term "*) ;; *) die "$name $version is used under '$term', which is not cleared for the shipped library ($CLEARED)" ;; esac
            case " $(printf '%s' "$declared" | tr '()/' '   ') " in *" $term "*) ;; *) die "$name $version: '$term' does not occur in its declared licence '$declared'" ;; esac
        done
        dir="$VENDOR/$name-$version"
        [ -f "$dir/Cargo.toml" ] || die "$name $version: $dir is missing from vendor/"
        printf '%s\t%s\t%s\t%s\t%s\n' "$name" "$version" "$used" "$declared" "$files"
    done
}

# ----------------------------------------------------------------------------------------------
# compose: inputs -> stdout
# ----------------------------------------------------------------------------------------------
compose() {
    local f
    for f in "$OWN_LICENSE" "$NOTICES" "$TSV" "$LIC/texts/MIT.txt" "$LIC/texts/Apache-2.0.txt" "$LIC/texts/CC0-1.0.txt"; do
        [ -f "$f" ] || die "$f is missing"
    done
    local entries count
    entries="$(graph_entries)"
    count="$(printf '%s\n' "$entries" | grep -c .)"
    grep -q '^1\. MONADO$' "$NOTICES" && grep -q '^5\. FACTS TAKEN FROM THE HARDWARE$' "$NOTICES" && \
        grep -q '^7\. LINUXVIDEO$' "$NOTICES" && grep -q '^8\. LICENCE TEXTS' "$NOTICES" && \
        grep -q '^12\. CODEBRIX-HMD-ANIMATION: CODE TAKEN FROM' "$NOTICES" && \
        grep -q '^13\. CODEBRIX-HMD-ANIMATION: THE feTURBULENCE' "$NOTICES" && \
        grep -q '^14\. CODEBRIX-HMD-GRAPHICS: THREE TONE-MAPPING CURVES$' "$NOTICES" || \
        die "THIRD-PARTY-NOTICES.txt no longer has the section headings 1. MONADO / 5. FACTS ... / 7. LINUXVIDEO / 8. LICENCE TEXTS / 12. CODEBRIX-HMD-ANIMATION / 13. CODEBRIX-HMD-ANIMATION / 14. CODEBRIX-HMD-GRAPHICS this script extracts by"

    banner
    echo "LICENSE-CodeBrixHmd.txt - the licences of everything in libcodebrix_hmd.so"
    banner
    echo
    echo "libcodebrix_hmd.so, the native library of CodeBrix.WebGpu.VR for Linux x64, is"
    echo "built from three kinds of source, whose licences follow:"
    echo
    echo "  PART 1  CodeBrix.WebGpu.VR's own code - Apache-2.0"
    echo "  PART 2  third-party code ported into the library: from reference drivers"
    echo "          (Monado; OpenHMD as a cross-check; linuxvideo) - BSL-1.0 and 0BSD;"
    echo "          into the 2D renderer from vello (Apache-2.0, with a few lines of"
    echo "          Skia's, BSD-3-Clause) and the feTurbulence reference code of SVG 1.1"
    echo "          (W3C Document License); into the 3D scene three published tone"
    echo "          curves (MIT, CC0 and Apache-2.0)"
    echo "  PART 3  the $count third-party Rust crates (crates.io) the library is built"
    echo "          from, grouped by the licence each is used under"
    echo
    echo "PART 3 lists every crate in the library's dependency graph for x86_64 Linux"
    echo "(normal dependencies; build scripts and procedural macros, which only run while"
    echo "compiling, are not part of the library). Each licence text is the one the crate"
    echo "publishes, as vendored in the CodeBrix.WebGpu.VR repository; identical texts are"
    echo "printed once, under the names of every crate that ships them."
    echo
    banner
    echo "PART 1 - CodeBrix.WebGpu.VR (Apache-2.0; the repository's LICENSE, verbatim)"
    banner
    echo
    echo "Copyright (c) 2026 Jeremy Ellis and contributors"
    echo
    cat "$OWN_LICENSE"
    echo
    banner
    echo "PART 2 - third-party code ported into the library"
    banner
    echo
    echo "Sections 1 to 4, 7 and 12 to 14 of hmd-native-tools/THIRD-PARTY-NOTICES.txt of the"
    echo "CodeBrix.WebGpu.VR repository, verbatim: for every source file that holds ported or"
    echo "adapted code, where it came from, who holds the copyright and the licence it is used"
    echo "under, with the licence texts (BSL-1.0 in section 4, 0BSD in section 7, BSD-3-Clause"
    echo "in section 12, the W3C Document License in section 13, MIT in section 14; Apache-2.0"
    echo "is PART 1). Methods implemented from published descriptions, with no code taken,"
    echo "are listed in the other sections of that file."
    echo
    awk '/^1\. MONADO$/{p=1} /^5\. FACTS TAKEN FROM THE HARDWARE$/{p=0} p' "$NOTICES" | sed -e :a -e '/^\n*$/{$d;N;ba' -e '}'
    echo
    echo
    awk '/^7\. LINUXVIDEO$/{p=1} /^8\. LICENCE TEXTS/{p=0} p' "$NOTICES" | sed -e :a -e '/^\n*$/{$d;N;ba' -e '}'
    echo
    echo
    awk '/^12\. CODEBRIX-HMD-ANIMATION: CODE TAKEN FROM/{p=1} /^1[5-9]\. /{p=0} p' "$NOTICES" | sed -e :a -e '/^\n*$/{$d;N;ba' -e '}'
    echo
    banner
    echo "PART 3 - Rust crates the library is built from"
    banner
    echo
    printf '  %-46s %-22s %s\n' "crate" "used under" "declared as"
    printf '%s\n' "$entries" | awk -F'\t' '{ printf "  %-46s %-22s %s\n", $1 " " $2, $3, $4 }'
    echo
    local spdx
    for spdx in $CLEARED; do
        compose_group "$spdx" "$entries"
    done
}

# One licence group: every crate used under $1 (alone or as a term of an AND).
compose_group() {
    local spdx="$1" entries="$2" group
    group="$(printf '%s\n' "$entries" | awk -F'\t' -v s="$spdx" '{ n = split($3, t, / AND /); for (i = 1; i <= n; i++) if (t[i] == s) { print; next } }')"
    [ -n "$group" ] || return 0
    rule
    echo "$spdx"
    rule
    echo
    # "sha256<TAB>name version (file)" for every licence and notice file of the group's crates
    local listing missing="" name version used declared files dir lf nf
    listing="$(printf '%s\n' "$group" | while IFS="$TAB" read -r name version used declared files; do
        dir="$VENDOR/$name-$version"
        if [ "$files" = "-" ] || [ "${files#- }" != "$files" ]; then continue; fi
        lf="$(find_licence_file "$dir" "$spdx")"
        [ -n "$lf" ] || die "$name $version is used under $spdx but its vendored folder has no $spdx licence file (crates.tsv lists: $files)"
        printf '%s\t%s %s (%s)\n' "$(sha256sum "$dir/$lf" | cut -d' ' -f1)" "$name" "$version" "$lf"
        for nf in $(notice_files "$dir"); do
            printf '%s\t%s %s (%s)\n' "$(sha256sum "$dir/$nf" | cut -d' ' -f1)" "$name" "$version" "$nf"
        done
    done | sort)"
    local hash one n v f
    for hash in $(printf '%s\n' "$listing" | grep . | cut -f1 | sort -u); do
        echo "--- as published by:"
        printf '%s\n' "$listing" | awk -F'\t' -v h="$hash" '$1 == h { print "      " $2 }'
        one="$(printf '%s\n' "$listing" | awk -F'\t' -v h="$hash" '$1 == h { print $2; exit }')"
        n="$(printf '%s' "$one" | cut -d' ' -f1)"; v="$(printf '%s' "$one" | cut -d' ' -f2)"
        f="$(printf '%s' "$one" | sed 's/.*(\(.*\))$/\1/')"
        echo
        cat "$VENDOR/$n-$v/$f"
        echo
    done
    # Crates that publish no licence file of their own (crates.tsv: "-"): their authors from the
    # vendored Cargo.toml, under the standard text of the licence they declare.
    missing="$(printf '%s\n' "$group" | awk -F'\t' '$5 == "-" || index($5, "- ") == 1')"
    if [ -n "$missing" ]; then
        local text
        case "$spdx" in
            MIT) text="$LIC/texts/MIT.txt" ;;
            Apache-2.0) text="$LIC/texts/Apache-2.0.txt" ;;
            CC0-1.0) text="$LIC/texts/CC0-1.0.txt" ;;
            *) die "no standard $spdx text in licenses/texts/ for: $(printf '%s\n' "$missing" | cut -f1,2 | tr '\t\n' '  ')" ;;
        esac
        echo "--- crates that publish NO licence file of their own; their Cargo.toml declares"
        echo "    a licence offering $spdx, so the standard $spdx text follows (from"
        echo "    licenses/texts/ of the CodeBrix.WebGpu.VR repository, not from the crate):"
        printf '%s\n' "$missing" | while IFS="$TAB" read -r name version used declared files; do
            local a
            a="$(authors_of "$VENDOR/$name-$version")"
            [ -n "$a" ] || a="the $name authors (its Cargo.toml names none)"
            echo "      $name $version (declared: $declared) - Copyright (c) $a"
        done
        echo
        cat "$text"
        echo
    fi
}

# ----------------------------------------------------------------------------------------------
# check: the composed file is current and crates.tsv's graph column is the real graph
# ----------------------------------------------------------------------------------------------
check_graph() {
    local graph tsvg declared_tsv
    graph="$(cargo_graph)"
    tsvg="$(tsv_graph_rows | awk -F'\t' '{ print $1 " " $2 "\t" $3 }' | sort -u)"
    if [ "$(printf '%s\n' "$graph" | cut -f1)" != "$(printf '%s\n' "$tsvg" | cut -f1)" ]; then
        echo "ERROR: crates.tsv's 'in libcodebrix_hmd' column differs from the crate graph cargo reports - run --update-tsv:" >&2
        diff <(printf '%s\n' "$tsvg" | cut -f1) <(printf '%s\n' "$graph" | cut -f1) | sed 's/^/  /' >&2 || true
        exit 1
    fi
    # the declared expressions must agree too ("/" is the old spelling of " OR ")
    if [ "$(printf '%s\n' "$graph" | sed 's#/# OR #g')" != "$(printf '%s\n' "$tsvg" | sed 's#/# OR #g')" ]; then
        echo "ERROR: a declared licence in crates.tsv differs from the crate's manifest:" >&2
        diff <(printf '%s\n' "$tsvg" | sed 's#/# OR #g') <(printf '%s\n' "$graph" | sed 's#/# OR #g') | sed 's/^/  /' >&2 || true
        exit 1
    fi
}

check() {
    [ -f "$TARGET_FILE" ] || die "$TARGET_FILE does not exist - run --write"
    check_graph
    local tmp
    tmp="$(mktemp)"
    compose > "$tmp" || { rm -f "$tmp"; die "the composition failed"; }
    cmp -s "$TARGET_FILE" "$tmp" || { rm -f "$tmp"; die "$TARGET_FILE is stale - run licenses/compose-license-codebrixhmd.sh --write"; }
    rm -f "$tmp"
    echo "licenses/LICENSE-CodeBrixHmd.txt is current ($(tsv_graph_rows | grep -c .) crates in libcodebrix_hmd's graph, sha256 $(sha256sum "$TARGET_FILE" | cut -d' ' -f1))"
}

# ----------------------------------------------------------------------------------------------
# update-tsv: rewrite the last column of crates.tsv from the graph
# ----------------------------------------------------------------------------------------------
update_tsv() {
    local graph missing
    graph="$(cargo_graph | cut -f1)"
    missing="$(comm -23 <(printf '%s\n' "$graph") <(tsv_rows | awk -F'\t' '{print $1 " " $2}' | sort -u))"
    [ -z "$missing" ] || die "crates of the graph have no row in crates.tsv (add them first): $(printf '%s ' $missing)"
    awk -F'\t' -v OFS='\t' -v g="$(printf '%s\n' "$graph" | tr '\n' '|')" '
        BEGIN { n = split(g, a, "|"); for (i = 1; i <= n; i++) if (a[i] != "") in_graph[a[i]] = 1 }
        /^#/ { print; next }
        NF == 0 { print; next }
        { $7 = (($1 " " $2) in in_graph) ? "yes" : "no"; print }' "$TSV" > "$TSV.new"
    mv -f "$TSV.new" "$TSV"
    echo "updated $TSV ($(printf '%s\n' "$graph" | grep -c .) crates in libcodebrix_hmd's graph)"
}

case "${1:-}" in
    "")           compose ;;
    --write)      compose > "$TARGET_FILE.new"; mv -f "$TARGET_FILE.new" "$TARGET_FILE"; echo "wrote $TARGET_FILE ($(wc -c < "$TARGET_FILE" | tr -d ' ') bytes)" ;;
    --check)      check ;;
    --update-tsv) update_tsv; compose > "$TARGET_FILE.new"; mv -f "$TARGET_FILE.new" "$TARGET_FILE"; echo "wrote $TARGET_FILE ($(wc -c < "$TARGET_FILE" | tr -d ' ') bytes)"; check ;;
    *) echo "usage: $0 [--write|--check|--update-tsv]" >&2; exit 2 ;;
esac
