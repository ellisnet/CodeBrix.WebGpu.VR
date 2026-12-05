================================================================================
MAINTAINER-README: CodeBrix.WebGpu.VR
Notes for people and agents MAINTAINING this repository - not for package
consumers
================================================================================

  +--------------------------------------------------------------------------+
  |  NONE OF THE THREE PACKAGES IS READY TO PUBLISH YET. DO NOT PUBLISH ANY  |
  |  OF THEM TO NUGET.ORG UNTIL THE POINTS BELOW ARE RESOLVED. (This is      |
  |  about the NuGet packages only: the repository itself - source, native   |
  |  library, documents, samples - may be committed and pushed as it is.)    |
  |                                                                          |
  |  WHAT STILL BLOCKS PUBLISHING THE PACKAGES:                              |
  |  * Core PINS TWO LOCAL-FEED PACKAGES: CodeBrix.Graphics3D.Gltf2 AND      |
  |    CodeBrix.Imaging 1.0.337.663 EXIST ONLY IN THE LOCAL FEED (see LOCAL  |
  |    FEED below). They must be published first, and Core's references      |
  |    pointed at the published versions.                                    |
  |  * THE PACKAGES REFERENCE EACH OTHER BY ProjectReference, SO A PACKED    |
  |    LinuxX64 OR SamsungOdyssey PACKAGE DEPENDS ON A Core VERSION THAT WAS |
  |    NEVER PUBLISHED (see PACKAGE-TO-PACKAGE REFERENCES): publish Core     |
  |    first, then switch the two to a PackageReference on it.               |
  |  * KNOWN LIMITS (below) are listed with their reasons; none blocks an    |
  |    application or publishing.                                            |
  |                                                                          |
  |  NOT BLOCKING ANY MORE: the on-headset checks were made (the game, the   |
  |  loading display, the stereo panels, controllers with and without        |
  |  alignment, the LED rings released at exit, flying).                     |
  |                                                                          |
  |  The projects are packable (the family audit requires it) and every      |
  |  build writes .nupkg files into bin/; that is not a licence to publish   |
  |  them. Publishing order: Gltf2 and Imaging -> Core (its references       |
  |  pointed at them) -> LinuxX64 and SamsungOdyssey (switched to a          |
  |  PackageReference on the published Core); then remove the local feed     |
  |  (LOCAL FEED below). Remove this notice when the points above are        |
  |  resolved.                                                               |
  +--------------------------------------------------------------------------+

If you are CONSUMING the NuGet packages, stop reading and open AGENT-README.txt
instead. Everything below is about the repository itself: how it is laid out,
how it builds, how the native library is built, how it is tested and packaged,
and the conventions the source follows.


LOCAL FEED: WHAT CANNOT BE PUBLISHED UNTIL WHAT IS PUBLISHED
============================================================
  +--------------------------------------------------------------------------+
  |  CodeBrix.WebGpu.VR.Core references two CodeBrix packages that were      |
  |  BUILT FROM THE LOCAL REPOSITORIES, because those repositories hold work |
  |  newer than the newest version on nuget.org:                             |
  |                                                                          |
  |    CodeBrix.Graphics3D.Gltf2.MitLicenseForever  1.0.337.663  (newer than |
  |      the newest on nuget.org, 1.0.290.996)                               |
  |    CodeBrix.Imaging.ApacheLicenseForever        1.0.337.663  (newer than |
  |      the newest on nuget.org, 1.0.320.279)                               |
  |                                                                          |
  |  Both live ONLY in a local feed folder on the development machine,      |
  |  %HOME%/ClaudeHome/local-feed-codebrix-webgpu-vr (NuGet expands %HOME%), |
  |  which the three nuget.config files (the repository root and both        |
  |  samples) add beside nuget.org. A machine without that folder cannot     |
  |  restore Core until the two packages are on nuget.org.                   |
  |                                                                          |
  |  CodeBrix.WebGpu.VR.Core CANNOT BE PUBLISHED until CodeBrix.Graphics3D.  |
  |  Gltf2 and CodeBrix.Imaging are published (at these versions or newer)   |
  |  and Core's PackageReferences point at the published versions. (The game |
  |  sample additionally pins CodeBrix.Audio.MitLicenseForever 1.0.337.550,  |
  |  with CodeBrix.Audio.Core 1.0.337.550, from the same feed: newer than    |
  |  the newest on nuget.org, 1.0.312.48.)                                   |
  |                                                                          |
  |  THE LOCAL FEED IS TEMPORARY. When every pin above is on nuget.org:      |
  |    1. point the PackageReferences at the published versions (Core's      |
  |       csproj; samples/ForestGame/src/ForestGame.Sound for Audio);        |
  |    2. delete the line <add key="local-feed-codebrix-webgpu-vr" ... />    |
  |       from nuget.config, samples/ForestGame/nuget.config and             |
  |       samples/StereoPanels/nuget.config (nuget.org stays);               |
  |    3. restore and build once on a machine without the folder.            |
  +--------------------------------------------------------------------------+

How the local packages were made (from each repository's root):

    dotnet build src/<Project>/<Project>.csproj -c Release \
        -p:PackageOutputPath=$HOME/ClaudeHome/local-feed-codebrix-webgpu-vr

Building is those repositories' documented way of packaging: it produces the
package from the same evaluation as the DLL (one version for both).


PURPOSE AND SCOPE
=================
This repository produces three NuGet packages from one solution
(CodeBrix.WebGpu.VR.slnx), all Apache-2.0:

    PackageId:  CodeBrix.WebGpu.VR.Core.ApacheLicenseForever
    Assembly:   CodeBrix.WebGpu.VR.Core (root namespace CodeBrix.WebGpu.VR)
    Project:    src/CodeBrix.WebGpu.VR.Core/CodeBrix.WebGpu.VR.Core.csproj
    Content:    managed C# only - the types an application programs against

    PackageId:  CodeBrix.WebGpu.VR.LinuxX64.ApacheLicenseForever
    Assembly:   CodeBrix.WebGpu.VR.LinuxX64 (root namespace the same)
    Project:    src/CodeBrix.WebGpu.VR.LinuxX64/CodeBrix.WebGpu.VR.LinuxX64.csproj
    Content:    the native library for Linux x64 and its licence text, ONLY
                what an application needs; depends on Core

    PackageId:  CodeBrix.WebGpu.VR.SamsungOdyssey.ApacheLicenseForever
    Assembly:   CodeBrix.WebGpu.VR.SamsungOdyssey (root namespace the same)
    Project:    src/CodeBrix.WebGpu.VR.SamsungOdyssey/
                CodeBrix.WebGpu.VR.SamsungOdyssey.csproj
    Content:    the headset profile and the udev rules for the Samsung HMD
                Odyssey (2017) and its two controllers; no native code;
                depends on Core

    License:    Apache-2.0 (repository LICENSE); the native library:
                LICENSE-CodeBrixHmd.txt beside it
    Consumer documentation: AGENT-README.txt (repo root; one guide for all
                three packages, packed into each) and README.md (the package
                readme of all three)

The design boundary is "C# describes, the native library renders": the
application loads assets and the headset profile, runs its logic and plays
sound in C#; the native library (Rust) talks to the headset, cameras and
controllers, tracks, and renders through WebGPU. C# never knows about WebGPU
and is never on the frame path. Another platform = another platform package;
another headset = native support plus another profile package.

There is NO package dependency on anything produced by the CodeBrix.WebGpu
repository or on CodeBrix.Imaging.Drawing; code needed from them is copied and
re-namespaced, keeping the shape of each contract so application code moves
over with namespace changes only.


REPOSITORY LAYOUT
=================
    CodeBrix.WebGpu.VR.slnx          the root solution. Solution Items = the
                                     canonical ten files (.gitignore,
                                     AGENT-README.txt, EXTRAS-README.txt,
                                     global.json, icon-codebrix-128.png,
                                     LICENSE, MAINTAINER-README.txt,
                                     README-INDEX.txt, README.md,
                                     THIRD-PARTY-NOTICES.txt); a Tests folder
                                     holding the test projects; the three
                                     library projects. No sample projects:
                                     samples have their own solutions.

    global.json                      selects the Microsoft.Testing.Platform
                                     test runner, and pins the .NET SDK
                                     feature band this repository is built
                                     with (rollForward latestFeature, no
                                     prereleases). Keep it as it is.

    .gitattributes                   LF everywhere; images, fonts, audio,
                                     archives, packages and native binaries
                                     declared binary; -text (byte for byte) on
                                     the shipped native folder of the LinuxX64
                                     project, on hmd-native-tools/vendor/ and
                                     on samples/ForestGame/assets/. Order
                                     matters - the last matching line wins.

    src/CodeBrix.WebGpu.VR.Core/
      Session/                       VrSession, its options, settings,
                                     statistics, VrNative
      Input/                         FrameInput, HandInput, Pose, VrEvent
      Panels/  Menus/  Space/        panels; the menu and the activation
                                     flow's switches; play space, locomotion,
                                     walk area
      Headless/                      ScriptedFrame, ScriptedHand
      Errors/                        VrException, VrStatus
      Interop/                       the C interface (LibraryImport, structs,
                                     the safe session handle, library loading)
      Profiles/                      HeadsetProfile, ProfileValidation
      Graphics/                      namespace CodeBrix.WebGpu.VR.Graphics:
                                     the 3D contract (models, instances,
                                     animation, meshes, lighting, effects,
                                     text) mirroring CodeBrix.WebGpu.Graphics
      Animation/                     namespace CodeBrix.WebGpu.VR.Animation:
                                     the 2D contract mirroring
                                     CodeBrix.Imaging.Drawing; Cbds/ (the
                                     description writer), Native/Linked/ (the
                                     panels' Attach and the native services)
    src/CodeBrix.WebGpu.VR.LinuxX64/
      LinuxX64Runtime.cs
      runtimes/linux-x64/native/     the shipped native library and its
                                     licence text (adopted from the container
                                     build, committed); README.txt explains
    src/CodeBrix.WebGpu.VR.SamsungOdyssey/
      Profiles/                      samsung-hmd-odyssey.profile.json
      udev/                          70-odyssey-hmd.rules,
                                     install-udev-rules.sh
      Internal/                      reading the embedded files

    tests/CodeBrix.WebGpu.VR.Core.Tests/
    tests/CodeBrix.WebGpu.VR.Animation.Tests/
    tests/CodeBrix.WebGpu.VR.SamsungOdyssey.Tests/
    tests/assets/                    fonts, documents and CBDS fixtures the
                                     tests read (README.txt there; never
                                     packed)

    hmd-native-tools/                the Rust workspace (see THE NATIVE
                                     LIBRARY): crates/ (the library crates,
                                     codebrix-hmd-*), tools/ (the maintainer
                                     tools), vendor/ (every third-party
                                     crate), linux/ (the container build)

    samples/ForestGame/              the sample game (its rules, its sound on
                                     CodeBrix.Audio, the application), with
                                     its own
                                     ForestGame.slnx, its tests and its assets
                                     (assets/ASSETS.txt, THIRD-PARTY-NOTICES)

    samples/StereoPanels/            a small program showing a mono panel
                                     beside stereo panels of the three
                                     forms, for judging depth on the
                                     headset (its own StereoPanels.slnx)

Source folders map to namespaces where a separate namespace helps (Profiles/
-> CodeBrix.WebGpu.VR.Profiles, Interop/ -> CodeBrix.WebGpu.VR.Interop,
Internal/ -> CodeBrix.WebGpu.VR.SamsungOdyssey.Internal); the session API's
folders (Session/, Input/, Panels/, Menus/, Space/, Headless/, Errors/) all
share CodeBrix.WebGpu.VR, so an application
needs one using.

Ignored output that must never be committed (.gitignore, repository block):
hmd-native-tools/target/, hmd-native-tools/build-scratch/,
hmd-native-tools/output/, hmd-native-tools/unstripped/ (the unstripped twin
of the shipped library that linux/build.sh keeps for crash triage: large,
and different on every rebuild, so it stays on the build machine), captures/
(session recordings and camera captures) and TestResults/. Tools write their
logs and recordings to a per-user folder outside the repository by default.


BUILDING
========
    dotnet restore CodeBrix.WebGpu.VR.slnx
    dotnet build   CodeBrix.WebGpu.VR.slnx --configuration Release

Expect 0 warnings and 0 errors. Target framework: net10.0 only.
GenerateDocumentationFile is ON in every library project, so every public
member carries an XML doc comment; fix CS1591 at the source, never with
<NoWarn>.

The managed build never builds the native library. When
runtimes/linux-x64/native/libcodebrix_hmd.so is absent, the LinuxX64 project
builds and packs without it (it logs a plain message, never a warning).


THE NATIVE LIBRARY
==================
hmd-native-tools/ is the Rust workspace that the native library is built
from (the family pattern is <native>-native-tools). Rules that stand:

  * The Linux x64 native library is built ONLY inside a manylinux_2_28
    container (podman, this repository's own image, the network switched off)
    by hmd-native-tools/linux/build.sh, so it runs on old and new
    distributions alike. It is NEVER built on the development machine for
    shipping. The result is adopted into
    src/CodeBrix.WebGpu.VR.LinuxX64/runtimes/linux-x64/native/ together with
    the composed licence text LICENSE-CodeBrixHmd.txt, and committed there.
  * EVERY third-party Rust crate is vendored into hmd-native-tools/vendor/.
    Nothing is fetched from crates.io - not by the container build and not
    by a maintainer's build. Vendored crates are kept byte for byte (-text in
    .gitattributes; cargo checks them against their checksums).
  * wgpu is FIXED AT 29.0.3, the wgpu version under the CodeBrix.WebGpu
    repository's native library. Every capability of that wgpu version may
    be used; a feature it cannot provide is dropped (with the reason
    recorded), not worked around with another wgpu version.
  * The Rust toolchain is pinned by the container image (the code is edition
    2024); change it only together with the image.
  * How the library is built, gated (exports, glibc floor, dependencies),
    reproduced and licensed, and how to rebuild the image deliberately:
    hmd-native-tools/README.txt, THE SHIPPED LIBRARY; every pin is in
    hmd-native-tools/linux/pins.env and every adopted build is recorded in
    hmd-native-tools/BUILD-PROVENANCE.txt.
  * The C interface is hmd-native-tools/crates/codebrix-hmd/include/
    codebrix_hmd.h (ABI 1.8); hmd-native-tools/specs/expected-exports.txt
    lists exactly what the library exports (the gate fails on any
    difference). A function added to the header goes into that list, into
    linux/smoke-test.c's list, into Core's Interop/NativeMethods*.cs and its
    structs into Interop/NativeStructs*.cs - with their sizes and offsets in
    three places that must agree: the Rust layout tests (crates/codebrix-hmd/
    src/types.rs and types_scene.rs), the header's _Static_asserts (compiled
    by the gate) and Core's Native*StructLayoutTests. The session functions
    are in crates/codebrix-hmd/src/lib.rs, the scene and text functions in
    src/scene_api.rs, the effects' (lights, shadows, environments, bloom,
    glows, particles, animated textures, water, sprites, ray casts) in
    src/effects_api.rs with their structs in src/types_effects.rs, the 2D
    drawings' in src/drawing_api.rs with src/types_drawing.rs (managed side:
    src/CodeBrix.WebGpu.VR.Core/Animation/Native/Linked/), the loading
    display's, the library's own font's and a font's axes (ABI 1.4) in
    src/loading_api.rs with their structs; THE PLAY SPACE'S ALTITUDE (ABI 1.8:
    #25a cbhmd_playspace_altitude_set in src/lib.rs, CbhmdFrame.altitude;
    behind it codebrix-hmd-runtime's PlaySpace::altitude - a term apart from
    the offset, so walking, recentring, placing the head and setting the play
    space never touch it - Panels::set_floor for panels following the gaze, and
    the menu moving with it; tests in codebrix-hmd src/tests.rs, the runtime's
    playspace.rs, app.rs, panels.rs and menu.rs, and Core.Tests/Space/
    AltitudeTests.cs; the forest game flies with it); ENDING WITHOUT FREEING (ABI 1.7:
    #8a cbhmd_session_end in src/lib.rs, so the events queued while a
    session closes down - the controllers' LED-release lines - stay readable;
    Core's VrSession.Close() ends, keeps them in ClosingEvents, then frees);
    CONTROLLER USE (ABI 1.6:
    CbhmdSessionOptions.controller_use; runtime ControllerUse, the
    rule that alignment always comes with the ghosts, enforced in
    crates/codebrix-hmd-runtime/src/activation/ and live.rs, tests in
    activation/tests.rs and Core.Tests/Session/ControllerUseTests.cs);
    STEREO PANELS (ABI 1.5, 1.6 adds #103b cbhmd_panel_stereo_state and the
    largest-disparity setting): #99a
    cbhmd_panel_pixels_stereo_set in src/lib.rs, the stereo fields of
    CbhmdDrawingAttach (src/types_drawing.rs), the interface font in
    CbhmdSessionOptions; behind them the runtime's panel renderer
    (crates/codebrix-hmd-runtime/src/panels.rs: two-layer pictures, a
    multiview pipeline set of their own) and the session's drawings
    (crates/codebrix-hmd-session/src/drawings.rs: pairs, per-eye shifts, the
    comfort limit; the 2D crate's SessionRenderOptions::eye_shift); tests in
    crates/codebrix-hmd-session/tests/stereo_panels.rs (captures with
    CODEBRIX_HMD_CAPTURES, costs with CODEBRIX_HMD_STEREO_COSTS) and
    tests/CodeBrix.WebGpu.VR.Animation.Tests/NativeLinked/StereoPanelTests.cs;
    the sample samples/StereoPanels. Raise the ABI minor for an addition, the
    major for a change (pins.env ABI_VERSION and Core's NativeLibraryLoader
    with it).
  * Behind the C interface: crates/codebrix-hmd-session (commands, batches,
    published frames, events, live and headless sessions) on
    codebrix-hmd-runtime, which draws and runs the controllers' activation
    flow and the hold-MENU menu for every application
    (hmd-native-tools/README.txt, THE RUNTIME'S INTERFACE and THE SESSION
    LAYER). The session owns the scene (codebrix-hmd-graphics) and native text
    (codebrix-hmd-gpu) on the runtime's device: crates/codebrix-hmd-session/
    src/scene.rs maps handles to the scene's ids, holds commands that wait for
    a model, makes levels of detail and publishes animation states, poses and
    bounds; src/fonts.rs holds the process-wide fonts and draws text panels.
    Change the interface's look and behaviour only on purpose, and look at
    the review images afterwards (the activation_review example of
    codebrix-hmd-session).
  * 2D DRAWINGS: a drawing crosses as a CBDS description
    (hmd-native-tools/specs/cbds-format.md); CbdsFormat.cs and CbdsWriter.cs
    (Core, Animation/Cbds/), the native reader (codebrix-hmd-animation,
    src/vr/cbds/: reader.rs, mod.rs, enums.rs GENERATED from the C# enums by
    member name - regenerate it when an enum changes) and the spec change
    together. The fixtures are tests/assets/cbds/ (rewrite them with
    CODEBRIX_CBDS_WRITE_FIXTURES=1 when running the Animation tests and review
    the .txt dumps; otherwise a test fails on drift). The synchronous services
    (text, geometry, SVG and Lottie facts, picture edges, renders, ownership
    maps) take and give plain records specified in
    hmd-native-tools/specs/drawing-services-format.md (Core's
    Animation/Native/Linked/ and codebrix-hmd-session's drawing_services.rs
    change with it). The session side (drawings, clocks, panels showing them)
    is codebrix-hmd-session's drawings.rs (hmd-native-tools/README.txt, 2D
    DRAWINGS IN A SESSION). The 2D test fonts are tests/assets/fonts/Roboto and
    OpenSans (OFL.txt beside each, from the CodeBrix.Platform.Fonts.*
    repositories; never packed).
  * Every edit under hmd-native-tools/crates/ (comments too) changes the
    library's build stamp: rebuild with linux/build.sh, let it adopt, and
    update BUILD-PROVENANCE.txt, before the change is finished.
  * Only the library an application needs (rendering, headset, cameras,
    controllers) is shipped. The maintainer tools (hmd-tool, hmd-demo,
    hmd-display-test) are never packed; a crate used only by the tools is
    never linked into the shipped library.
  * Headset and controller calibration used as test fixtures is scrubbed of
    serial numbers on a best-effort basis.


THE HEADSET PROFILE
===================
Everything specific to one headset model and its controllers lives in its
profile document (JSON) in the headset package, not in the native code. The
hand-off is fixed: C# reads the profile file and passes the TEXT UNCHANGED to
the native library, which validates and interprets it. HeadsetProfile (Core)
therefore checks only that the text is a JSON object with the identity fields
used in messages (name, schemaVersion, protocolFamily) and never reformats it.

The native code implements PROTOCOL FAMILIES and never names a model; a
MODEL is a profile. Facts (identifiers, report layouts, display and camera
facts, measured tracking defaults and quirks) are data; multi-step protocol
code (the calibration read-out, the camera frame layout, the controllers'
firmware exchange and LED sync) stays in Rust under a NAME the profile
selects; short command sequences are data from a closed vocabulary. The
schema, field by field, with its reading and versioning rules:
hmd-native-tools/specs/headset-profile-schema.md. The one reader and
validator: crates/codebrix-hmd-profile (Rust; every error names the JSON
path; unknown fields are warnings).

src/CodeBrix.WebGpu.VR.SamsungOdyssey/Profiles/samsung-hmd-odyssey.profile.json
is THE ONE HOME of the Samsung HMD Odyssey profile: the package embeds and
ships it, the Rust tests and the C# tests read this very file (the Rust
tests through include_str! with a path relative to the crate; nothing
compiled into a shipped binary holds it), and the maintainer tools take it
with --profile FILE. Every fact in it carries its provenance in the "notes"
object (MEASURED, FROM THE REFERENCE DRIVER, INFERRED or CHOSEN, and the
evidence); keep that up when changing a value. No serial numbers, personal
names or paths in it.

To change a fact of the model: change the profile, run the Rust tests (they
check the profile loads, that the measured settings are what the evaluations
ran with, and that the shipped udev rules are what the generator writes) and
regenerate the udev rules if an identifier changed (THE UDEV RULES). To
support another model of the same family: a new profile in a new headset
package; check it with `hmd-tool --profile FILE profile`, which also says
what this build cannot drive. A model of another family needs Rust support
for that family first.

hmd-native-tools/crates/codebrix-hmd-profile/tests/fixtures/ holds an
UNTESTED PAPER PROFILE of the Samsung HMD Odyssey+, written only from the
permissively licensed reference code: a test fixture of the loader that
shows which fields a second model needs. It is not a claim of support and
gets no package.


THE UDEV RULES
==============
src/CodeBrix.WebGpu.VR.SamsungOdyssey/udev/ holds 70-odyssey-hmd.rules and
install-udev-rules.sh. They ship in the SamsungOdyssey package (embedded, and
as plain files in the package's udev/ folder). README.md and AGENT-README.txt
state LOUDLY that on Linux nothing works without them; keep it that way.

The rules file is GENERATED from the profile's device identifiers, never
edited by hand: from hmd-native-tools/,

    target/release/hmd-tool --profile ../src/CodeBrix.WebGpu.VR.SamsungOdyssey/Profiles/samsung-hmd-odyssey.profile.json \
        udev-rules --out setup/70-odyssey-hmd.rules
    cp setup/70-odyssey-hmd.rules ../src/CodeBrix.WebGpu.VR.SamsungOdyssey/udev/

hmd-native-tools/setup/70-odyssey-hmd.rules is the same file for the
maintainer tools. A Rust test (codebrix-hmd-profile) fails when either copy
differs from the generator's output, and C# tests check the embedded copy
is the shipped file and names the expected identifiers. Installed systems
keep the file name 70-odyssey-hmd.rules: a regenerated file replaces the
installed one with the same install script.


TESTING
=======
    dotnet test --solution CodeBrix.WebGpu.VR.slnx

THE TEST RUNNER IS Microsoft.Testing.Platform (MTP), selected by global.json at
the repo root. Keep that file committed - without its "test" section,
`dotnet test` falls back to the VSTest bridge, which fails on the .NET 10 SDK.
MTP output ends in a "Test run summary:" block. If `dotnet test --solution`
ever reports zero tests, run a test assembly directly, e.g.:

    dotnet tests/CodeBrix.WebGpu.VR.Core.Tests/bin/Release/net10.0/CodeBrix.WebGpu.VR.Core.Tests.dll

The test projects are xUnit v3 with SilverAssertions (fluent assertions),
Microsoft.NET.Test.Sdk and xunit.runner.visualstudio; no coverage collector is
referenced (the family dropped coverlet.collector). Each tested library grants
InternalsVisibleTo to its test project (InternalsVisibleTo.cs at the project
root). No headset, network or setup is needed.

THE GRAPHICS TESTS (tests/CodeBrix.WebGpu.VR.Core.Tests/Graphics/) need more:
  * a GPU for the headless sessions that render (Vulkan through the native
    library's wgpu): without one they SKIP (Assert.Skip), they do not fail;
  * the forest game's assets in samples/ForestGame/assets/ (models) and the Doto
    font in tests/assets/fonts/Doto/ (OFL 1.1, a test asset only - never packed):
    found by walking up from the test output folder to CodeBrix.WebGpu.VR.slnx.
  * The model-loading tests check every number against CodeBrix.WebPlatform.
    WebGpu's reference glTF converter; the animation tests check the native
    player's published times and weights against a test-only copy of
    CodeBrix.WebGpu.Graphics' player bookkeeping (Graphics/Animation/
    ReferencePlayer.cs).
  * Capture tests write PNG files to $CODEBRIX_VR_PROOFS (else a folder in the
    system's temporary folder), never into the repository.

THE 2D TESTS (tests/CodeBrix.WebGpu.VR.Animation.Tests/) are the source
library's tests ported to the VR contract (with the native link: text, paths,
renders, masks and maps answered by the native library), the CBDS writer and
fixture tests, and NativeLinked/PanelDrawingTests (headless sessions with a GPU:
drawings on panels captured in both eyes, the native clock, cues, wipes, live
pictures, the redraw statistics and the redraw cost; captures and costs.tsv go
to $CODEBRIX_VR_CAPTURE_DIR/csharp-proofs-2d when it is set). They need Roboto
and Open Sans from tests/assets/fonts/. Translucent colour composites in LINEAR
light natively: the few ported pixel checks of translucent results expect the
native values (a decided difference from the CPU renderer: see KNOWN LIMITS).

HOW THE TESTS LOAD THE NATIVE LIBRARY
-------------------------------------
CodeBrix.WebGpu.VR.Core finds libcodebrix_hmd.so itself
(Interop/NativeLibraryLoader.cs), on first use, in this order:
  1. the file the environment variable CODEBRIX_HMD_NATIVE_LIBRARY names (a
     full path). When it is set, only that file is tried: a wrong path is an
     error, never a silent fallback to another library;
  2. runtimes/linux-x64/native/libcodebrix_hmd.so under the application's
     base folder (what a ProjectReference to CodeBrix.WebGpu.VR.LinuxX64, or a
     build for any runtime, puts there);
  3. libcodebrix_hmd.so in the base folder (a build or publish for
     linux-x64);
  4. the runtime's own probing (what an application referencing the LinuxX64
     PACKAGE gets from its runtime asset through deps.json).
Then it checks the ABI version (major 1, minor at least the AbiMinor
constant there, the minor of the header it was written against) and refuses
anything else with a VrException (AbiMismatch) naming both versions.

tests/CodeBrix.WebGpu.VR.Core.Tests references the LinuxX64 project, so by
default the tests run against the ADOPTED, container-built library
(src/CodeBrix.WebGpu.VR.LinuxX64/runtimes/linux-x64/native/) - the file the
package ships. That is the final proof of every change: run `dotnet test`
with the variable unset.

Development loop (a native change not yet built in the container):
  cd hmd-native-tools && cargo build --release --offline -p codebrix-hmd && cd ..
  CODEBRIX_HMD_NATIVE_LIBRARY=$PWD/hmd-native-tools/target/release/libcodebrix_hmd.so dotnet test -c Release
Never commit the variable anywhere. After linux/build.sh has adopted the new
library, run `dotnet test` once more without it.

Maintainer-only environment variables of the native library (never set them in
an application): CODEBRIX_HMD_MULTIVIEW=off|on|auto overrides the multiview
setting (to measure one mode against the other); CODEBRIX_HMD_SLOW_FRAME_MS=N
logs every frame whose render-thread work took N ms or more, and every missed
refresh, with a breakdown (commands, panels, models ready, prepare, record);
CODEBRIX_HMD_PASS_TIMING=off switches the per-stage GPU timing's marks off (to
measure their own cost: on a timed frame they make the GPU finish each stage
before the next).
hmd-native-tools/README.txt, DIAGNOSTICS, has the details and the live
measurement example (live_scene_cost).

C# test captures: CODEBRIX_VR_CAPTURE_DIR=DIR makes the effect tests of
tests/CodeBrix.WebGpu.VR.Core.Tests write their pictures (lighting, effects,
panels, models, water, multiview) into DIR; look at them after a change to the
effects.

The session tests are headless with no GPU and synthetic optics
(HeadlessOptions defaults): no headset, no GPU and no stored calibration are
needed, and xUnit may run them in parallel (headless sessions are
independent; only one LIVE session may be open per process). Nothing that
opens the real headset is part of the test run.

The test csproj files pin the package versions they were created with; bump
them together, to the latest stable nuget.org versions. SilverAssertions: if
the local SilverAssertions repository holds code newer than the newest
nuget.org package, build that package locally and pin it rather than a stale
published one.


LIVE TESTS ON THE HEADSET: THE MARKER FILE
==========================================
The GPU and the headset are shared between whoever wears the headset and
whatever else runs on the machine (builds, test runs, offscreen captures,
other agents). The convention:

  * Whoever starts a live test on the headset creates the marker file
    OWNER_TESTING in the captures folder (by default
    ~/.local/share/codebrix-hmd/captures/OWNER_TESTING; the folder is
    codebrix_hmd_core::captures_dir(), hmd-native-tools/README.txt) and
    removes it when the test is over:
        mkdir -p ~/.local/share/codebrix-hmd/captures
        touch ~/.local/share/codebrix-hmd/captures/OWNER_TESTING
        ... the live test ...
        rm ~/.local/share/codebrix-hmd/captures/OWNER_TESTING
  * While it exists, nothing else loads the CPU or the GPU or touches the
    headset: no build, no test run, no capture, no device run. A script or an
    agent waits with
        until [ ! -e ~/.local/share/codebrix-hmd/captures/OWNER_TESTING ]; do sleep 20; done
    before each such run. Only the person who created it removes it.
  * The maintainer tools' offscreen modes honour it themselves
    (codebrix-hmd-runtime offscreen.rs, OffscreenOptions::wait_for_live_tests,
    wait_while_owner_testing: a GPU run does not start, and one under way
    pauses, while it exists). The SHIPPED LIBRARY'S HEADLESS SESSIONS DO NOT
    (an application's run must never block on a maintainers' file): test
    runs of this repository rely on the person or agent checking the marker
    before starting them.
  * The render thread runs at normal priority, so other heavy work on the
    machine during a live session shows up as missed refreshes: the marker
    is what keeps measurements honest.
  * A live check is written as at most TWO activities for the wearer, with
    the exact command line, the marker around it, and what to look for.


GUIDED ON-HEADSET TESTS (a requirement for future calibration and test tools)
=============================================================================
The maintainer tools' controller and LED checks (hmd-tool led-check and its
siblings) run with the headset's displays DARK: the wearer has to memorise the
steps, put the headset on, get a controller into each hand, and by then no
longer remembers well what to do; tones and beep counts are not enough. Any
NEW calibration or test tool - and certainly before another headset or
controller model is brought up - must guide the wearer ON THE HEADSET'S OWN
DISPLAY:

  * a fixed, head-locked panel (it works even with head tracking off) that
    says which step is running, what to do now, a countdown or progress bar
    for it, and what comes next;
  * cue sounds as a SECOND channel only, played through the tool's own audio
    path into the HEADSET'S headphones (a sound played on the computer's
    default output is not heard by the wearer);
  * the panel kept simple, so the load stays the same from test to test;
  * a --no-display switch kept for the rare case of isolating a fault
    (opening the display also blanks the computer's own screen for about a
    second at start and exit).
There is no technical reason for dark displays during controller tests: the
displays face the eyes and the tracking cameras face outward, the display is
on the video cable and the cameras on USB, and the library's own sessions run
display, cameras and LED sync together. The runtime already has the panels
and text such a tool needs.


PACKAGING AND PUBLISHING
========================
GeneratePackageOnBuild is true, so every build of a library project emits a
fresh .nupkg. Versioning is the CodeBrix date-stamped scheme, computed in each
csproj from System.DateTime.UtcNow as
1.<years-since-base>.<day-of-year>.<minute-of-day>; not SemVer; two builds in
the same UTC minute produce the same version. Do not replace the version
block with a literal <Version>. Only the repository owner publishes.

Every package carries, from the repo root: icon-codebrix-128.png
(PackageIcon), README.md (PackageReadmeFile), AGENT-README.txt and
THIRD-PARTY-NOTICES.txt. PackageLicenseExpression is Apache-2.0 and
PackageRequireLicenseAcceptance is true. MAINTAINER-README.txt,
EXTRAS-README.txt and README-INDEX.txt are not packed. In addition:

  LinuxX64        runtimes/linux-x64/native/libcodebrix_hmd.so and
                  runtimes/linux-x64/native/LICENSE-CodeBrixHmd.txt, each only
                  WHEN PRESENT; named explicitly in the csproj (no wildcard),
                  so the package path is the folder and NuGet appends just the
                  file name. The README.txt placeholder is never packed. After
                  any change to those csproj lines, list the package and check
                  both files sit at exactly runtimes/linux-x64/native/.
  SamsungOdyssey  profiles/samsung-hmd-odyssey.profile.json,
                  udev/70-odyssey-hmd.rules, udev/install-udev-rules.sh (plain
                  files at the package root, copied to no consumer build), and
                  the same three files embedded in the assembly under fixed
                  logical names (repeated in Internal/EmbeddedText.cs - change
                  both together).

PACKAGE-TO-PACKAGE REFERENCES
-----------------------------
LinuxX64 and SamsungOdyssey reference Core by ProjectReference while nothing
from this repository is published. At pack time a ProjectReference becomes a
dependency on the version Core computes in that same pack run - its
date-stamped minute - which is never a published version. Before the first
publish, follow the family pattern of the multi-package CodeBrix repositories
(see CodeBrix.WebGpu's Graphics and Skia projects): publish Core first, then
switch each dependent project to a PackageReference pinned to the published
Core version, keep a property-selected ProjectReference only as a local
development escape hatch that blocks packing, and bump the pin with every
Core publish.


KNOWN LIMITS AND OPEN POINTS
============================
Gaps in this repository's own native code are fixed natively, with a test,
never worked round in C#; what is still open is listed here with its reason.
Decisions:
  * DECIDED: KEPT AS IT IS. The live session's watchdog ends the WHOLE PROCESS
    (exit 3) when no frame comes for 3 s: it protects the display lease (the
    X server frees it when the process ends), and that is right for a game.
    It is harsh for an application that hosts the library and holds unsaved
    work. PLANNED ENHANCEMENT, not built, build it only when asked: on a
    hang, close the display, report an error event and keep the process,
    with the forced exit kept as the last resort for a render thread that
    cannot be stopped (design work; codebrix-hmd-runtime live.rs). Do it
    before such an application ships on the library, not before.
  * DECIDED: NOT NOW. A LIVE session cannot capture its eye images
    (CaptureEyes is headless only, refused by name). PLANNED ENHANCEMENT, not
    built, build it only when asked: a capture on the render thread between
    frames (about a day including a headset proof).
  * Translucent 2D colours composite in LINEAR light natively (brighter over
    dark, paler over light than the CPU library): accepted as it is.
Limits of the machine or of the method (documented where they apply):
  * The render thread runs at nice 0; raising it needs RLIMIT_NICE (a
    limits.conf 'nice' entry of -10 for the user). Other heavy work on the
    machine shows as missed refreshes.
  * On the development laptop's Intel GPU the unworn forest view at the
    render-scale floor 0.7 costs about its frame budget (about one missed
    refresh a second); water with its default look, bloom and dense sun
    shadows are the expensive effects (costs in the API documentation).
  * Animated 2D panels redraw in every changed frame (stereo pairs and
    drawings with depth twice): about 0.9 ms per 1024 x 576 redraw there;
    four animated panels, or animated panels filling the view up close, miss
    refreshes regularly (AGENT-README, PERFORMANCE TIPS, has the figures).
  * Per-stage GPU times are sampled (one frame in 90 live): marking every
    frame makes the Intel GPU drain between stages. One multiview pass is
    one figure for both eyes.
  * The controllers' LED-sync arithmetic is written for this camera cycle
    (33.3 ms, 90 fps controller frames); a profile with another cycle is
    refused explicitly. A second controller family needs code, not only a
    profile. The ring cannot be released after SIGKILL, a crash or a power
    cut (switching the controller off and on restores it).
  * Lottie dashes, even-odd fills, gradient opacity and split positions reach
    the vendored velato 0.12.0 through its public model plus a JSON pre-pass
    and a marker stroke; a velato upgrade must re-run those tests (a carried
    patch is the fallback).
  * SVG blurs wider than 64 px a side are a sampled Gaussian; filter regions
    over 2048 px a side are filtered at 2048 and scaled. Node-tree text widths
    follow the drawn layout (kerning across tspans), not the CPU library's
    per-piece rounding. Keyframe players cannot be part of a description
    (their paint callback is application code: LivePicture is the route).
  * Stereo form 3's limit is evaluated in the frame the drawing is drawn in;
    forms 1 and 2 are drawn as the application made them.
  * For a SIBLING MODEL (each written in place in the code): the maintainer
    tools assume the Samsung HMD Odyssey's sizes and cycle in a few printed
    figures and helpers (hmd-tool record's size estimate, led-sync-trace's
    33.3 ms cycle, led-session's coverage start offset, hmd-demo's benchmark
    eye size and offscreen EYE_SIZE); the tool-only audio crate finds the
    headset's sink by the Odyssey's USB id 04e8:7083. Minor tracking limits
    kept as they run on the headset: the search's ambiguity rule compares the
    winner with the first clearly different rival only; STRAIGHTEN ON RETURN
    uses the default straightening spread (5 degrees).
Workarounds for the author's OTHER libraries (each says so where it is):
the CodeBrix.Audio version pinned by the game has no USB id in its device
list and no device choice on its shared output, so the game resolves the
headset's sink through Linux's device folders (newer CodeBrix.Audio source
has both - a device's hardware identity and a device selector for the shared
output; the game's own lookup can go once it is pinned on a package that has
them); CodeBrix.Imaging gives glyphs past a font's short width table the
wrong advance (not needed here: the native engine measures).


PLANNED ENHANCEMENT: APPLICATION-SUPPLIED CONTROLLER MODELS
===========================================================
NOT BUILT. Recorded here so that it is not lost; build it only when asked.

What an application can already do: load a glTF model, anchor an instance of
it to a hand (InstanceAnchor.LeftHand / RightHand: the library places it at
the controller's pose natively, in the same frame as the tracking), and hide
the library's own picture of an ACTIVE controller (Activation.ShowControllers).
What it cannot reach: the parked picture shown during alignment, the
translucent ghost and the arrow are the library's own shapes.

The enhancement lets an application supply the models that stand for the
controllers (a realistic controller, a mechanical grabber hand, a tool, ...).
The rules it must follow:

  - ALIGNMENT KEEPS THE BUILT-IN PICTURES BY DEFAULT. The built-in controller
    shapes with their L and R labels serve the alignment step well; the
    library must never assume an application wants to replace them there. An
    application OPTS IN to its own models for the alignment step (the parked
    picture and the ghost).
  - PLAY IS A SEPARATE CHOICE. An application may keep the built-in pictures
    for alignment and show its own models once a controller is active, or use
    its own models for both, or the built-in ones throughout.
  - THE MODEL CAN BE SWAPPED AT ANY TIME, PER HAND. For example the player
    picks up a different tool and that hand's model changes to show it. A swap
    is an ordinary command; it must not disturb tracking or alignment state.
  - THE MENU BUTTON ALIGNMENT RULE IS UNCHANGED, and so is the rule that
    alignment and ghosts go together (SessionOptions.ControllerUse): whichever
    model is in force for alignment, a parked controller always has its ghost.
    The library draws the ghost from that same model and makes it translucent
    itself.

Design notes for whoever builds it:

  - Metadata belongs to EACH MODEL and is swapped with it: the grip offset
    (where the model sits relative to the tracked pose, and which way it
    points); optionally where the pointing ray starts and its direction (a
    tool's beam leaves its tip); optionally named parts that move with the
    trigger, the stick and the buttons.
  - The library, not the application, switches between the alignment picture
    and the play model as a controller is parked, aligned, lost and found
    again, so an application does not have to follow each controller's state.
  - Cost: two models of a few thousand triangles each are negligible beside a
    scene. The usual limits apply (triangle count, texture size); a ghost made
    from a model with many overlapping layers costs a little more while
    parked.
  - An addition to the native library, its C interface and the managed
    contract; nothing in tracking changes. A model shaped very unlike the
    physical controller makes "hold it where it is shown" less obvious, which
    is one more reason the built-in pictures stay the default for alignment.


CODING CONVENTIONS
==================
  - Nullable reference types are OFF. Never use '?' on reference types and
    never use the null-forgiveness '!' operator. Value-type nullables are
    fine.
  - No <ImplicitUsings>, no global usings, no <Nullable>, no <NoWarn>, no
    <LangVersion>.
  - File layout from the first byte: using block (System.* first, then
    others, alphabetical), one blank line, file-scoped namespace, one blank
    line, the code. No fabricated header banners.
  - XML doc comments on every public member; specific summaries.
  - Source organised into sub-folders that map to namespaces.
  - Tests: files named <ClassUnderTest>Tests.cs; method names
    MemberName_snake_case_description or plain snake_case; //Arrange //Act
    //Assert comments in multi-statement tests, expression bodies for
    one-statement tests; SilverAssertions fluent form;
    TestContext.Current.CancellationToken passed to every cancellable call.
  - Every packable csproj carries the canonical date-stamped version block.


PROVENANCE / VENDORED SOURCES
=============================
The managed code, the headset profile and the udev files are this project's
own work, with TWO exceptions, both in the root THIRD-PARTY-NOTICES.txt:
Core's Animation/Fills/ColorMix.cs (copied from CodeBrix.Imaging.Drawing) is
a port of the MIT-licensed "color" crate (its notice is there), and Core's
Graphics/Lighting/RadianceHdrDecoder.cs (copied from CodeBrix.WebGpu)
follows the HDR loader of stb_image.h, used under its public-domain choice
(credited there; no notice is required). Code moved here from other
CodeBrix repositories is the project's own code and carries no provenance
comment and no third-party notice; only code marked as coming from elsewhere
keeps its marking.

The other third-party source is under hmd-native-tools/: the Rust crates
vendored in hmd-native-tools/vendor/, code ported from reference drivers into
the Rust crates, in the 2D crate code taken from vello (with a few lines
of Skia's) and the feTurbulence reference code of SVG 1.1, and in the 3D
scene's tone mapping three published tone curves (Stephen Hill's ACES fit,
Krzysztof Narkowicz's ACES curve, Khronos PBR Neutral) (each such file
carries a provenance note; hmd-native-tools/THIRD-PARTY-NOTICES.txt and
UPSTREAM.txt). The notices of both are composed by
hmd-native-tools/licenses/compose-license-codebrixhmd.sh into
LICENSE-CodeBrixHmd.txt, which ships beside the native library (run it with
--check after any change to the notices or the crate graph);
THIRD-PARTY-NOTICES.txt points there.

Test and sample assets that others made (the OFL fonts Doto, Roboto and Open
Sans; Kenney's and Poly Haven's CC0 models and textures) sit beside their
licence files and are recorded in tests/assets/README.txt and
samples/ForestGame/assets/ (ASSETS.txt, THIRD-PARTY-NOTICES.txt). None is
ever packed.


NOTES
=====
  - The AI-agent pointer stubs at the repo root (AGENTS.md, CLAUDE.md,
    .clinerules, .cursorrules, .cursor/rules/agent-readme.mdc,
    .windsurfrules, .github/copilot-instructions.md, .junie/guidelines.md)
    all point at README-INDEX.txt. They are byte-identical to the family's
    canonical copies; never edit them per repository.
  - README.md is the package readme of all three packages and the nuget.org
    page: no version numbers, dates, history or counts in it; its supports
    list and its code samples must match the API (compile them when the API
    changes).
  - Every text file is LF (.gitattributes). Shell scripts and the udev rules
    in particular must stay LF.


================================================================================
END OF MAINTAINER-README
