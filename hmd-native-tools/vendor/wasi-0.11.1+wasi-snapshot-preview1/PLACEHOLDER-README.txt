PLACEHOLDER - not the real crate.

wasi 0.11.1+wasi-snapshot-preview1 is named in Cargo.lock only because a crate used on Linux x86-64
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
