#!/usr/bin/env bash
# Regenerates vendor/ from Cargo.lock (README.txt, VENDORED CRATES, says when and how).
#
#   ./revendor.sh             crates come from crates.io (network)
#   ./revendor.sh --offline   crates come only from this user's cargo cache (~/.cargo)
#   ./revendor.sh --from DIR [--from DIR ...]
#                             crates come only from folders of vendored crates: the current
#                             vendor/ and each DIR (another workspace's `cargo vendor
#                             --versioned-dirs` folder, for example); no network and no
#                             cargo cache. A crate missing from all of them is an error. A
#                             real crate in any of them wins over a placeholder of vendor/.
#
# Works in a scratch copy of the workspace in the system's temporary folder, OUTSIDE this
# tree (cargo looks for .cargo/config.toml in every parent folder, and this tree's one
# would make it read vendor/ itself): `cargo vendor --locked --versioned-dirs`
# writes every crate Cargo.lock names; the crates that a Linux x86-64 build compiles
# (normal, build and dev dependencies of every workspace member) are kept as published;
# every other one becomes a placeholder: its published Cargo.toml unchanged, an empty
# library source, PLACEHOLDER-README.txt, and a .cargo-checksum.json whose "package" is
# the real crate's checksum (what Cargo.lock records) and whose "files" lists exactly the
# placeholder's files.
#
# The result goes to vendor.new/; the script then moves vendor/ to vendor.old/ and
# vendor.new/ to vendor/, and prints the crates added and removed. It deletes nothing:
# remove vendor.old/ and the scratch folder (its path is printed) yourself once the
# offline build and tests pass. Cargo.lock is not changed (--locked).

set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
cd "$here"
offline=()
from=()
while [[ $# -gt 0 ]]; do
    case "$1" in
        --offline) offline=(--offline); shift ;;
        --from) from+=("$(cd "$2" && pwd)"); shift 2 ;;
        *) echo "usage: ./revendor.sh [--offline] [--from DIR ...]" >&2; exit 2 ;;
    esac
done
if [[ -e vendor.new || -e vendor.old ]]; then
    echo "vendor.new/ or vendor.old/ exists: remove it first" >&2
    exit 1
fi

scratch=$(mktemp -d -t codebrix-hmd-revendor.XXXXXX)
mkdir "$scratch/ws"
cp Cargo.toml Cargo.lock "$scratch/ws/"
cp -r crates tools "$scratch/ws/"
respect=()
if [[ ${#from[@]} -gt 0 ]]; then
    # One directory source made of links to every crate folder of vendor/ and of each DIR
    # (the first folder of a name wins), standing in for crates.io; `cargo vendor` copies from
    # it when told to respect the source configuration. Placeholders of vendor/ are copied as
    # placeholders and made again below exactly as they were.
    mkdir "$scratch/union" "$scratch/ws/.cargo"
    # Real crates first (vendor/, then each DIR), placeholders only for names no folder holds
    # for real: a crate that was a placeholder and is now compiled on Linux x86-64 (a new
    # dependency started using it) is taken from a DIR that has the real one.
    for source in "$here/vendor" "${from[@]}"; do
        for crate in "$source"/*/; do
            name=$(basename "$crate")
            [[ -e "$crate/PLACEHOLDER-README.txt" ]] && continue
            [[ -e "$scratch/union/$name" ]] || ln -s "${crate%/}" "$scratch/union/$name"
        done
    done
    for source in "$here/vendor" "${from[@]}"; do
        for crate in "$source"/*/; do
            name=$(basename "$crate")
            [[ -e "$scratch/union/$name" ]] || ln -s "${crate%/}" "$scratch/union/$name"
        done
    done
    printf '[source.crates-io]\nreplace-with = "union"\n[source.union]\ndirectory = "%s"\n' "$scratch/union" > "$scratch/ws/.cargo/config.toml"
    offline=(--offline)
    respect=(--respect-source-config)
fi

(
    cd "$scratch/ws"
    cargo vendor "${offline[@]}" "${respect[@]}" --locked --versioned-dirs "$scratch/all" > /dev/null
    cargo tree "${offline[@]}" --locked --workspace --target x86_64-unknown-linux-gnu \
        -e normal,build,dev --prefix none -f '{p}' \
        | sed -e 's/ (.*//' | grep -v -E '^codebrix-hmd(-| )' | sed -e 's/ v/-/' | sort -u > "$scratch/linux.txt"
)

mkdir vendor.new
cp -p vendor/.gitignore vendor.new/.gitignore

placeholder_readme() {
    cat <<EOF
PLACEHOLDER - not the real crate.

$1 $2 is named in Cargo.lock only because a crate used on Linux x86-64
depends on it for ANOTHER platform (Windows, macOS, WebAssembly, ...), or through a
feature that is not enabled. Cargo resolves the lock file for every platform, so a
package of this name and version must exist in the vendored set, but it is never
compiled for Linux x86-64.

This folder holds the crate's published Cargo.toml unchanged (so that the dependency
graph Cargo resolves is the real one) and no source code. The "package" checksum in
.cargo-checksum.json is the checksum of the real published crate, as recorded in
Cargo.lock; the "files" list covers exactly the files in this folder.

The real crate must be vendored in place of this placeholder before building for a
platform that compiles it (see ../../README.txt, VENDORED CRATES).
EOF
}

for src in "$scratch"/all/*/; do
    dir=$(basename "$src")
    if grep -qx -- "$dir" "$scratch/linux.txt"; then
        if [[ -e "$scratch/union/$dir" ]]; then
            # From a folder of vendored crates: the folder itself, byte for byte (cargo vendor
            # leaves out the files whose names start with a dot, such as .cargo_vcs_info.json,
            # when it copies from a directory source).
            cp -a "$scratch/union/$dir/." "vendor.new/$dir"
        else
            cp -a "$src" "vendor.new/$dir"
        fi
        continue
    fi
    dst="vendor.new/$dir"
    mkdir "$dst"
    cp -p "$src/Cargo.toml" "$dst/Cargo.toml"
    name=$(sed -n '/^\[package\]/,/^\[/s/^name = "\(.*\)"$/\1/p' "$dst/Cargo.toml" | head -n 1)
    version=$(sed -n '/^\[package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' "$dst/Cargo.toml" | head -n 1)
    lib=$(sed -n '/^\[lib\]/,/^\[/s/^path = "\(.*\)"$/\1/p' "$dst/Cargo.toml" | head -n 1)
    lib=${lib:-src/lib.rs}
    placeholder_readme "$name" "$version" > "$dst/PLACEHOLDER-README.txt"
    mkdir -p "$(dirname "$dst/$lib")"
    : > "$dst/$lib"
    package=$(grep -o '"package":"[0-9a-f]*"' "$src/.cargo-checksum.json")
    files=""
    for f in Cargo.toml PLACEHOLDER-README.txt "$lib"; do
        sum=$(sha256sum "$dst/$f" | cut -d' ' -f1)
        files="$files${files:+,}\"$f\":\"$sum\""
    done
    printf '{"files":{%s},%s}' "$files" "$package" > "$dst/.cargo-checksum.json"
done

mv vendor vendor.old
mv vendor.new vendor

echo "vendor/ regenerated: $(grep -c . "$scratch/linux.txt") crates built on Linux x86-64, $(ls -d vendor/*/ | wc -l) folders in all."
echo "Added (now in vendor/, not in vendor.old/):"
comm -13 <(ls vendor.old) <(ls vendor) | sed 's/^/  /'
echo "Removed (in vendor.old/, no longer in vendor/):"
comm -23 <(ls vendor.old) <(ls vendor) | sed 's/^/  /'
echo "Next: the offline proof (README.txt, BUILDING AND TESTING OFFLINE), then"
echo "licenses/crates.tsv and THIRD-PARTY-NOTICES.txt section 6 for every crate added"
echo "or removed; then remove vendor.old/ and $scratch."
