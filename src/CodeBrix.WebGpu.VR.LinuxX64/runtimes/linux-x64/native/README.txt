runtimes/linux-x64/native/ - the shipped native library for Linux x64
=====================================================================

This folder holds the two files the CodeBrix.WebGpu.VR.LinuxX64 package
ships, packed into the standard NuGet runtimes/linux-x64/native/ folder:

  libcodebrix_hmd.so
      The native library an application needs to run VR on Linux x64: it
      talks to the headset, its cameras and its controllers, tracks them,
      and does all rendering through WebGPU. Only what an application needs
      is in it; the maintainer tools are never shipped.
      Its C interface is hmd-native-tools/crates/codebrix-hmd/include/
      codebrix_hmd.h (its ABI version is in the header and in
      hmd-native-tools/linux/pins.env; the exact exports are
      hmd-native-tools/specs/expected-exports.txt); CodeBrix.WebGpu.VR.Core
      calls it. Applications never call it directly.

  LICENSE-CodeBrixHmd.txt
      The composed licence text for that library: its own licence, the
      notices of the third-party code ported into it, and the licence of every
      third-party crate it is built from.

Both are produced by hmd-native-tools/linux/build.sh, a build inside a
manylinux_2_28 container with the network off (every crate is vendored in
hmd-native-tools/vendor/, nothing is fetched from crates.io), checked by its
gate, and then adopted into this folder and committed. They are never built
on a development machine directly. hmd-native-tools/BUILD-PROVENANCE.txt
records how the files here were built.

The project file includes each of the two files only when it is present, so
the project builds and packs cleanly without them. This README.txt is never
packed and never copied to an application's output.

Every file in this folder is kept byte for byte (-text in the repository's
.gitattributes).
