================================================================================
EXTRAS-README: CodeBrix.WebGpu.VR
Samples, tools and other content in this repository that is not part of a NuGet
package
================================================================================

Three projects are packable - src/CodeBrix.WebGpu.VR.Core,
src/CodeBrix.WebGpu.VR.LinuxX64 and src/CodeBrix.WebGpu.VR.SamsungOdyssey -
and everything listed below exists to build, test or demonstrate them. None of
it is included in any CodeBrix.WebGpu.VR.*.ApacheLicenseForever package.

For runnable, compilable usage of the libraries, read the test projects and the
samples: the "WORKING EXAMPLES ON GITHUB" section of AGENT-README.txt maps each
feature area to the tests that exercise it.


TEST PROJECTS
=============
    tests/CodeBrix.WebGpu.VR.Core.Tests/
    tests/CodeBrix.WebGpu.VR.Animation.Tests/
    tests/CodeBrix.WebGpu.VR.SamsungOdyssey.Tests/
    tests/assets/

xUnit v3 with SilverAssertions; run them as described in MAINTAINER-README.txt
(TESTING). All three are in the root solution's Tests folder. None needs the
headset: sessions are headless (scripted head and controllers, simulated time),
with no GPU or, for the rendering tests, an offscreen GPU (they skip without
one). Core.Tests covers sessions, input, panels, the menu, the activation flow,
locomotion, the loading display, the 3D scene and its effects, fonts and text;
Animation.Tests covers the 2D drawing contract, the CBDS description format and
drawings on panels, stereo panels included; SamsungOdyssey.Tests covers the
profile and the udev files. tests/assets/ holds the fonts, documents and
fixtures they read (its README.txt says where each came from).


THE NATIVE WORKSPACE AND THE MAINTAINER TOOLS
=============================================
    hmd-native-tools/

The Rust workspace the native library of CodeBrix.WebGpu.VR.LinuxX64 is built
from, with its vendored third-party crates, the Linux x64 container build, the
specifications (the C interface's exports, the headset profile schema, the
CBDS description format, the drawing services' records) and the maintainer
tools used to bring up, test and diagnose the headset, its cameras and its
controllers (hmd-tool, hmd-demo, hmd-display-test). Only the native library an
application needs is ever shipped; the tools are never packed. See
hmd-native-tools/README.txt and MAINTAINER-README.txt (THE NATIVE LIBRARY).


SAMPLES
=======
Each sample has its own solution and is not part of the root solution.

    samples/ForestGame/      ForestGame.slnx
A complete VR game in a forest, built on the three packages - its rules, its sound (CodeBrix.Audio, spatialised
in the sample, played on the headset's own audio device), the world built from
glTF models, the loading display, the library's menu and activation flow,
thumbstick locomotion. Tests for the rules, the sound and the application, a
console program that renders a scripted session's sound to a WAV file, and the
game's assets with their licences (assets/ASSETS.txt,
assets/THIRD-PARTY-NOTICES.txt). README.md there says how to run it.

    samples/StereoPanels/    StereoPanels.slnx
A small program showing a mono panel beside stereo panels of the three forms
(two pictures, two drawings, one drawing with depth), for judging depth on the
headset; the thumbstick changes the eye separation. README.md there.

Both reference the packages' projects by ProjectReference while the packages
are unpublished (each project file says how to switch to PackageReferences).
