//! Build-time facts for `cbhmd_build_info()` and the link settings of the shipped
//! library. Reads only what cargo provides, the environment and the workspace's Cargo.lock: no
//! network, no other file.
//!
//! * `CODEBRIX_HMD_BUILD_STAMP`: set by `linux/container-build.sh` to the content hash of the
//!   source it compiles (`source <16 hex digits>`, the same hash BUILD-INFO.txt records), so a
//!   shipped library names the exact source it came from and two builds of the same source are
//!   byte-identical. A build without it (a development build) is stamped `unstamped`.
//! * the wgpu version: from Cargo.lock (the version every build of this workspace links).
//! * the target triple and the cargo profile.

use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=CODEBRIX_HMD_BUILD_STAMP");

    let stamp = env::var("CODEBRIX_HMD_BUILD_STAMP").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let stamp = stamp.unwrap_or_else(|| "unstamped".to_string());
    assert!(
        stamp.bytes().all(|b| b.is_ascii_graphic() || b == b' ') && !stamp.contains(';'),
        "CODEBRIX_HMD_BUILD_STAMP must be printable ASCII without ';'"
    );
    println!("cargo:rustc-env=CODEBRIX_HMD_BUILD_STAMP={stamp}");

    // The wgpu version, from the workspace's lock (two folders up from this crate).
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let lock_path = manifest_dir.join("../../Cargo.lock");
    println!("cargo:rerun-if-changed=../../Cargo.lock");
    let lock = fs::read_to_string(&lock_path).expect("the workspace's Cargo.lock is missing");
    let mut wgpu_version = None;
    let mut lines = lock.lines();
    while let Some(line) = lines.next() {
        if line.trim() == "name = \"wgpu\"" {
            wgpu_version = lines
                .next()
                .and_then(|v| v.trim().strip_prefix("version = \""))
                .map(|v| v.trim_end_matches('"').to_string());
            break;
        }
    }
    let wgpu_version = wgpu_version.expect("wgpu is not in Cargo.lock");
    println!("cargo:rustc-env=CODEBRIX_HMD_WGPU_VERSION={wgpu_version}");

    println!("cargo:rustc-env=CODEBRIX_HMD_TARGET={}", env::var("TARGET").unwrap());
    println!("cargo:rustc-env=CODEBRIX_HMD_PROFILE={}", env::var("PROFILE").unwrap());

    // Link settings of the cdylib only (never the tests, the link probe or build scripts):
    // an unversioned SONAME equal to the file name (what .NET's library probing loads), a SHA-1
    // GNU build-id (the stripped file and its unstripped twin share it), a non-executable stack,
    // and zlib-compressed debug sections (the unstripped twin keeps full debug information at a
    // fraction of the size; the shipped file is stripped anyway).
    if env::var("CARGO_CFG_TARGET_OS").unwrap() == "linux" {
        println!("cargo:rustc-cdylib-link-arg=-Wl,-soname,libcodebrix_hmd.so");
        println!("cargo:rustc-cdylib-link-arg=-Wl,--build-id=sha1");
        println!("cargo:rustc-cdylib-link-arg=-Wl,-z,noexecstack");
        println!("cargo:rustc-cdylib-link-arg=-Wl,--compress-debug-sections=zlib");
    }
}
