================================================================================
AGENT-README: CodeBrix.WebGpu.VR
A Guide for AI Coding Agents - CONSUMING the
CodeBrix.WebGpu.VR.Core.ApacheLicenseForever,
CodeBrix.WebGpu.VR.LinuxX64.ApacheLicenseForever and
CodeBrix.WebGpu.VR.SamsungOdyssey.ApacheLicenseForever NuGet packages
================================================================================

  +--------------------------------------------------------------------------+
  |  ON LINUX, NOTHING WORKS UNTIL THE HEADSET'S UDEV RULES ARE INSTALLED.   |
  |  If the headset does not open or the controllers do not appear, check   |
  |  the udev rules FIRST. Do not try to install them yourself: the user     |
  |  installs them with their own administrator rights. See LINUX: THE UDEV  |
  |  RULES MUST BE INSTALLED FIRST, below.                                   |
  +--------------------------------------------------------------------------+


OVERVIEW
========
CodeBrix.WebGpu.VR is virtual reality for .NET 10 or later applications. Its
boundary is "C# describes, the native library renders":

  * The APPLICATION (C#) loads its assets and the headset profile, runs its
    logic and plays its sound.
  * The NATIVE LIBRARY talks to the headset, its cameras and its
    controllers, tracks them, and renders every frame through WebGPU. The
    application never sits on the frame path and never touches WebGPU.

It comes as three kinds of package:

  CodeBrix.WebGpu.VR.Core            managed C# only: the types an
                                     application programs against
  CodeBrix.WebGpu.VR.LinuxX64        the platform package: the native library
                                     for Linux x64 and its licence text
  CodeBrix.WebGpu.VR.SamsungOdyssey  the headset package: the headset profile
                                     and the udev rules for the Samsung HMD
                                     Odyssey (2017) and its two controllers

Supported platform: Linux x64. Supported headset: the Samsung HMD Odyssey
(the 2017 model, NOT the Odyssey+) with its two motion controllers.

WHAT THE PACKAGES CONTAIN - this guide documents all of it, and nothing else:
  * Core: the VR SESSION (VrSession: live on the headset, or headless for
    tests), one input snapshot per display frame (FrameInput, HandInput), the
    event queue (VrEvent), atomic batches, PANELS from plain RGBA pixels, the
    hold-MENU MENU (the application's own entries), the controllers'
    ACTIVATION FLOW switches, the PLAY SPACE and native thumbstick LOCOMOTION
    in a WALK AREA, the LOADING DISPLAY (vr.Loading, SessionOptions.Loading),
    the library's own text in the application's font (vr.InterfaceFont),
    statistics with per-stage GPU times (SessionStatistics.LeftEyeMs ...),
    settings; HeadsetProfile.
  * Core, namespace CodeBrix.WebGpu.VR.Graphics: the 3D SCENE - MODELS loaded
    from glTF 2.0 in C# (vr.Graphics.LoadModel / LoadModels), model
    INSTANCES (morph weights and material textures set at run time), LEVELS
    OF DETAIL (LodInstance, dithered fades), native ANIMATION playback
    (AnimationPlayer / AnimationState), MESHES and LIT MATERIALS, TEXTURES
    from pixels or encoded images, the scene's LIGHTING (a sun, extra
    directional lights, LOCAL LIGHTS - point, spot -, SUN and SPOT SHADOWS,
    a hemisphere ambient or an ENVIRONMENT: HDR panorama or procedural sky,
    image-based light, skybox), SKY gradient, FOG, GROUND, FADE, five TONE
    operators, the HDR path and BLOOM, RENDER QUALITY, comfort VIGNETTE
    (vr.Scene); GLOW LAYERS, PARTICLE SYSTEMS, ANIMATED TEXTURES, SPRITE
    BATCHES drawing into panels, WATER (wave fields, open-water waves, water
    surfaces, masks), RAY CASTS, single-pass stereo (multiview,
    SessionOptions.Multiview). Namespace CodeBrix.WebGpu.VR.Graphics.Text:
    FONTS from bytes (variable fonts: Font.FromFile/FromBytes(..., params
    FontVariation[]), Font.VariationAxes), measuring, shaping, paragraphs,
    TEXT TEXTURES; Panel.SetText(TextPanel) shows native text.
  * Core, namespace CodeBrix.WebGpu.VR.Animation: 2D DRAWINGS (the drawing
    API of CodeBrix.Imaging.Drawing) shown on panels (Panel.Attach,
    Panel.AttachWipe) and drawn natively at their own clock (see 2D DRAWINGS
    below).
  * Core: STEREO PANELS - a different picture per eye on one panel, so its
    content has depth behind / in front of its surface: Panel.SetStereoPixels,
    Panel.AttachStereo / StereoPairPanel, Panel.Attach(drawing,
    StereoDrawingOptions) (see STEREO PANELS below).
  * SamsungOdyssey: SamsungOdysseyProfile and SamsungOdysseyUdevRules.
  * LinuxX64: the native library (runtimes/linux-x64/native/) and
    LinuxX64Runtime (names).
NOT in these packages: audio. The application plays its own sound (the
ForestGame sample uses CodeBrix.Audio); do not invent VR API for it. Members
kept only so that code written for CodeBrix.WebGpu.Graphics compiles, and
values sent but not drawn, say so in their XML documentation.


INSTALLATION
============
    dotnet add package CodeBrix.WebGpu.VR.Core.ApacheLicenseForever
    dotnet add package CodeBrix.WebGpu.VR.LinuxX64.ApacheLicenseForever
    dotnet add package CodeBrix.WebGpu.VR.SamsungOdyssey.ApacheLicenseForever

IMPORTANT: the package ids end in ".ApacheLicenseForever"; there are no
packages named plain CodeBrix.WebGpu.VR.Core, .LinuxX64 or .SamsungOdyssey.

  PackageId:  CodeBrix.WebGpu.VR.Core.ApacheLicenseForever
  Assembly:   CodeBrix.WebGpu.VR.Core (namespaces CodeBrix.WebGpu.VR.*)

  PackageId:  CodeBrix.WebGpu.VR.LinuxX64.ApacheLicenseForever
  Assembly:   CodeBrix.WebGpu.VR.LinuxX64 (namespace the same)

  PackageId:  CodeBrix.WebGpu.VR.SamsungOdyssey.ApacheLicenseForever
  Assembly:   CodeBrix.WebGpu.VR.SamsungOdyssey (namespace the same)

NuGet dependencies: Core depends on CodeBrix.Graphics3D.Gltf2 (glTF reading)
and CodeBrix.Imaging (image decoding). LinuxX64 and SamsungOdyssey each
depend on CodeBrix.WebGpu.VR.Core.ApacheLicenseForever. All are pulled in
automatically; no version pinning is needed in the consuming project.

License: Apache License 2.0 (SPDX: Apache-2.0).

Requirements: .NET 10 or later; Linux x64 to run VR; the udev rules
installed (next section).

What each package puts where:
  * LinuxX64: runtimes/linux-x64/native/libcodebrix_hmd.so and
    LICENSE-CodeBrixHmd.txt beside it. NuGet copies both to the application's
    output when it runs on Linux x64 (under runtimes/linux-x64/native/ in a
    build for any runtime; directly into the output folder in a build or
    publish for linux-x64). Nothing to configure.
  * SamsungOdyssey: the profile embedded in the assembly (and as the plain
    file profiles/samsung-hmd-odyssey.profile.json in the package), and the
    udev files embedded in the assembly (and as the plain files
    udev/70-odyssey-hmd.rules and udev/install-udev-rules.sh in the
    package). None of these is copied to the application's output
    automatically.


LINUX: THE UDEV RULES MUST BE INSTALLED FIRST
=============================================
On Linux NOTHING works until the udev rules are installed. Without them:

  * An ordinary user cannot open the headset's sensors, its cameras or the
    controllers. Opening the headset's HID devices (/dev/hidraw*), its USB
    device (the cameras are controlled through it) and the controllers' HID
    devices fails with "permission denied" (EACCES / UnauthorizedAccess).
  * The desktop takes the controllers' trackpads and buttons for a mouse and
    keyboard: touching a controller moves the desktop pointer.
  * The desktop takes the headset's volume buttons for its own volume keys.

WHERE THE RULES ARE: the SamsungOdyssey package carries the rules file
70-odyssey-hmd.rules and the script install-udev-rules.sh (in the package's
udev/ folder, and embedded: SamsungOdysseyUdevRules.RulesText /
.InstallScriptText / .WriteTo(folder)).

HOW THE USER INSTALLS THEM (needs the USER'S OWN administrator rights):

    sudo install -m 0644 70-odyssey-hmd.rules /etc/udev/rules.d/70-odyssey-hmd.rules
    sudo udevadm control --reload-rules
    sudo udevadm trigger

or, from the folder holding both files: sh install-udev-rules.sh (it does
the same and asks for sudo). Then unplug and replug the headset and switch
the controllers off and on again. The controllers must also be paired AND
trusted over Bluetooth once (bluetoothctl: "pair ADDRESS", then "trust
ADDRESS"; the pairing button is in the battery compartment).

RULES FOR AN AI ASSISTANT:
  * If the headset does not open or the controllers do not appear, check the
    udev rules FIRST: does /etc/udev/rules.d/70-odyssey-hmd.rules exist, and
    were the headset replugged and the controllers reconnected afterwards?
    A "permission denied" on /dev/hidraw* is the classic symptom; a
    controller that moves the desktop pointer is the other.
  * Do NOT try to install the rules yourself, and do not run sudo for the
    user. Show the user the commands above (or have the application write the
    files out with SamsungOdysseyUdevRules.WriteTo) and let the user run
    them.
  * Never "fix" a permission error by running the application as root.


KEY NAMESPACES / USINGS
=======================
    using CodeBrix.WebGpu.VR;                 // VrSession, FrameInput, HandInput,
                                              // VrEvent, Panel, MenuEntry,
                                              // WalkArea, ScriptedFrame, ... (Core)
    using CodeBrix.WebGpu.VR.Profiles;        // HeadsetProfile (Core)
    using CodeBrix.WebGpu.VR.Graphics;        // Model, ModelInstance, LodInstance,
                                              // AnimationPlayer, Mesh, LitMaterial,
                                              // GpuTexture, SceneLighting, Fog, ... (Core)
    using CodeBrix.WebGpu.VR.Graphics.Text;   // Font, Paragraph, TextTexture, ... (Core)
    using CodeBrix.WebGpu.VR.Animation;       // DrawingSession, DrawingLayer,
                                              // SessionWipe, DrawingCueEventArgs, ... (Core)
    using CodeBrix.WebGpu.VR.Animation.Animation; // keyframe tracks,
                                              // PlaybackController, AnimationTimeline
    using CodeBrix.WebGpu.VR.Animation.Text;  // FontRegistry, TextLayoutEngine, ...
    // (and .Shapes, .Paths, .Fills, .Effects, .Models, .Svg, .Lottie, ...: the
    // namespaces of CodeBrix.Imaging.Drawing with "CodeBrix.WebGpu.VR.Animation")
    using CodeBrix.WebGpu.VR.LinuxX64;        // LinuxX64Runtime
    using CodeBrix.WebGpu.VR.SamsungOdyssey;  // SamsungOdysseyProfile,
                                              // SamsungOdysseyUdevRules

There are no global usings; System.IO is needed for InvalidDataException,
System.Numerics for Vector2/Vector3/Quaternion (all maths types are
System.Numerics).


CORE API REFERENCE
==================

HeadsetProfile (CodeBrix.WebGpu.VR.Profiles, package Core) - sealed class
-------------------------------------------------------------------------
A headset profile document: the JSON text describing everything specific to
one headset model and its controllers. The application hands Json to the
native library UNCHANGED; the native library validates and interprets the
whole document. This type checks only that the text is well-formed JSON with
an object at the top level carrying the identity fields; unknown fields are
not an error here.

  static HeadsetProfile FromJson(string json)
  static HeadsetProfile FromFile(string path)     // UTF-8; BOM not kept
  static HeadsetProfile FromStream(Stream stream) // from current position to
                                                  // end; UTF-8; stream left
                                                  // open

  string Json            the document exactly as read (never reformatted)
  string Name            "name" - the headset model, for messages
  int    SchemaVersion   "schemaVersion" - profile format version (>= 0);
                         the native library decides which it accepts (it
                         reads version 1 and refuses others)
  string ProtocolFamily  "protocolFamily" - e.g. "wmr"
  string ToString()      "<name> (protocol family <family>, schema version <n>)"

Error model:
  ArgumentNullException      json / path / stream is null
  ArgumentException          path empty or white space; stream not readable
  IOException                the file cannot be opened (FileNotFoundException,
                             DirectoryNotFoundException, ...)
  InvalidDataException       not UTF-8; not well-formed JSON (comments and
                             trailing commas are NOT accepted); top level not
                             an object; "name" / "protocolFamily" missing, not
                             a string or empty; "schemaVersion" missing or not
                             a whole number >= 0. The message names the
                             source ("The headset profile file '<path>'",
                             "... text", "... stream") and the problem.

A profile that passes these checks can still be refused by the native
library, which validates every field and names the JSON path of anything
wrong (missing field, wrong type, out of range, unknown procedure,
unsupported protocol family, schema too new). Fields it does not know are
reported as warnings, never silently ignored.

WHAT A PROFILE IS. Everything specific to one headset MODEL and its
controllers, as data: its devices' identifiers, the layout of its control
device's reports, its activation and screen commands (a closed vocabulary
of steps), its display (the output's EDID, native mode, eye layout,
scan-out), its tracking cameras (transport, metadata row, timing,
controller frames), its controllers (identifiers, report layout, button
map, battery scale, LED sync, measured LED pulse) and the tracking
defaults measured for it, each fact's provenance in its "notes" object. Multi-step
protocol code (the read-out of the stored calibration, the camera frame
layout, the controllers' firmware exchange and LED sync) stays in the
native library under a NAME the profile selects. The native library
implements PROTOCOL FAMILIES ("wmr": Windows Mixed Reality) and never names
a model: without a profile it opens no headset. A profile never holds a
user's settings (eye separation and the like) and never copies the
calibration a device supplies itself; a model that cannot supply its
calibration writes it inline. The field-by-field description is the
repository's hmd-native-tools/specs/headset-profile-schema.md.

VrSession (CodeBrix.WebGpu.VR, package Core) - sealed class, IDisposable
-------------------------------------------------------------------------
"C# describes, the native library renders": the application never draws and
is never on the frame path. Its changes are COMMANDS applied between frames;
what happened comes back as DATA it reads when it wants (one snapshot per
display frame, an event queue, statistics). Nothing is ever called back.

  static VrSession Open(HeadsetProfile profile, SessionOptions options)
      Opens the headset the profile describes (display, head tracking,
      controllers, wear sensor); returns once the display is up (its mode
      set: about 2.4 s on the development laptop) and frames begin at once.
      With options.Loading set, the first frame is the loading display. Throws
      VrException (Status Device / Profile / ...) with the native reason. ONE
      live session per process.
  static VrSession OpenHeadless(HeadlessOptions options, HeadsetProfile profile = null)
      No device. null profile = a built-in synthetic headset. Frames run only
      on Step(). Defaults: no GPU, synthetic optics (logic tests anywhere).
  FrameInput Step(ScriptedFrame frame)     headless only: one simulated frame
                                           (time advances exactly 1/FrameRate)
  bool TryWaitFrame(TimeSpan timeout, out FrameInput frame)   newest frame
                                           newer than the last returned one
  FrameInput WaitFrame(TimeSpan timeout)   same; TimeoutException on time-out
  FrameInput LatestFrame                   newest frame; null before the first
  IReadOnlyList<VrEvent> DrainEvents()     / int PollEvents(Span<VrEvent> into)
  IDisposable Batch()                      using (vr.Batch()) { ... }: every
                                           change inside is applied together,
                                           in one frame; nests
  SessionPanels Panels                     Create(PanelPlacement) -> Panel
  SessionMenu Menu                         SetEntries(params MenuEntry[]),
                                           Title, Hint, Enabled, Close()
  SessionActivation Activation             ShowControllers, ShowPrompts,
                                           ShowPointerRays (a PARKED controller,
                                           its ghost and its instruction are
                                           always shown), Realign()
  SessionPlaySpace PlaySpace               Current (PlaySpace), Set(PlaySpace),
                                           PlaceHead(Vector3 worldXz, heading),
                                           Recentre(), CalibratedEyeHeight,
                                           Altitude (float, metres: the play
                                           space's floor above the world floor;
                                           see PLAY SPACE ALTITUDE)
  SessionLocomotion Locomotion             Enabled (OFF by default), Vignette,
                                           MoveHand, TurnHand, Settings
                                           (LocomotionSettings), WalkArea
  RuntimeSettings Settings / void ApplySettings(RuntimeSettings)
      while running only EyeSeparation, RecentreOnPutOn and Multiview may
      change; other changes throw VrException (Unsupported)
      Multiview (MultiviewMode Auto default, Off, On): both eyes in ONE pass
      where the GPU offers it; Auto = when the frame's geometry is heavy (one
      pass from 64 000 triangles per eye; never with water or on the HDR path),
      measured ~0.7 ms faster in a forest and 1.2-1.6 ms in a temple on the
      development GPU (Intel UHD 770), no slower in light scenes
  SessionLoading Loading                   Begin(LoadingOptions), EndWhenReady(),
                                           End(), State (LoadingState), IsActive,
                                           events Ready, Ended (see LOADING
                                           DISPLAY below)
  Font InterfaceFont                       the library's own text (activation
                                           plate, hints, connection messages,
                                           menu, ring, loading line); null = the
                                           built-in dot font (a command)
  SessionStatistics Statistics             frames, MissedFrames (live, after the
                                           warm-up: frames that reached the display
                                           at least one refresh late, each counted
                                           ONCE however late - not a count of
                                           refreshes; MissedFramesLoading = those
                                           under the loading display), the GPU
                                           time of each STAGE (PassMs, LeftEyeMs,
                                           RightEyeMs, LensCorrectionMs,
                                           BeforeEyesMs, PanelsMs, WaterCaptureMs,
                                           ToneAndBloomMs, InterfaceMs;
                                           EyesInOnePass: LeftEyeMs is both eyes;
                                           PassTimesMeasured; PassFrame - one
                                           frame a second live, one in 30
                                           headless), GPU time of the eye passes
                                           (GpuMsLast/Mean/Max; headless only with
                                           GpuTiming), CPU times, commands, panels,
                                           2D drawings (Drawings, DrawingsRendered
                                           this frame, DrawingsGpuMs, DrawingsCpuMs,
                                           DrawingsRedrawsTotal, DrawingTextureBytes)
  VrSessionInfo Info                       HeadsetName, ProfileName, GpuName,
                                           DisplaySize, DisplayHz,
                                           EyeTextureSize, Multiview (the last
                                           frame was one pass), Headless,
                                           AbiVersion
  VrSessionState State / string FailureReason
  RgbaImage CaptureEyes(EyeSelection)      headless sessions with a GPU only
  bool IsHeadless; void Close(); void Dispose()   (idempotent; afterwards
                                           members throw ObjectDisposedException)
  IReadOnlyList<VrEvent> ClosingEvents     after Close(): the events still queued
                                           when it closed, incl. the library's
                                           closing lines as Log events (each
                                           controller's LED release, the run's
                                           summary): write them into your log

Threads: every member may be called from any thread; commands from one
thread keep their order; a batch belongs to the thread that opened it.

SessionOptions (class; the defaults are the runtime's): Settings
(RuntimeSettings: EyeSeparation FollowLenses / Calibration / Fixed(mm 50..80),
RenderScale.Default = Dynamic(0.7, 1.4, start 1.0, 4.6 ms GPU target) or
RenderScale.Fixed(s), LateLatch 5.5 ms, LensCorrection, Reproject,
RecentreOnPutOn, HoldToStraighten, StraightenOnReturn), PositionTracking,
Controllers, ControllerUse (Tracked, the default: each controller aligned by
its menu tap, the cameras tracking its LEDs and judging the tap, its parked
picture and camera GHOST always shown meanwhile; InputsOnly: buttons, sticks,
trackpad and trigger from the moment it connects - no alignment, no pose, no
pointer ray, nothing drawn, no REALIGN; the rule: no alignment at all, or
alignment WITH the ghost controllers shown - never alignment without
ghosts, so there is no option for it), TapHeadingFromCameras,
CalibratedEyeHeight (1.6 m), DisplayMode/DisplayHz (null:
the profile's), QueueBytes, OutputFolder (null: a per-user folder), Record,
Loading (LoadingOptions; null: no loading display at the start),
InterfaceFont (a Font: the library's own text in it from the FIRST frame -
the loading display's line too; null: the dot font until vr.InterfaceFont is
set).

LOADING DISPLAY (vr.Loading; SessionLoading, LoadingOptions, LoadingState)
--------------------------------------------------------------------------
While the application loads, the library shows a calm field of one colour
(LoadingOptions.Color, LINEAR rgb) and one short line (ShowText, Text default
"LOADING...", TextColor sRGB) in the library's own font, world-locked and
following the gaze lazily; FadeIn 0.3 s, FadeOut 0.5 s (0: at once; the
session's first frame is always covered at once). Begin / End / EndWhenReady
are COMMANDS ordered with the caller's other commands: everything sent after
Begin loads under it; EndWhenReady waits for everything sent before it
(models made or failed, levels of detail made, waiting instance changes).
While it is up: the world is NOT drawn, models load UNPACED, commands apply
for up to 50 ms a frame, the activation flow waits (a menu tap aligns
nothing), the hold-MENU menu cannot open, the render scale is held. Then it
WARMS: the whole world drawn unseen for at least 3 frames headless / 60 live
(the scene's fade held off; every attached 2D drawing redrawn) until a quiet
frame and 20 frames on time (at most 270), so nothing stalls on first use;
then it fades out. Events (raised by DispatchEvents): Ready (fade-out
starts), Ended (gone); VrEventKind.LoadingReady/LoadingEnded;
FrameInput.LoadingDisplayUp. State: Phase (Idle, FadingIn, Loading, Warming,
FadingOut), Cover, EndRequested, Elapsed, Models/ModelsDone,
InstancesWaiting, LodsWaiting, WarmFrames, WarmPipelines, MissedWhileUp,
Completed, LastDuration.
  var vr = VrSession.Open(profile, new SessionOptions { Loading = new LoadingOptions() });
  /* load and place everything */  vr.Loading.EndWhenReady();
  // level change on a white fade: hold the white while the next level loads
  vr.Loading.Begin(new LoadingOptions { Color = white, ShowText = false, FadeIn = TimeSpan.Zero });
PITFALLS: build the world (instances, panels, look) BEFORE EndWhenReady, or it
is built after the display and its first frames stall; hold your game's
logic while LoadingDisplayUp (the forest game holds until Ready); a
garbage collection of the load's garbage seconds later steals the render
thread's CPU - collect under the display.
HeadlessOptions (class): Gpu (false), GpuTiming, EyeSize (null: the
profile's), RenderScale (0.7), FrameRate (90), Optics (Synthetic | Profile),
Base (SessionOptions).

FrameInput (class, one per display frame): Frame, Time (s since open), Dt,
HeadRoom / Head (world), HeadPositionTracked, Worn, Hands (2) / Hand(Hand),
LensSeparationMm (NaN until the dial reports), EyeSeparationMm, PlaySpace,
Locomotion (LocomotionStep: Moved, Turned, SpeedFraction), MenuOpen,
MenuHighlighted (int?), Realigning, Headless, RenderScale, RenderSize,
EventsPending.
HandInput (struct): Hand, Status (Absent, Calibrating, Parked, Ready),
HasPose, PoseRoom, Pose (world; for a PARKED controller its parking place),
PositionTracked, Trigger, Grip (0..1), Thumbstick (x right, y forward),
Trackpad + TrackpadTouched, Buttons (ControllerButtons flags: Menu, System,
Grip, ThumbstickClick, TrackpadClick, TrackpadTouch, Pairing), Held(button),
MenuHoldProgress (-1 none), BatteryPercent (-1 unknown), Silent.
Only a READY hand follows the physical controller. A parked controller's
camera "ghost" is never exposed (the library draws it).

Pose (struct): Orientation (Quaternion), Position (Vector3), Forward (-Z),
Mul, Inverse, TransformPoint, Identity. Axes: +X right/east, +Y up, -Z
forward/north; metres, radians; headings positive to the LEFT, 0 = -Z.
ROOM coordinates: origin where the head was at the last recentre (eyes at
about y = 0); WORLD = PlaySpace applied to room (PlaySpace: Yaw, Offset,
EyeHeight, Altitude, Origin, PoseToWorld, PointToWorld, PointToRoom,
HeadingOf, WrapAngle): world = rotate(Yaw) * room + Offset + (0, Altitude, 0);
Offset.Y is the calibrated eye height above the play space's floor, Origin is
Offset lifted by the Altitude.

VrEvent (struct): Kind (VrEventKind), Hand (Hand?), Handle, Frame, Time,
Int0, Int1, Float0, Float1, Text. Kinds: Recentred, Aligned, AlignFailed,
TapRefused (Text = short hint), Straightened / StraightenedOnReturn (Float0 =
radians), PutOn, TakenOff, VolumeUp, VolumeDown (the application decides what
the headset's volume buttons do), ControllerNotice, ControllerConnected,
ControllerLost, HeadPositionLost, HeadPositionRegained, MenuOpened,
MenuMoved (Int0 = entry id), MenuClosed, MenuChosen (Int0 = entry id),
RealignStarted, RealignFinished, ClipFinished (Handle = the instance, Int0
= the animation state, Int1 = the clip), ResourceReady (Handle),
ResourceFailed (Handle, Text = why), DrawingCue (Handle = the drawing; Int0
0 entered, 1 left, 2 a playback ended), GraphicsError (Text), Log (Int0
level, Text), Stopping (Text = why the native side ends the session),
LoadingReady, LoadingEnded (see LOADING DISPLAY).

Panel (sealed class, IDisposable): a flat textured picture in the world.
  vr.Panels.Create(PanelPlacement) -> Panel   hidden until it has pixels
  void SetPixels(ReadOnlySpan<byte> rgba, int width, int height,
                 PixelRect? dirty = null, int stride = 0)
      RGBA8, sRGB colour, STRAIGHT alpha, rows TOP first; with dirty, rgba
      holds only that rectangle; a new size makes a new texture
  PanelPlacement Placement { set; } / bool Visible / bool IsReady / Dispose()
PanelPlacement (struct): Anchor (World, Head, LeftHand, RightHand,
FollowGaze), Pose (relative to the anchor; the picture faces +Z), Size
(metres), Layer (Scene | Overlay); helpers WorldFacing(center, facing, size),
Head(distance, down, size), FollowGaze(distance, down, size, slack, turnRate)
(turns lazily: only when the gaze is more than slack away), Overlay().

THE MENU AND THE ACTIVATION FLOW are drawn and run by the native library.
Holding a controller's MENU button (about 2 s, a ring fills) opens the menu;
the stick or a controller's ray highlights, the trigger chooses, a tap or
another hold closes. MenuEntry.Resume / .Realign / .Recentre (ids -1, -2,
-3) act by themselves; new MenuEntry(id >= 0, "LABEL") are the
application's: choosing one arrives as MenuChosen with that id. Every
opening, move, choice and close is an event: pause the world while
FrameInput.MenuOpen. Default title "MENU". New controllers are PARKED until
the wearer taps their MENU button where their picture is shown; the library
shows the arrows, ghosts, hints and connection-lost messages.

WalkArea (class): Bounds (WalkBounds.None / Square(halfSize) /
Circle(radius)), Colliders (WalkCollider(Vector2 centre x/z, radius)), Grid
(WalkGrid(origin, cell, columns, rows) with Block(point)), BodyRadius (0.25).
Applied natively at every locomotion step; walking is suspended while the
menu is open or a REALIGN waits.

PLAY SPACE ALTITUDE (vr.PlaySpace.Altitude, PlaySpace.Altitude): how far the
play space's floor is above the world floor (y = 0), metres - 0 on the ground,
positive in the air (flying, a lift, a balcony), negative below; -10 000 to
10 000 (outside, or not finite: VrException InvalidArgument). Setting it is a
command that changes ONLY the height, applied AT ONCE in the frame it reaches:
  * native walking in the same frame (x and z only) is never undone - do NOT
    fly by sending PlaySpace.Set every frame, which overwrites walking;
  * a recentre (RECENTRE, both Windows buttons, putting the headset on,
    Recentre()) re-calibrates the eye height and KEEPS the altitude;
    PlaceHead keeps it; Set(space) sets space.Altitude too (a play space read
    from a frame round-trips; PlaySpace.AtOrigin(h) puts the wearer on the
    ground);
  * everything placed relative to the wearer comes along at once: the head,
    the controllers and their ghosts, the activation plate and the hold ring,
    an open menu, the loading display's line, Head-anchored and FollowGaze
    panels (their smoothed height is kept above the play space's floor).
    World panels, instances and the ground stay where they are;
  * the walk area does not change with it: an application that lets obstacles
    below the feet stop blocking sends the walk area that applies (only when
    the set changes);
  * the fog and the drawing distance do not change with it;
  * reading it returns the value the application set last (nothing else
    changes it); FrameInput.PlaySpace.Altitude is what a frame was drawn at.
Smooth it in the application (set it every update with an eased speed). For a
fast drop, ask for the comfort vignette with vr.Scene.Vignette (0..1; the
library draws the larger of it and locomotion's own).
  // each update: rise while the left grip button is held, 2 m/s, up to 40 m
  if (input.Hand(Hand.Left).Held(ControllerButtons.Grip))
      vr.PlaySpace.Altitude = MathF.Min(vr.PlaySpace.Altitude + 2f * input.Dt, 40f);

VrException (class): Status (VrStatus: InvalidArgument, InvalidHandle,
WrongState, NotFound, Device, Profile, Gpu, Unsupported, BufferTooSmall,
AbiMismatch, QueueFull, Internal) and the native explanation as Message.

VrNative (static): AbiVersion, BuildInfo, SetLogLevel(0 error .. 4 trace).

HeadsetProfile.Validate() -> ProfileValidation (Summary, Warnings): the
native library's full validation without opening anything; throws
VrException (Profile) with the JSON path of the problem.

SamsungOdysseyProfile (CodeBrix.WebGpu.VR.SamsungOdyssey) - static class
-----------------------------------------------------------------------
  const string FileName = "samsung-hmd-odyssey.profile.json"
  static string Json             the embedded profile, exactly as shipped
  static HeadsetProfile Load()   HeadsetProfile.FromJson(Json)

The profile is complete (schemaVersion 1): id "samsung-hmd-odyssey", name
"Samsung HMD Odyssey", protocolFamily "wmr", status "supported"; among its
facts the headset's control device (USB 04e8:7310) and sensor device (USB
045e:0659), the controllers (Bluetooth 045e:065d, and the generic Windows
Mixed Reality controller 045e:065b), the display's EDID (SEC 144a) and
native mode (2880 x 1600 at 90 Hz), and the tracking defaults measured for
this model. The headset's own calibration is not in it: the native library
reads it from the device. The same document ships as a plain file,
profiles/samsung-hmd-odyssey.profile.json, in the package.

SamsungOdysseyUdevRules (CodeBrix.WebGpu.VR.SamsungOdyssey) - static class
-------------------------------------------------------------------------
  const string RulesFileName         = "70-odyssey-hmd.rules"
  const string InstallScriptFileName = "install-udev-rules.sh"
  const string SystemRulesDirectory  = "/etc/udev/rules.d"
  static string RulesText            the rules file, exactly as shipped
                                     (generated from the profile's device
                                     identifiers)
  static string InstallScriptText    the install script (its comments explain
                                     every rule and the controller pairing)
  static string WriteTo(string directory)
      Writes both files into the folder (created if needed; existing files
      replaced; UTF-8 without BOM, LF line endings). On Linux and macOS the
      script is made executable. Returns the full path of the rules file.
      Throws ArgumentNullException / ArgumentException for a null / blank
      folder, IOException or UnauthorizedAccessException when writing fails.
      It does NOT install anything.

LinuxX64Runtime (CodeBrix.WebGpu.VR.LinuxX64) - static class
------------------------------------------------------------
  const string RuntimeIdentifier            = "linux-x64"
  const string NativeLibraryFileName        = "libcodebrix_hmd.so"
  const string NativeLibraryLicenseFileName = "LICENSE-CodeBrixHmd.txt"

GRAPHICS API REFERENCE (namespace CodeBrix.WebGpu.VR.Graphics, package Core)
============================================================================
The shape follows CodeBrix.WebGpu.Graphics (same type and member names): code
written for it ports by changing namespaces and DELETING its frame loop (no
camera, no Begin/Draw/End, no AnimationPlayer.Update, no render passes). Every
setter and mutating call is a COMMAND applied between two frames (with the
rest of its vr.Batch()); reading back a value the application wrote returns it
at once; values only the native side computes (animation playheads and
weights, poses, bounds) come from the LAST PUBLISHED FRAME. Every resource is a
handle (GraphicsResource: Handle, Label, IsDisposed, Dispose()) that stays in
the scene until disposed or the session closes - there are no finalizers, so a
forgotten reference never makes anything disappear.

GraphicsContext (vr.Graphics) - the factory
--------------------------------------------
  Model LoadModel(string path, ModelLoadOptions options = null)
  Model LoadModel(Stream stream, string baseDirectory = null, ModelLoadOptions options = null)
      Runs on the CALLING thread (use a Task for big files): glTF read with
      CodeBrix.Graphics3D.Gltf2 (validation, then a retry without it whose
      message becomes a warning), textures decoded with CodeBrix.Imaging. The
      returned Model is complete in C# at once; the native side uploads it on a
      loading thread (Model.IsReady). InvalidDataException for a bad file.
  IReadOnlyList<Model> LoadModels(IReadOnlyList<string> paths, ModelLoadOptions o = null)
      Several models in one go; shared texture files are decoded, sent and
      kept ONCE (a tree and its _distant twin, a set of props).
  Mesh CreateMesh(MeshData data, string label = null)
  Mesh CreateMesh(ReadOnlySpan<MeshVertex> vertices, ReadOnlySpan<uint> indices, string label = null)
  LitMaterial CreateMaterial(Color4 baseColor, GpuTexture texture = null,
      bool doubleSided = false, string label = null, SamplerDescription sampler = null)
  GpuTexture CreateTextureFromRgba(ReadOnlySpan<byte> rgba, int width, int height,
      TextureColorSpace colorSpace = Srgb, bool mipmaps = true, string label = null, int stride = 0)
  GpuTexture CreateTextureFromFile / FromStream / FromEncoded / FromImage(..., TextureLoadOptions o = null)
      (TextureLoadOptions.Data = linear data for normal/ARM maps; MaxSize halves an
      encoded image until its larger side fits, as ModelLoadOptions.MaxTextureSize does)
  Ground CreateGround(GroundSettings settings)
  TextTexture CreateTextTexture(Font font, string text, float size, TextTextureOptions o = null)
  TextTexture CreateParagraphTexture(Font font, Paragraph paragraph, TextTextureOptions o = null)

ModelLoadOptions: LoadTextures, Mipmaps, ColorTexturesSrgb, GenerateTangents,
DecodeTexturesInParallel, MaxTextureSize, Validation (ModelValidation),
TextureCache (ModelTextureCache: decoded pixels shared between loads), Label,
KeepCpuData (default true: Model.Vertices/Indices/SkinVertices stay),
SimplifyCell (metres, 0 off: the loaded model is the simplified one),
UploadPace (new UploadPace(bytesPerStep, pause); null = at once;
UploadPace.Gentle = 4 MiB / 50 ms).

Model (sealed) - CPU data plus the native model
-----------------------------------------------
  Name, SourcePath, Meshes, Materials, DefaultMaterial, Nodes, RootNodes,
  Skins, Animations, Textures (GpuTexture with Handle 0: inside the model),
  Samplers, VertexCount, IndexCount, TriangleCount, BoundsMin/Max/Center,
  CullingBoundsMin/Max, Warnings, HasBlendedParts, HasOpaqueParts,
  AnimationNames, NodeNames, AnimatedNodes, FindAnimation(name),
  FindNode(name), Vertices/Indices/SkinVertices (ReadOnlyMemory),
  RestNodeMatrices (model-space rest pose of every node)
  bool IsReady / IsFailed      native upload finished / failed
                               (VrEventKind.ResourceReady / ResourceFailed)
  ModelInstance CreateInstance() / CreateInstance(Matrix4x4 world)
  Model CreateSimplified(float cellSize)        vertex clustering, a new model
  void SetMaterialTextureTransform(int material, ModelTextureKind kind, Matrix3x2 t)
  void SetMaterialTexture(int material, ModelTextureKind kind, GpuTexture t)
                               for every instance; null = the model's own
  Dispose()                     the model and ALL its instances go
Model materials' factors are read-only (they went to the native side in the
blob); their textures and texture transforms can be replaced.

ModelInstance (sealed, IDisposable) - in the scene from creation to Dispose
-----------------------------------------------------------------------------
  Model, World (Matrix4x4), Visible, Tint (Vector3), Alpha, Highlight
  (Vector3, linear light added: the "in reach" glow), EmissiveStrength
  (multiplies its materials' emission), NeverCull, CastsShadows,
  ReceivesShadows (default true), Anchor
  (InstanceAnchor.World / Head / LeftHand / RightHand: World then relative to
  it, no frame of lag), PublishPose
  Animation (AnimationPlayer, made on first use), HasAnimationPlayer
  SetNodeVisible(node, bool) / SetNodeVisibleNamed(name, bool) / ShowAllNodes()
  IsNodeVisible(node), HasHiddenNodes
  SetLocalTransform(node, in NodeTransform)   a POSE OVERRIDE: replaces the
                                              clips' value every frame until
  ClearPoseOverride(node) / ResetPose()       cleared
  BeginPoseEdit() -> ModelPoseEdit (ref struct, using): changed nodes become
                                              overrides at its end
  NodeMatrices, LocalTransforms, GetLocalTransform(node), PoseVersion,
  GetNodeWorldMatrix(node) / GetNodeWorldMatrixNamed(name)
      from the last published pose; the FIRST read turns PublishPose on and
      returns the rest pose until the next frame
  WorldBounds    (Vector3 Min, Vector3 Max)? culling bounds as last applied
  SetMorphWeight(s) / GetMorphWeights   REPLACE the clips' weights of that
                                        node until ResetPose()

LodInstance (sealed, IDisposable), LodLevel, LodState, LodStateKind
-------------------------------------------------------------------
  new LodInstance(Matrix4x4 world, IEnumerable<LodLevel> levels)
  new LodLevel(ModelInstance instance, float maxDistance)   most detailed first
  vr.Scene.Add(lod)      REQUIRED: only then is it drawn (its levels'
                         instances are then drawn only through it)
  World, FadeBand (fraction of each switch distance; default 0.1: the levels
  CROSS-FADE with complementary dither patterns; 0 = hard switches),
  Hysteresis (a FRACTION; natively that fraction of the first switch distance
  in metres), NeverCull, SetMaxDistance(level, d), Select(position) (pure
  maths), State (what the last FRAME drew: NotDrawn, Culled, BeyondCutOff,
  Level, Fading with Progress), StateFrame, IsInScene, Handle, Dispose()
  The FIRST level's first instance stands for the whole: play clips, set the
  look and visibility on THAT instance. Make the LodInstance in the same batch
  as its instances (or play the clips after Scene.Add).

AnimationPlayer (instance.Animation) and AnimationState
-------------------------------------------------------
  AnimationState Play(int clip | string name, AnimationLoopMode loop = Loop,
      float speed = 1, float startTime = 0, int layer = 0)    replaces the layer
  AnimationState CrossFade(clip, float duration, loop, speed, startTime, layer)
  AnimationState Blend(clip, float weight, loop, speed, startTime, layer)
  Stop() / Stop(int layer) / Stop(AnimationState state)
  Speed, Paused, SetMaxStates(1..8) / GetMaxStates(), IsPlaying, StateCount,
  GetState(i), FindState(clip)
  Action<AnimationState> ClipFinished   raised by vr.DispatchEvents() on the
                                        calling thread (never a native thread)
  AnimationState: Clip, ClipIndex, Name, Duration, LoopMode, Layer;
  commands Speed, Paused, Time / NormalizedTime (setters seek),
  FadeTo(weight, duration, stopWhenZero), Stop(); published Time,
  NormalizedTime, Weight, IsFading, IsActive, LoopCount, IsFinished,
  FinishedThisUpdate, LoopedThisUpdate.
  Clips advance by the native clock (one frame = 1/90 s in headless steps).
  There is NO Update/Evaluate/UpdateAll. Clips played before the model is
  ready start in the frame it becomes ready.

Scene (vr.Scene) - the scene's look and placed meshes
-----------------------------------------------------
  SceneLighting Lighting        assigning SENDS it; after mutating the object
  void ApplyLighting()          call this (or assign again)
     SceneLighting: LightDirection (the way the light travels), LightColor,
     LightIntensity, AmbientColor (sky), AmbientGroundColor (null = same),
     Exposure, Ambient (Hemisphere default; Environment once Environment is
     set), AdditionalLights (up to 7, each takes a local-light place),
     LocalLights (PointLight, SpotLight; 16 shaded at once, chosen by
     importance), SunShadows (Enabled, MapSize, RegionMin/Max - the box
     shadowed, default +-10 m: use SunShadowSettings.Covering(min, max) -,
     Softness, Strength, Cascades: 1 = one map over the region, 2-4 follow
     both eyes out to CascadeReach, CascadeSplitWeight, CascadeBlend),
     SpotShadows (MapSize, Softness, Strength), Environment (EnvironmentMap),
     EnvironmentIntensity, EnvironmentRotation, AmbientUp (the hemisphere's up)
     COSTS (both eyes, Intel UHD 770): 4 local lights ~1.7 ms, 16 ~6.4 ms; sun
     shadows ~1.8 ms in a simple scene, ~7.7 ms in a dense forest at the
     defaults (~2.7 ms with 2 cascades, 1024, hard, 20 m)
  SkySettings Sky       Mode (Gradient, Environment = skybox of Environment,
                        None), Zenith, Horizon (null = the fog colour),
                        SunDisc, Environment, Blur, Intensity, Rotation
  Fog Fog               Color (also the horizon and clear colour), Start, End,
                        MaxAmount; null = no fog
  Ground Ground         a Ground from vr.Graphics.CreateGround; switching
                        costs nothing; null = none
  FadeSettings Fade     Color, Amount (1: only the colour); null = none
  ToneMapping ToneMapping   Operator (AcesNarkowicz default, AcesFitted,
                            KhronosPbrNeutral, Reinhard, Clamp), Exposure, Hdr
                            (the HDR path: ~0.8 ms)
  BloomSettings Bloom   null = off; on puts the scene on the HDR path (~3.8 ms)
  EnvironmentMap WaterReflectionEnvironment
  RenderQuality Quality DrawDistance, AnimationDistance, LodDistanceScale,
                        NormalMaps, Specular, DepthPrepass, FrustumCulling,
                        HiddenAreaMask (default true)
  float Vignette        manual comfort vignette 0..1
  MeshInstance CreateMeshInstance(Mesh mesh, LitMaterial material, Matrix4x4 world)
      MeshInstance: World, Visible, Material, Anchor, Dispose()
  void Add(LodInstance lod) / Add(GlowLayer) / Add(ParticleSystem) /
       Add(WaterSurface)   (glows and particles are in the scene from creation:
                           Add only makes them visible; a water surface is
                           made by Add, changed by its Commit())
  RayHit RayCast(Ray ray, RayTargets targets = Panels | Instances)
      PanelHit (Panel, Pixel) or InstanceHit (Instance: ModelInstance,
      MeshInstance, or a LodInstance's first-level instance), Point,
      Distance; null = nothing. Instances by their BOUNDS; against the last
      drawn frame; the FIRST call of a session returns null (it switches the
      publication on)
  Getters return what was set, or null before (the session's default look:
  a grey-blue sky, light fog, an endless grey ground).
  THE FADE covers the scene, the panels and the controllers in the hand, not
  the parked controllers, the activation plate or the menu.

Effects, environments, water, sprites (vr.Graphics factories)
------------------------------------------------------------
  EnvironmentMap CreateEnvironment(path | Stream | FloatImage | Image,
      EnvironmentOptions)  .hdr decoded in C#; baked on the GPU (make it at
      the start: tens of ms); CreateProceduralSky(ProceduralSkyOptions);
      DefaultEnvironment
  GlowLayer CreateGlowLayer(): Begin(), Add(Glow) / AddOriented(Glow,
      GlowFacing) / AddAll, End() (sent; drawn until the next End),
      NearFade, Blend, Capacity, Visible (~0.3 ms for 43 glows)
  ParticleSystem CreateParticleSystem(ParticleSystemOptions): Emitter,
      Settings, Stretch, Lit, Visible, Texture, AddEmitter/RemoveEmitter/
      GetEmitter (changes to a got emitter are sent by Commit()), Burst,
      BurstFrom, Reset(); SpawnedCount, SimulatedTime, AliveAtMost (last
      frame). Simulated once a frame on the GPU (~0.5 ms for 4 systems)
  AnimatedTexture CreateAnimatedTexture(path | Stream | Image | frames,
      AnimatedTextureOptions): LoopMode, Restart(); shown on panels and in
      sprite batches; frames follow the native clock
  SpriteBatch CreateSpriteBatch(): Begin(Panel, transform, blendPreset),
      Draw/Fill/DrawText(Font from bytes, not the dot font)..., End() draws
      into the panel's picture (CanvasSize; default 1000 px per metre)
  Panel.SetTexture(GpuTexture | AnimatedTexture | TextTexture)
  WaveField CreateWaveField(WaveFieldOptions): Drop, SetWake, SetRain,
      StirPress/Move/Release, SetWaveSpeed, SetDamping, SetEdge, SetMask,
      Reset(); SimulatedTime, StepsTaken (last frame)
  WaterMask CreateWaterMask(WaterCoverage)
  WaterSurface { Center, Size, Grid, Field (WaterField.Of(waveField)),
      OpenWaves, Detail, Look, Mask, Flow }: vr.Scene.Add(surface),
      surface.Commit() after changes, Dispose(). WATER IS THE MOST EXPENSIVE
      FEATURE: a large pond with the default look ~20.6 ms for both eyes on
      the development GPU (screen-space reflections ~13 ms, caustics ~2 ms);
      Look.ScreenReflections = false (and Caustics = null) brings it to
      ~5.4 ms. While water is drawn every eye is two passes (no multiview).

Meshes, materials, textures, grounds
------------------------------------
  MeshData(MeshVertex[] vertices, uint[] indices), MeshShapes.Cube/Box/
  Plane/Sphere/..., MeshVertex (position, normal, uv, colour; 48 bytes)
  LitMaterial: BaseColor, Shininess, SpecularStrength, Unlit, AlphaMode
  (MaterialAlphaMode Auto/Opaque/Mask/Blend), AlphaCutoff, TextureTransform,
  BaseColorTexture, DoubleSided, IsTranslucent (setters are commands)
  GpuTexture: Width, Height, Format, MipLevelCount, ColorSpace, IsReady,
  IsModelTexture, Update(PixelRect? region, ReadOnlySpan<byte> rgba)
  GroundSettings: Center (x, z), Size (0 = endless), Height, Primary,
  Secondary (patches), PatchSize; GroundMaterial: BaseColor (sRGB), Normal
  (OpenGL convention), Arm (occlusion/roughness/metallic), TileSize, Tint

Fonts and text (namespace CodeBrix.WebGpu.VR.Graphics.Text)
-----------------------------------------------------------
  Font.FromBytes(byte[]) / FromCollection(bytes, index) / FromStream / FromFile
      process-wide; the application hands the font's BYTES (never a system
      font). Font.BuiltInDot is the 5 x 7 dot font (panels only).
  VARIABLE FONTS: Font.FromBytes(bytes, params FontVariation[]) /
      FromCollection(bytes, index, ...) / FromFile(path, ...) make the font
      AT THAT LOCATION of its design space (CodeBrix.Imaging.Fonts.
      FontVariation: Weight(900), new FontVariation("ROND", 100), ...; the
      other axes at their defaults): shaping, advances, outlines, the drawn
      glyphs and the metrics all follow it; one location per font object.
      Font.VariationAxes (FontAxis: Tag, MinValue, DefaultValue, MaxValue,
      IsHidden), Font.Variations. An axis the font lacks (the message lists
      its axes), a value out of range, an axis twice, or any variation on a
      font that is not variable -> InvalidDataException.
  vr.InterfaceFont = font: the library's OWN text (activation plate, refusal
      hints, connection messages, menu, hold ring, loading line) in it; the
      plate keeps its letter size (2.4 deg; shrunk to at most 3/4 where the
      font's text is wider than the dot font's), menu entries fitted by
      measuring. null: the dot font.
  FamilyName, UnitsPerEm, GlyphCount, GetMetrics(size), GlyphForChar,
  HasChar, MissingCharacters(text), GlyphAdvance(glyph, size),
  GetGlyphOutline(glyph), ShapeText(text, size, ShapingOptions),
  MeasureText(text, size, ShapingOptions) -> TextMetrics,
  LayoutParagraph(text, size, ParagraphOptions) -> Paragraph,
  FitParagraph(text, minSize, maxSize, ParagraphOptions) -> ParagraphFit
  All answered by the native engine that also DRAWS the text, so what is
  measured is what is drawn. Text indices are UTF-16 indices of your string.
  TextTexture: Texture (GpuTexture), Origin, Paragraph, Width, Height,
  DestinationAt(position, scale), Dispose()

TextPanel (namespace CodeBrix.WebGpu.VR) and Panel.SetText
----------------------------------------------------------
  panel.SetText(new TextPanel { Text, Font (null = dot font), LetterHeight
  (pixels of a CAPITAL letter, default 28), Color, PlateColor (sRGB, straight
  alpha), CornerRadius, Padding, Align, LineSpacing, FlashRate (Hz),
  FixedWidth, FixedHeight (0 = fit the text) })
  The picture is drawn when SetText is called; the panel's size in metres is
  its placement's.

2D DRAWINGS (namespace CodeBrix.WebGpu.VR.Animation) on panels
--------------------------------------------------------------
  PORTING: the drawing API of CodeBrix.Imaging.Drawing with the same type and
  member names: change the namespaces (CodeBrix.Imaging.Drawing.X ->
  CodeBrix.WebGpu.VR.Animation.X; DrawingSession is in
  CodeBrix.WebGpu.VR.Animation, keyframes in ...Animation.Animation).
  NOT THERE: Render and every canvas member, DrawingPlane and the plane types
  (masks and maps come back as float arrays), Func<double,T>/Action<double>
  bindings (bind keyframe tracks instead), custom DrawingShape subclasses,
  Lottie draw lists, the C# SVG parser types, KeyframePlayer drawing
  (RenderFrame into a LivePicture shown by an image shape instead).
  panel.Attach(DrawingSession s, int pixelWidth = 0, int pixelHeight = 0,
               SessionRenderOptions options = null)
      Shows s on the panel, drawn natively into a texture of that size (0: 1024
      on the panel's longer side, the other by its aspect; at most 4096). The
      description crosses now; pictures, SVG/Lottie documents and stroke sets
      cross once each, by handle. Replaces what the panel showed.
  panel.AttachWipe(first, second, SessionWipe wipe, w, h, o1, o2)
      A wipe between two drawings (each at its own clock); call again with a
      new Progress to move it (each call draws once).
  panel.Detach(); panel.Drawing / WipeDrawing / DrawingPixelWidth / Height;
  panel.DrawingClock (DrawingClockState: Time, IsPlayback, IsPlaying,
  IsAtEnd, Frame, Redraws); event panel.DrawingCue (DrawingCueEventArgs:
  Session, Kind Entered / Left / PlaybackEnded, Cue, SessionTime).
  COMMITS: session.Commit() sends the whole description; after
  DrawingChanged the description is sent at the end of the outermost
  vr.Batch(), before a headless Step and in vr.DispatchEvents(). Setting
  session.Time sends the time only (cheap).
  CLOCK: session.Time (fixed), or session.Playback = new PlaybackController(..):
  its Play / Pause / Seek / Step / Restart / Speed / IsLooping / MaxStep are
  sent as they happen and the clock runs natively by the frame time; its Time
  follows the native clock at each vr.DispatchEvents(). Do NOT also call
  Advance in C#.
  LIVE PICTURES: new LivePicture(w, h); draw live.ImageSource; Write /
  WriteRegion change the panel without a new description.
  SVG: svg.Load(path) also reads the separate SVG documents its <image>
  elements name (relative to the file, as CodeBrix.Imaging.Drawing reads them;
  file: only, never the network); they cross with it and draw as nested
  pictures. From a stream or markup only absolute file: hrefs are read.
  NATIVE SERVICES (synchronous, need the native library): text measuring,
  shaping and layout (FontRegistry.MeasureText, TextLayoutEngine.Layout,
  TextLayoutResult members), missing characters, PathGeometry Combine /
  CombineAll / Simplify / ToStrokeOutline / Inflate, SVG facts and
  animations, Lottie warnings, DetailMap.FromPictureEdges, ownership maps;
  ExportPixels / ExportPng / ExportMask WAIT for the GPU (the library's own
  device: an export never touches a frame).
  UNITS AND COLOURS: calibrated units, y down, degrees clockwise, sRGB
  straight alpha. Translucent colours composite in LINEAR light natively
  (brighter over dark, paler over light than the CPU library).
  A PANEL'S LOOK (SessionRenderOptions) is carried whole - paints (dashed
  lines too), blends, authored layers, refraction (water made from a LIVE
  picture follows the picture's writes).
  COST of a redraw (Intel UHD 770): a text panel 1024 x 576 ~0.9 ms GPU,
  2048 x 1152 ~3.4 ms; an animated drawing ~0.9 ms; Lottie ~3 ms and big
  stroke sets ~10 ms at 1024 x 1024. A still or paused drawing costs nothing
  per frame (SessionStatistics.DrawingsRendered = 0).

STEREO PANELS (a different picture per eye: depth behind / in front of a panel)
------------------------------------------------------------------------------
  FORM 1, TWO PICTURES: panel.SetStereoPixels(left, right, w, h, leftDirty =
      null, rightDirty = null, stride = 0) - RGBA as SetPixels, one per eye;
      panel.SetEyePixels(StereoEye.Left/Right, rgba, w, h, dirty) changes one
      eye. SetPixels (one picture) makes it mono again.
  FORM 2, TWO DRAWINGS: panel.AttachStereo(left, right, w = 0, h = 0, options
      = null, StereoClocks clocks = Together), or
      vr.Panels.CreateStereoPair(placement, left, right, ...) ->
      StereoPairPanel (Panel, Left, Right, SetTime / Play / Pause / Seek: both
      in the same frame). Each eye is redrawn only when ITS drawing changed.
      Together: the right drawing runs natively on the LEFT one's clock (drive
      the left; the right's own Time/Playback is ignored meanwhile). Wipes:
      panel.AttachStereoWipe(firstLeft, firstRight, secondLeft, secondRight,
      wipe, ...). panel.RightDrawing, RightWipeDrawing, RightDrawingClock.
  FORM 3, ONE DRAWING WITH DEPTH: panel.Attach(drawing, new
      StereoDrawingOptions { EyeSeparation = ..., ViewingDistance = ... }, w,
      h, options); panel.AttachWipe(first, second, wipe, stereo, ...). Drawn
      once per eye with the view stepped sideways: in the right eye a layer of
      parallax p lies p * EyeSeparation drawing units RIGHT of the left eye's
      = BEHIND the surface (parallax 0 on it, negative in front; a negative
      separation turns it round). Background, surface clear and overlays stay
      on the surface. PUT EACH PART ON ITS LAYER (session.ActiveLayer = layer:
      AddLayer does not make the new layer active - shapes drawn after it go to
      the first layer and take ITS depth). Default separation (null): 2 % of
      the calibrated width. LIMITS (all layers scaled together):
      MaximumDisparityDegrees (2 unless set; LimitDisparity = false switches
      it off) at the viewing distance (ViewingDistance, 0 = the panel's
      distance when drawn); ALWAYS nothing behind beyond the eye separation.
      StereoDrawingOptions.LargestSeparation(...) works it out;
      panel.StereoDrawingState (RequestedSeparation, AppliedSeparation,
      Limited, BehindDegrees, FrontDegrees, ViewingDistance, EyeSeparation,
      MetresPerUnit) says what the native side drew. Separation 0 = mono.
  panel.IsStereo, panel.StereoContent (None / Pictures / DrawingPair /
  DrawingWithDepth), panel.StereoDrawing.
  STILL TRUE on a stereo panel: placement, Visible, look options (both eyes
  alike), ray hits (the point on the SURFACE; form 3: of the drawing drawn
  without depth). SetText / SetTexture / SpriteBatch / SetPixels are one
  picture: they make the panel mono.
  COST: both stereo modes show them; an unchanged stereo panel costs nothing,
  a changed form 2/3 drawing two redraws (each about the mono figure); a mono
  panel costs what it did. A capture of one eye shows that eye's picture.
  REFUSED (ArgumentException, by name): a pair of one session (that is mono;
  use Attach, or StereoDrawingOptions for depth), a pair whose calibrated
  sizes differ, a stereo wipe without four different drawings;
  ArgumentOutOfRangeException: a separation that is not finite, a negative
  viewing distance, a largest disparity outside (0, 45]. Sample:
  samples/StereoPanels (its controllers give their inputs only).


COMPLETE EXAMPLES
=================

0. Open the headset, a panel, the menu, the frame loop

    using System;
    using System.Numerics;
    using CodeBrix.WebGpu.VR;
    using CodeBrix.WebGpu.VR.SamsungOdyssey;

    using VrSession vr = VrSession.Open(SamsungOdysseyProfile.Load(), new SessionOptions());
    byte[] rgba = new byte[256 * 64 * 4];      // fill with your picture
    Panel sign = vr.Panels.Create(PanelPlacement.Head(1.5f, 0.2f, new Vector2(0.8f, 0.2f)));
    sign.SetPixels(rgba, 256, 64);
    vr.Menu.Title = "GAME MENU";
    vr.Menu.SetEntries(MenuEntry.Resume, MenuEntry.Realign, MenuEntry.Recentre,
                       new MenuEntry(0, "RESTART"), new MenuEntry(1, "QUIT"));
    bool running = true;
    while (running)
    {
        if (!vr.TryWaitFrame(TimeSpan.FromMilliseconds(100), out FrameInput input)) continue;
        foreach (VrEvent e in vr.DrainEvents())
        {
            if (e.Kind == VrEventKind.MenuChosen && e.Int0 == 1) running = false;
        }
        if (input.MenuOpen) continue;             // world paused while the menu is open
        using (vr.Batch())
        {
            // this frame's changes, applied together
        }
    }

0b. A headless test (no headset, no GPU)

    using CodeBrix.WebGpu.VR;

    using VrSession vr = VrSession.OpenHeadless(new HeadlessOptions());
    var script = new ScriptedFrame();
    script.Right = ScriptedHand.ReadyAt(Pose.Identity);
    script.Volume = 1;                            // a headset volume-up press
    FrameInput input = vr.Step(script);
    // vr.DrainEvents() now holds a VrEventKind.VolumeUp

1. Load the Samsung HMD Odyssey profile and get the text to hand on

    using System;
    using CodeBrix.WebGpu.VR.Profiles;
    using CodeBrix.WebGpu.VR.SamsungOdyssey;

    HeadsetProfile profile = SamsungOdysseyProfile.Load();
    Console.WriteLine(profile);  // Samsung HMD Odyssey (protocol family wmr,
                                 // schema version 1)
    string document = profile.Json;  // pass on unchanged

2. Load a profile from a file and report a bad one

    using System;
    using System.IO;
    using CodeBrix.WebGpu.VR.Profiles;

    try
    {
        HeadsetProfile profile = HeadsetProfile.FromFile("my-headset.profile.json");
        Console.WriteLine("Loaded " + profile.Name);
    }
    catch (InvalidDataException ex)
    {
        Console.Error.WriteLine(ex.Message);
    }

3. Load a profile from a stream (e.g. an embedded resource of your own)

    using System.IO;
    using CodeBrix.WebGpu.VR.Profiles;

    using Stream stream = File.OpenRead("my-headset.profile.json");
    HeadsetProfile profile = HeadsetProfile.FromStream(stream);

4. Write the udev rules out and tell the user how to install them

    using System;
    using CodeBrix.WebGpu.VR.SamsungOdyssey;

    string rulesPath = SamsungOdysseyUdevRules.WriteTo("odyssey-udev");
    Console.WriteLine("Wrote " + rulesPath);
    Console.WriteLine("Install them with your administrator rights: "
        + "sh odyssey-udev/" + SamsungOdysseyUdevRules.InstallScriptFileName);

5. Check whether the rules are installed (a hint only - it proves nothing
   about whether udev has applied them to the connected devices)

    using System;
    using System.IO;
    using CodeBrix.WebGpu.VR.SamsungOdyssey;

    string installed = Path.Combine(SamsungOdysseyUdevRules.SystemRulesDirectory,
        SamsungOdysseyUdevRules.RulesFileName);
    if (!File.Exists(installed))
    {
        Console.Error.WriteLine("The headset's udev rules are not installed:");
        Console.Error.WriteLine(SamsungOdysseyUdevRules.RulesText);
    }


MINIMUM VIABLE PROJECT TEMPLATE
===============================
OdysseyCheck.csproj:

    <Project Sdk="Microsoft.NET.Sdk">
      <PropertyGroup>
        <OutputType>Exe</OutputType>
        <TargetFramework>net10.0</TargetFramework>
      </PropertyGroup>
      <ItemGroup>
        <PackageReference Include="CodeBrix.WebGpu.VR.Core.ApacheLicenseForever" Version="*" />
        <PackageReference Include="CodeBrix.WebGpu.VR.LinuxX64.ApacheLicenseForever" Version="*" />
        <PackageReference Include="CodeBrix.WebGpu.VR.SamsungOdyssey.ApacheLicenseForever" Version="*" />
      </ItemGroup>
    </Project>

(Replace Version="*" with the current versions.)

Program.cs:

    using System;
    using System.IO;
    using CodeBrix.WebGpu.VR.Profiles;
    using CodeBrix.WebGpu.VR.SamsungOdyssey;

    string installed = Path.Combine(SamsungOdysseyUdevRules.SystemRulesDirectory,
        SamsungOdysseyUdevRules.RulesFileName);
    if (!File.Exists(installed))
    {
        string rules = SamsungOdysseyUdevRules.WriteTo("odyssey-udev");
        Console.WriteLine("Install the udev rules first (needs your administrator "
            + "rights): sh odyssey-udev/" + SamsungOdysseyUdevRules.InstallScriptFileName);
        return;
    }

    HeadsetProfile profile = SamsungOdysseyProfile.Load();
    Console.WriteLine("Profile: " + profile);


PERFORMANCE TIPS
================
  * HeadsetProfile parses the document once, when it is created, and keeps
    only the text and the three identity fields. Load a profile once at
    start-up and keep the instance.
  * SamsungOdysseyProfile.Json and the udev texts are read from the assembly
    once, on first use, and cached.
  * The native library renders every frame by itself; the application's
    update runs whenever it likes. Group a frame's changes in one
    vr.Batch() so they appear together; do not call into the session in a
    tight loop without waiting for frames (TryWaitFrame).
  * Panel pictures are uploaded only when SetPixels is called; pass a dirty
    rectangle for small changes. Moving a panel costs no upload.
  * Load what a scene needs under the LOADING DISPLAY (vr.Loading.Begin /
    EndWhenReady, or SessionOptions.Loading at open): models load at full
    speed, first-use stalls happen unseen, and no refresh is missed while the
    world is shown. Loading during play instead: LoadModel decodes on the
    calling thread, so load big models on a Task and give them an UploadPace
    (4 MiB / 50 ms) so the native upload never costs a frame. Load a model and its distant twin with LoadModels so
    their textures are kept once.
  * Many instances of a few models and meshes are cheap: the native side
    draws them instanced, culled against both eyes, by distance band.
  * Keep RenderQuality.DrawDistance within the fog's End; use LodInstances
    for trees and draw distances for small things.
  * Reading a pose (NodeMatrices, GetNodeWorldMatrix) turns publication on
    for that instance and costs a copy every frame; read poses only where the
    game needs them.
  * Every effect costs nothing until used. The expensive ones on a modest GPU
    (Intel UHD 770, both eyes): water with its default look (~20 ms: turn
    Look.ScreenReflections off, ~5 ms), bloom (~4 ms), sun shadows in a dense
    forest (~8 ms at the defaults: use 2 cascades, 1024, Softness 1, a
    CascadeReach of ~20 m), many local lights (~0.4 ms each).
  * Keep MultiviewMode.Auto (the default): heavy scenes are drawn with both
    eyes in one pass where the GPU offers it.
  * 2D drawings are redrawn only in frames where they changed: bind keyframe
    tracks instead of changing elements every frame (each change of the
    description is a whole new description), keep panel textures small for
    busy animations (1024 on the long side or less), pause playbacks that
    are not seen.
  * ANIMATED 2D PANELS ON INTEGRATED GRAPHICS (measured on an Intel UHD 770,
    both eyes 90 Hz = 11.1 ms a frame, the scene itself already 4-5 ms): one
    redraw of an animated drawing costs about 0.9 ms at 1024 x 576 and
    3.2 ms at 2048 x 1152 (a text-heavy one 1.0-1.4 / 3.5-5.4 ms); a stereo
    panel of a pair or with depth redraws TWICE in each changed frame. Four
    animated panels at 1024 x 576 (five redraws a frame) took 5.1-5.6 ms of
    2D GPU time and about a third of the frames came late; one stereo panel
    with depth at 1024 x 576 took about 2.1 ms and a few frames a second came
    late.
    Standing close to animated panels so that they fill the view also misses
    refreshes regularly on such a GPU. So: one or two animated panels at a
    time, 768-1024 pixels on the long side, a lower redraw rate where it
    does not show (pause, or advance the clock in steps), and watch
    SessionStatistics.DrawingsGpuMs and MissedFrames.
  * Make environments, grounds and big textures at the start (a texture's mip
    chain is made on the calling thread; an environment is baked on the GPU
    in the frame its command is applied).


COMMON PITFALLS TO AVOID
========================
  * Headset or controllers "not found" / "permission denied" on Linux: the
    udev rules are not installed, or the headset was not replugged and the
    controllers not reconnected after installing them. Check the rules FIRST
    (see LINUX: THE UDEV RULES MUST BE INSTALLED FIRST). Do not install them
    yourself and do not run the application as root.
  * Controllers moving the desktop pointer: same cause - the rules' libinput
    lines are not in effect.
  * Reformatting the profile: never re-serialise or "pretty print" Json
    before handing it on; pass HeadsetProfile.Json exactly as it is.
  * Treating HeadsetProfile as a full validator: it checks only the identity
    fields. The native library validates the rest.
  * Editing a shipped profile to tune an application: a profile describes
    the headset MODEL. A user's own choices (eye separation, render scale,
    controller tracking tuning) belong in the user's settings, not in a copy
    of the profile.
  * JSON with comments or trailing commas: not accepted
    (InvalidDataException).
  * Expecting the udev files in the application's output folder: they are not
    copied there automatically; call SamsungOdysseyUdevRules.WriteTo.
  * Confusing the headset models: the profile is for the Samsung HMD Odyssey
    (2017), NOT the Odyssey+.
  * Opening two live sessions in one process: refused (one headset per
    process). Headless sessions are not limited.
  * Using a PARKED controller's pose for pointing or picking up: only
    HandStatus.Ready hands follow the hand; a parked one hangs at its
    parking place until its MENU tap.
  * Expecting thumbstick walking by default: Locomotion.Enabled is false
    until the application turns it on.
  * Changing the height with PlaySpace.Set every frame: it also sets X and Z
    and so undoes native walking; set PlaySpace.Altitude instead (only the
    height). Reading PlaySpace.Offset.Y as the head's height in the air: the
    altitude is apart (PlaySpace.Origin, or FrameInput.Head).
  * Drawing your own controllers or menu: the native library already draws
    the controllers, the activation prompts and the menu (switch parts off
    with vr.Activation.Show... if the application must).
  * Calling Step() on a live session, or expecting frames from a headless
    session without calling Step(): headless time advances only in Step().
  * Wrong pixel layout: panels take RGBA (not BGRA), straight (not
    premultiplied) alpha, rows top first.
  * Porting code from CodeBrix.WebGpu.Graphics with its frame loop: delete
    the camera, ModelRenderer.Begin/Draw/End, AnimationPlayer.Update and the
    render passes; set lighting/sky/fog ONCE on vr.Scene.
  * Expecting a LodInstance to draw without vr.Scene.Add(lod).
  * Playing clips on a LodInstance's second level: only the first level's
    first instance stands for the whole.
  * Expecting SceneLighting changes to show without assigning it again (or
    calling vr.Scene.ApplyLighting()).
  * Expecting ClipFinished without calling vr.DispatchEvents() (DrainEvents
    returns the events but raises no callbacks).
  * Using Font.BuiltInDot for measuring: it has no outlines
    (NotSupportedException); make a font from a TrueType/OpenType file's bytes.
  * Writing to a model's material: model materials are read-only.
  * Giving a model's texture (Model.Textures, Handle 0) to a material or a
    ground: refused; make a texture with CreateTexture*.


WHAT THIS PACKAGE DOES NOT DO
=============================
  * It does not install the udev rules or run anything with administrator
    rights.
  * It does not run on platforms other than Linux x64 (no Windows, macOS or
    Linux ARM64 platform package).
  * It does not support headsets other than the Samsung HMD Odyssey (2017)
    and its controllers.
  * It does not expose WebGPU to the application, and the application does
    not draw frames: rendering belongs to the native library.
  * It does not parse glTF or decode images natively: the managed side does
    both, through CodeBrix.Graphics3D.Gltf2 and CodeBrix.Imaging.
  * It plays no sound: the application plays its own (the events say when).


WORKING EXAMPLES ON GITHUB
==========================
Sessions, input, events, batches, panels, the menu, the activation flow,
locomotion (all headless):
  https://github.com/ellisnet/CodeBrix.WebGpu.VR/tree/main/tests/CodeBrix.WebGpu.VR.Core.Tests

Models, instances, levels of detail, animation (headless with a GPU):
  https://github.com/ellisnet/CodeBrix.WebGpu.VR/tree/main/tests/CodeBrix.WebGpu.VR.Core.Tests/Graphics

Headset profiles (load from text, file and stream; errors):
  https://github.com/ellisnet/CodeBrix.WebGpu.VR/blob/main/tests/CodeBrix.WebGpu.VR.Core.Tests/Profiles/HeadsetProfileTests.cs

The Samsung HMD Odyssey profile:
  https://github.com/ellisnet/CodeBrix.WebGpu.VR/blob/main/tests/CodeBrix.WebGpu.VR.SamsungOdyssey.Tests/SamsungOdysseyProfileTests.cs

The udev rules (text, writing them out):
  https://github.com/ellisnet/CodeBrix.WebGpu.VR/blob/main/tests/CodeBrix.WebGpu.VR.SamsungOdyssey.Tests/SamsungOdysseyUdevRulesTests.cs

2D drawings on panels, stereo panels, SVG and Lottie documents, the native
services (headless with a GPU):
  https://github.com/ellisnet/CodeBrix.WebGpu.VR/tree/main/tests/CodeBrix.WebGpu.VR.Animation.Tests

A complete game (models, sound through CodeBrix.Audio, the loading display,
the menu, locomotion), and the three forms of stereo panels, as runnable
applications:
  https://github.com/ellisnet/CodeBrix.WebGpu.VR/tree/main/samples/ForestGame
  https://github.com/ellisnet/CodeBrix.WebGpu.VR/tree/main/samples/StereoPanels


QUICK REFERENCE CARD
====================
--- FIRST, on Linux ---
udev rules:         installed by the USER (sudo) from the SamsungOdyssey
                    package: udev/70-odyssey-hmd.rules -> /etc/udev/rules.d/
                    then udevadm control --reload-rules; udevadm trigger;
                    replug headset; reconnect controllers
Write them out:     SamsungOdysseyUdevRules.WriteTo(folder)
Show them:          SamsungOdysseyUdevRules.RulesText

--- Session (using CodeBrix.WebGpu.VR) ---
Open:               VrSession.Open(profile, new SessionOptions())
Tests:              VrSession.OpenHeadless(new HeadlessOptions()); vr.Step(script)
Frame loop:         vr.TryWaitFrame(timeout, out FrameInput input); vr.DrainEvents()
Atomic changes:     using (vr.Batch()) { ... }
Panel:              vr.Panels.Create(PanelPlacement.Head(d, down, size)).SetPixels(rgba, w, h)
Menu:               vr.Menu.SetEntries(MenuEntry.Resume, ..., new MenuEntry(0, "X"))
Chosen:             VrEventKind.MenuChosen, Int0 = id
Walking:            vr.Locomotion.WalkArea = area; vr.Locomotion.Enabled = true
Flying:             vr.PlaySpace.Altitude = metres   (only the height; walking and recentres keep it)
Errors:             VrException.Status

--- Graphics (using CodeBrix.WebGpu.VR.Graphics) ---
Model:              Model m = vr.Graphics.LoadModel(path); m.IsReady
Instance:           ModelInstance i = m.CreateInstance(world); i.World = w; i.Dispose()
Animation:          i.Animation.Play("walk"); .CrossFade("run", 0.3f); vr.DispatchEvents()
LOD:                vr.Scene.Add(new LodInstance(world, new[] { new LodLevel(near, 15f), new LodLevel(far, 35f) }))
Mesh:               vr.Scene.CreateMeshInstance(vr.Graphics.CreateMesh(MeshShapes.Cube()), vr.Graphics.CreateMaterial(color), world)
Look:               vr.Scene.Lighting / Sky / Fog / Ground / Fade / ToneMapping / Quality
Text:               Font.FromFile(path); panel.SetText(new TextPanel { Text = "...", Font = font })

--- Loading, 2D drawings, stereo panels ---
Loading display:    new SessionOptions { Loading = new LoadingOptions() }; vr.Loading.Begin(); vr.Loading.EndWhenReady()
Library's own text: vr.InterfaceFont = font   (or SessionOptions.InterfaceFont)
2D drawing:         panel.Attach(drawingSession); drawingSession.Playback = new PlaybackController(seconds)
Stereo:             panel.SetStereoPixels(l, r, w, h); panel.AttachStereo(l, r); panel.Attach(d, new StereoDrawingOptions())

--- Profiles (using CodeBrix.WebGpu.VR.Profiles) ---
From text:          HeadsetProfile.FromJson(json)
From file:          HeadsetProfile.FromFile(path)
From stream:        HeadsetProfile.FromStream(stream)
Text to hand on:    profile.Json   (unchanged)
Identity:           profile.Name / profile.SchemaVersion / profile.ProtocolFamily
Bad document:       InvalidDataException

--- Samsung HMD Odyssey (using CodeBrix.WebGpu.VR.SamsungOdyssey) ---
Profile:            SamsungOdysseyProfile.Load() / SamsungOdysseyProfile.Json
Rules file name:    SamsungOdysseyUdevRules.RulesFileName

--- Linux x64 (using CodeBrix.WebGpu.VR.LinuxX64) ---
RID:                LinuxX64Runtime.RuntimeIdentifier
Native library:     LinuxX64Runtime.NativeLibraryFileName

Target: .NET 10 or later, Linux x64
License: Apache-2.0


================================================================================
END OF AGENT-README
