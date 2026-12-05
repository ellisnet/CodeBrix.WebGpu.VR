# CodeBrix.WebGpu.VR

Virtual reality for .NET applications: a managed library for the application, a native library that drives the headset and renders, and a profile package for each supported headset.
CodeBrix.WebGpu.VR is provided as .NET 10 libraries and the associated `CodeBrix.WebGpu.VR.Core.ApacheLicenseForever`, `CodeBrix.WebGpu.VR.LinuxX64.ApacheLicenseForever` and `CodeBrix.WebGpu.VR.SamsungOdyssey.ApacheLicenseForever` NuGet packages.

CodeBrix.WebGpu.VR supports applications and assemblies that target Microsoft .NET version 10.0 and later.
Microsoft .NET version 10.0 is a Long-Term Supported (LTS) version of .NET, and was released on Nov 11, 2025; and will be actively supported by Microsoft until Nov 14, 2028.
Please update your C#/.NET code and projects to the latest LTS version of Microsoft .NET.

> **On Linux, NOTHING works until the headset's udev rules are installed.** Read [Linux: install the udev rules first](#linux-install-the-udev-rules-first) before anything else.

## Installation

```
dotnet add package CodeBrix.WebGpu.VR.Core.ApacheLicenseForever
dotnet add package CodeBrix.WebGpu.VR.LinuxX64.ApacheLicenseForever
dotnet add package CodeBrix.WebGpu.VR.SamsungOdyssey.ApacheLicenseForever
```

Note that the NuGet package IDs and the namespaces are different - there are no packages named plain `CodeBrix.WebGpu.VR.Core`, `CodeBrix.WebGpu.VR.LinuxX64` or `CodeBrix.WebGpu.VR.SamsungOdyssey`:

* NuGet package ID `CodeBrix.WebGpu.VR.Core.ApacheLicenseForever` - assembly `CodeBrix.WebGpu.VR.Core`, namespaces under `CodeBrix.WebGpu.VR` - e.g. `using CodeBrix.WebGpu.VR.Profiles;`
* NuGet package ID `CodeBrix.WebGpu.VR.LinuxX64.ApacheLicenseForever` - assembly and namespace `CodeBrix.WebGpu.VR.LinuxX64`
* NuGet package ID `CodeBrix.WebGpu.VR.SamsungOdyssey.ApacheLicenseForever` - assembly and namespace `CodeBrix.WebGpu.VR.SamsungOdyssey`

XML documentation (IntelliSense) ships alongside each assembly.

`CodeBrix.WebGpu.VR.Core` depends on `CodeBrix.Graphics3D.Gltf2` (glTF reading) and `CodeBrix.Imaging` (image decoding), which NuGet brings in. The LinuxX64 and SamsungOdyssey packages bring in `CodeBrix.WebGpu.VR.Core` automatically.

## CodeBrix.WebGpu.VR supports:

* **C# describes, the native library renders.** The application loads its assets and the headset profile, runs its logic and plays its sound in C#. The native library talks to the headset, its cameras and its controllers, tracks them, and renders every frame through WebGPU. The application never sits on the frame path.
* **Three kinds of package:**
  * `CodeBrix.WebGpu.VR.Core` - managed C# only: the types an application programs against - the VR session, its frame-by-frame input and events, the 3D scene (models, meshes, materials, lighting, sky, fog, ground, animation), fonts and text, panels, 2D drawings, the menu, the play space and locomotion, headset profiles.
  * `CodeBrix.WebGpu.VR.LinuxX64` - the platform package: the native library an application needs to run VR on Linux x64, with its licence text, in the standard `runtimes/linux-x64/native/` layout. Nothing else - no tools.
  * `CodeBrix.WebGpu.VR.SamsungOdyssey` - the headset package: the headset profile with everything specific to this headset model and its controllers, and the udev rules Linux needs for them, generated from that profile. No native code.
* **Platform:** Linux x64.
* **Headset:** the Samsung HMD Odyssey (the 2017 model, not the Odyssey+) with its two motion controllers.
* **Headset profiles** as JSON documents. A profile holds everything that is specific to one headset model: its devices' identifiers, the layout of its reports, its commands, its display, its tracking cameras, its controllers and the tracking defaults measured for it, each fact with its provenance. The native library implements protocol families (Windows Mixed Reality) and never names a model: it opens no headset without a profile. C# reads the profile and hands its text to the native library unchanged; the native library validates and interprets it. Another model of a supported family needs only another profile package; a headset of another family needs native support for that family first.
* **A VR session** (`VrSession`): open the headset its profile describes; read one input snapshot per display frame (the head, both controllers with their buttons, trigger, grip, thumbstick, trackpad and battery, the wear sensor) and an event queue; change the scene in atomic batches that the native frame loop applies between frames. Nothing ever calls back into the application, and a slow update (a garbage collection, a loading hitch) costs a late update, never a missed refresh.
* **A loading display** (`vr.Loading`): while the application loads its models, textures, fonts and drawings, the library shows a calm field of one colour with one short line ("LOADING..." by default; none, or your own) instead of the world, loads at full speed, waits until everything asked for is ready, and draws the world once unseen under the field so that what would stall on first use (pipelines, first draws, uploads, the drawings' first redraws, the render scale settling) happens there; then it fades into the world. A session can open with it up, so nothing of a world that is not loaded yet is ever seen. The controllers' activation waits and the menu cannot be opened meanwhile; head tracking and the display go on.
* **Headless sessions** for tests and offscreen reviews: the same library with no device, scripted head and controllers, simulated time (deterministic), with a GPU rendering offscreen or with no GPU at all.
* **The controllers' activation and the hold-MENU menu, drawn by the native library** for every application: the controllers with their L and R plates, a parked controller waiting for its alignment tap with a bouncing arrow (green when a tap would count), its camera ghost, the large central plate with the activation instruction, refusal hints and connection-lost messages, REALIGN and RECENTRE. The application supplies its own menu entries and is told which was chosen, and can hand the library a font of its own for all of this text (`vr.InterfaceFont`; the built-in dot font otherwise). An application chooses ONE of two controller uses (`SessionOptions.ControllerUse`): `Tracked` (the default) - each controller aligned by its menu tap, with its parked picture and camera ghost always shown meanwhile - or `InputsOnly` - buttons and sticks from the moment a controller connects, no alignment, no pose, nothing drawn. There is no way to ask for alignment without the ghosts: "A game or sample must choose between: no alignment necessary; or alignment of controller(s) required and 'ghost controllers' shown."
* **Models from glTF 2.0**, loaded in C# (`vr.Graphics.LoadModel`): CodeBrix.Graphics3D.Gltf2 reads the file, CodeBrix.Imaging decodes its textures, and the model - meshes, metallic-roughness materials, nodes, skins, morph targets, animation clips - is complete on the C# side at once (bounds, vertices and indices, rest-pose node matrices for game logic) and crosses to the native library as one model-data blob, which it uploads on a loading thread at a pace you choose. Several models loaded together share their textures. A simplified copy (vertex clustering) is one call away.
* **Instances** placed in the scene from their creation until disposed: world matrix, visibility, tint, alpha, emissive strength, a highlight glow, hidden nodes, morph weights, pose overrides, the pose read back, never-cull, casting and receiving shadows, anchoring to the head or a hand with no frame of lag; a model's material textures replaced at run time; **levels of detail** (a near model and its distant twins with a hysteresis band, hard switches or dithered cross-fades, the state read back) as in CodeBrix.WebGpu.Graphics' `LodInstance`.
* **Native animation playback**: play, cross-fade, blend on layers and stop clips (loop, ping-pong, once), speed and pause; the clips advance by the native clock every frame, the states' playheads and weights are read back, and a finished clip calls back through the event pump on your own thread.
* **Meshes and lit materials** built in C# (`MeshShapes`, `MeshData`), placed as mesh instances; **textures** from RGBA pixels or encoded images.
* **The scene's look**: a sun, more directional lights, point lights and spotlights, a hemisphere ambient or image-based light from an environment (an HDR panorama or a procedural sky), sun and spotlight shadows, a sky gradient with the sun's disc or an environment as a skybox, distance fog, an endless or square ground of tiled PBR materials in patches (switched without loading), a fade over the whole view, five tone operators with an optional HDR path and bloom, render quality and a comfort vignette, and a mask over what the lenses never show.
* **Effects**: glow layers (pulsing, facing each eye), GPU particle systems (simulated once a frame, drawn in each eye), animated textures, and water - wave fields simulated on the GPU, open-water waves, water surfaces with refraction, reflections, caustics and a coverage mask. Every effect costs nothing until it is used; what each costs on the development GPU is in the API documentation (water and bloom are the expensive ones).
* **Single-pass stereo**: both eyes drawn in one pass where the GPU offers it (multiview), chosen automatically when a frame's geometry is heavy enough for it to be faster; pictures are the same either way.
* **Ray casts** against the panels and the instances, as the last frame drew them.
* **Fonts and text**: fonts made from the bytes your application hands over (never a system font; a built-in dot font as the fallback), variable fonts at a chosen point of their design space (weight, width, any axis the font has); measuring, shaping and paragraph layout answered by the same native engine that draws the text; text panels and text textures.
* **Statistics**: frames, late frames (frames that reached the display a refresh or more late, each counted once; those under the loading display counted apart), the GPU time of each stage of a frame (the work before the eyes, each eye or both eyes in one pass, water, tone and bloom, panels and 2D drawings, the library's interface, the lens correction), the render scale, the scene's and the drawings' figures.
* **2D drawings on panels**: the `CodeBrix.WebGpu.VR.Animation` namespace has the drawing API of CodeBrix.Imaging.Drawing (`DrawingSession`, layers, shapes, text, paths, fills, effects, masks, keyframe tracks, bindings, camera, timelines, captions, formations, SVG and Lottie documents, brush strokes, ...) with the same type and member names - code written for that library ports by changing its namespaces (`CodeBrix.Imaging.Drawing.X` -> `CodeBrix.WebGpu.VR.Animation.X`). The application describes the drawing; the native library draws it on the GPU into a panel in the world, at the drawing's own clock (a fixed time, or a playback controller that runs natively), and only in frames where something changed. Text measuring and layout, path combining and exports are answered by the same native engine.
* **Panels**: flat pictures in the world, in front of the head, on a controller or lazily following the gaze, from plain RGBA pixels (sRGB, straight alpha, rows top first), native text, a texture (also an animated or a text texture), a sprite list drawn into the panel (`SpriteBatch`), or a 2D drawing (`Attach`, `AttachWipe`).
* **Stereo panels**: a panel that shows each eye a DIFFERENT picture on the same rectangle, so that what it shows seems to lie behind (or in front of) its surface, like a scene seen through a window - from two RGBA pictures (`SetStereoPixels`), a pair of 2D drawings the application makes differ (`AttachStereo`, `StereoPairPanel`, their clocks kept together), or ONE 2D drawing drawn once per eye so that each layer's parallax becomes its depth (`Attach(drawing, new StereoDrawingOptions { ... })`: each part drawn on the layer whose depth it should have; a default of 2 % of the drawing's width, a largest-disparity setting of 2 degrees, and never more than the eye separation behind the surface; `panel.StereoDrawingState` says what was drawn). Both stereo rendering modes show them; an unchanged stereo panel costs nothing per frame and a mono panel exactly what it did.
* **Play space and native thumbstick locomotion** inside a walk area (bounds, round obstacles, a grid of blocked cells) that the application describes, so walking and its collisions stay on the frame path. The play space has an **altitude** (`vr.PlaySpace.Altitude`): the height of the wearer's floor above the world floor, for flying, lifts or balconies. Setting it moves only the height - walking in the same frame is never undone, a recentre keeps it - and the controllers, their ghosts, the library's plate, menu and loading display, and head or gaze-following panels all come along.
* **udev rules** for the headset and its controllers, shipped in the headset package and available from code, so an application can show them or write them out for the user.

## Linux: install the udev rules first

**On Linux nothing works until the udev rules are installed.** Without them:

* an ordinary user cannot open the headset's sensors, its cameras or the controllers - opening the headset's HID and USB devices and the controllers' HID devices fails with *permission denied* (the cameras are controlled through the headset's USB device);
* the desktop takes the controllers' trackpads and buttons for a mouse and keyboard - touching a controller moves the desktop pointer;
* the desktop takes the headset's volume buttons for its own volume keys.

The rules file, `70-odyssey-hmd.rules`, ships in the `CodeBrix.WebGpu.VR.SamsungOdyssey` package, in its `udev/` folder beside `install-udev-rules.sh`; it is generated from the headset's profile (its device identifiers). Installing it means copying it to `/etc/udev/rules.d/` and reloading udev, which needs **your own administrator rights**:

```
sudo install -m 0644 70-odyssey-hmd.rules /etc/udev/rules.d/70-odyssey-hmd.rules
sudo udevadm control --reload-rules
sudo udevadm trigger
```

or, from the folder holding both files, `sh install-udev-rules.sh`, which does the same. Then unplug and replug the headset, and switch the controllers off and on again. The controllers must also be paired and trusted over Bluetooth once (`bluetoothctl`: `pair ADDRESS`, then `trust ADDRESS`); the install script's comments explain each rule and the pairing.

An application can show the rules with `SamsungOdysseyUdevRules.RulesText`, or write both files into a folder with `SamsungOdysseyUdevRules.WriteTo`, for the user to install. An application never needs root once the rules are in place.

## Sample Code

### Open the headset and run the frame loop

```csharp
using System;
using CodeBrix.WebGpu.VR;
using CodeBrix.WebGpu.VR.SamsungOdyssey;

using VrSession vr = VrSession.Open(SamsungOdysseyProfile.Load(), new SessionOptions());
Console.WriteLine(vr.Info.HeadsetName);

bool running = true;
while (running)
{
    FrameInput input = vr.WaitFrame(TimeSpan.FromMilliseconds(100)); // the newest snapshot
    foreach (VrEvent e in vr.DrainEvents())
    {
        if (e.Kind == VrEventKind.MenuChosen && e.Int0 == 1) running = false; // our QUIT entry
    }

    HandInput right = input.Hand(Hand.Right);
    if (right.Status == HandStatus.Ready && right.Trigger > 0.7f)
    {
        Console.WriteLine("pointing from " + right.Pose.Position + " along " + right.Pose.Forward);
    }

    using (vr.Batch())
    {
        // every change made here is applied together, in one frame
    }
}

vr.Close(); // ends the session; what the library said while closing (e.g. each controller's LED release) is kept
foreach (VrEvent e in vr.ClosingEvents)
{
    if (e.Kind == VrEventKind.Log) Console.WriteLine(e.Text);
}
```

### Load under the loading display

```csharp
using System;
using CodeBrix.WebGpu.VR;
using CodeBrix.WebGpu.VR.Graphics;
using CodeBrix.WebGpu.VR.SamsungOdyssey;

// The first frame is already the loading display: "LOADING..." on a calm dark field.
using VrSession vr = VrSession.Open(SamsungOdysseyProfile.Load(), new SessionOptions { Loading = new LoadingOptions() });
vr.Loading.Ended += (_, _) => Console.WriteLine("the world is shown");

Model tree = vr.Graphics.LoadModel("assets/trees/fir.gltf"); // at full speed while the display is up
using (vr.Batch())
{
    tree.CreateInstance(System.Numerics.Matrix4x4.CreateTranslation(0f, 0f, -4f));
}
vr.Loading.EndWhenReady(); // waits for everything sent before it, warms it unseen, then fades out

// Later, a level change on a fade to white: the white holds while the next level loads.
vr.Loading.Begin(new LoadingOptions { Color = new Color4(1f, 0.92f, 0.75f), ShowText = false, FadeIn = TimeSpan.Zero });
// ... dispose the old level, load and place the new one ...
vr.Loading.EndWhenReady();
```

Call `vr.DispatchEvents()` once per update: it raises `vr.Loading.Ready` and `vr.Loading.Ended`. While `FrameInput.LoadingDisplayUp` is true the world is not seen; `vr.Loading.State` says how far it is.

### Show a picture on a panel

```csharp
using System.Numerics;
using CodeBrix.WebGpu.VR;

byte[] rgba = new byte[256 * 64 * 4];   // RGBA8, sRGB, straight alpha, rows top first
for (int i = 0; i < rgba.Length; i += 4) { rgba[i] = 20; rgba[i + 1] = 30; rgba[i + 2] = 80; rgba[i + 3] = 220; }

Panel sign = vr.Panels.Create(PanelPlacement.Head(distance: 1.5f, down: 0.2f, size: new Vector2(0.8f, 0.2f)));
sign.SetPixels(rgba, 256, 64);
```

### The menu: built-in entries and your own

```csharp
using CodeBrix.WebGpu.VR;

vr.Menu.Title = "GAME MENU";
vr.Menu.SetEntries(MenuEntry.Resume, MenuEntry.Realign, MenuEntry.Recentre,
                   new MenuEntry(0, "RESTART"), new MenuEntry(1, "QUIT"));
// Holding a controller's MENU button opens it; RESUME, REALIGN and RECENTRE act by
// themselves; choosing RESTART or QUIT arrives as a MenuChosen event with Int0 = 0 or 1.
```

### Load a model, place it and play an animation

```csharp
using System.Numerics;
using CodeBrix.WebGpu.VR;
using CodeBrix.WebGpu.VR.Graphics;

Model fox = vr.Graphics.LoadModel("assets/animals/animal-fox.glb");    // read and decoded here, uploaded natively
ModelInstance animal = fox.CreateInstance(Matrix4x4.CreateTranslation(0f, 0f, -3f)); // in the scene from now on
AnimationState walk = animal.Animation.Play("walk");                   // advanced natively every frame
animal.Animation.ClipFinished = state => System.Console.WriteLine(state.Name + " finished");

// In the frame loop:
vr.DispatchEvents();               // raises ClipFinished on this thread
float playhead = walk.Time;        // from the last published frame
animal.World = Matrix4x4.CreateTranslation(1f, 0f, -3f);   // a command, applied with its batch
```

### A tree and its distant twin as one level of detail

```csharp
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics;

var pair = vr.Graphics.LoadModels(new[] { "trees/douglas_fir_05.gltf", "trees/douglas_fir_05_distant.gltf" }); // textures shared
using (vr.Batch())
{
    ModelInstance near = pair[0].CreateInstance();
    ModelInstance far = pair[1].CreateInstance();
    vr.Scene.Add(new LodInstance(Matrix4x4.CreateTranslation(4f, 0f, -12f),
                                 new[] { new LodLevel(near, 15f), new LodLevel(far, 35f) }) { Hysteresis = 0.2f });
    near.Animation.Play("Breeze", AnimationLoopMode.Loop, 1f, startTime: 3.5f);
}
```

### Meshes, a material, lighting, sky, fog and a ground

```csharp
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics;

using (vr.Batch())
{
    Mesh box = vr.Graphics.CreateMesh(MeshShapes.Box(new Vector3(0.5f, 1f, 0.5f)));
    LitMaterial red = vr.Graphics.CreateMaterial(new Color4(0.8f, 0.2f, 0.1f));
    vr.Scene.CreateMeshInstance(box, red, Matrix4x4.CreateTranslation(0f, 0.5f, -2f));

    vr.Scene.Lighting = new SceneLighting { LightDirection = new Vector3(0.55f, -0.8f, 0.45f), AmbientColor = new Color4(0.4f, 0.48f, 0.6f) };
    vr.Scene.Sky = new SkySettings { Zenith = new Vector3(0.22f, 0.4f, 0.75f) };
    vr.Scene.Fog = new Fog { Color = new Color4(0.6f, 0.68f, 0.66f), Start = 10f, End = 35f };
    GpuTexture grass = vr.Graphics.CreateTextureFromFile("ground/leafy_grass_diff_2k.jpg");
    vr.Scene.Ground = vr.Graphics.CreateGround(new GroundSettings { Primary = new GroundMaterial { BaseColor = grass, TileSize = 3f } });
}
```

### Local lights, shadows, an environment and bloom

```csharp
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics;

SceneLighting lighting = new SceneLighting { LightDirection = new Vector3(-0.4f, -1f, -0.5f) };
lighting.LocalLights.Add(new PointLight(new Vector3(0f, 1.5f, -3f), new Color4(1f, 0.7f, 0.4f), 4f, 6f));
lighting.LocalLights.Add(new SpotLight(new Vector3(2f, 3f, -4f), new Vector3(-0.3f, -1f, 0f), new Color4(0.6f, 0.8f, 1f), 30f, 12f, 0.3f, 0.5f) { CastsShadows = true });
lighting.SunShadows = SunShadowSettings.Covering(new Vector3(-30f, -1f, -30f), new Vector3(30f, 15f, 30f)).WithCascades(2, 20f);
lighting.Environment = vr.Graphics.CreateProceduralSky();      // image-based light
vr.Scene.Lighting = lighting;
vr.Scene.Sky = new SkySettings { Mode = SkyMode.Environment, Environment = lighting.Environment };
vr.Scene.Bloom = new BloomSettings();                            // the HDR path with bloom (about 4 ms here)
```

### Glows and particles

```csharp
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics;

GlowLayer fireflies = vr.Graphics.CreateGlowLayer();
fireflies.Begin();
fireflies.Add(new Glow(new Vector3(0.5f, 1.2f, -3f), 0.08f, new Vector3(1f, 0.9f, 0.4f), 3f));
fireflies.End();                                                 // drawn every frame until replaced

ParticleSystem fire = vr.Graphics.CreateParticleSystem(new ParticleSystemOptions { Capacity = 2048 });
fire.Emitter = new ParticleEmitter { Shape = EmitterShape.Cone(0.2f, 0.3f), Position = new Vector3(0f, 0f, -3f), Rate = 300f };
fire.Settings = new ParticleSettings { Acceleration = new Vector3(0f, 1.5f, 0f), SizeAtBirth = 0.15f };
```

### Water (turn screen reflections off on a modest GPU)

```csharp
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics;

WaveField ripples = vr.Graphics.CreateWaveField(new WaveFieldOptions { Size = new Vector2(8f, 8f) });
WaterSurface pond = new WaterSurface { Center = new Vector3(0f, 0f, -6f), Size = new Vector2(8f, 8f), Field = WaterField.Of(ripples) };
pond.Look.ScreenReflections = false;                             // about 13 ms of the default look's cost here
vr.Scene.Add(pond);
ripples.Drop(new WaveDrop(new Vector2(4f, 4f), 0.08f, 0.02f));
```

### Sprites and an animated texture on panels; a ray cast

```csharp
using System.Drawing;
using System.Numerics;
using CodeBrix.WebGpu.VR;
using CodeBrix.WebGpu.VR.Graphics;

Panel board = vr.Panels.Create(PanelPlacement.Head(distance: 1.5f, down: 0.2f, size: new Vector2(0.6f, 0.4f)));
SpriteBatch sprites = vr.Graphics.CreateSpriteBatch();
sprites.Begin(board);
sprites.FillRectangle(new RectangleF(0f, 0f, 600f, 400f), new Color4(0.05f, 0.07f, 0.15f, 0.9f));
sprites.End();                                                   // drawn into the panel when it changes

Panel clip = vr.Panels.Create(PanelPlacement.Head(distance: 1.5f, down: -0.3f, size: new Vector2(0.3f, 0.3f)));
clip.SetTexture(vr.Graphics.CreateAnimatedTexture("assets/spinner.gif"));

RayHit hit = vr.Scene.RayCast(new Ray(hand.Pose.Position, hand.Pose.Forward));
if (hit is PanelHit p) { /* p.Panel, p.Pixel */ }
```

### A font and a text panel

```csharp
using System.Numerics;
using CodeBrix.WebGpu.VR;
using CodeBrix.WebGpu.VR.Graphics;
using CodeBrix.WebGpu.VR.Graphics.Text;

Font doto = Font.FromFile("fonts/Doto/Doto-VariableFont_ROND,wght.ttf"); // your font's bytes; never a system font
TextMetrics size = doto.MeasureText("SCORE 12", 28f);                     // measured by the engine that draws

// A variable font at a point of its design space: shaping, advances and the drawn glyphs all follow it.
Font black = Font.FromFile("fonts/Doto/Doto-VariableFont_ROND,wght.ttf", CodeBrix.Imaging.Fonts.FontVariation.Weight(900));
vr.InterfaceFont = black; // the library's own text (activation plate, hints, menu, loading line) in it too

Panel score = vr.Panels.Create(PanelPlacement.Head(distance: 1.5f, down: 0.3f, size: new Vector2(0.5f, 0.12f)));
score.SetText(new TextPanel { Text = "SCORE 12", Font = doto, LetterHeight = 32f,
                              Color = new Color4(1f, 0.87f, 0.16f), PlateColor = new Color4(0.04f, 0.05f, 0.12f, 0.85f) });
```

### A 2D drawing on a panel

```csharp
using System.Numerics;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR;
using CodeBrix.WebGpu.VR.Animation;
using CodeBrix.WebGpu.VR.Animation.Animation;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Text;

var fonts = new FontRegistry();
fonts.RegisterFont("fonts/Roboto-Regular.ttf"); // your font's bytes; never a system font
using var drawing = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(1280, 720), Fonts = fonts,
                                                                   BackgroundFillColor = Color.FromRgb(20, 24, 36), LayerOpacity = 255 });
drawing.AddLayer("board", Color.White);
drawing.DrawText("WELCOME", 80, 160, 72, Color.FromRgb(255, 222, 40));
var ball = drawing.DrawCircle(160, 480, 60, 4, Color.FromRgb(80, 170, 255), true);
drawing.Animations.Bind(ball, AnimatedProperty.Position,
    new PointTrack().Add(0, new PointF(0, 0)).Add(2, new PointF(960, 0), EasingKind.QuadInOut).Add(4, new PointF(0, 0), EasingKind.QuadInOut));
drawing.Playback = new PlaybackController(4.0) { IsLooping = true };

Panel board = vr.Panels.Create(PanelPlacement.Head(distance: 1.4f, down: 0.1f, size: new Vector2(1.2f, 0.675f)));
board.Attach(drawing);   // drawn natively into 1024 x 576 pixels, in both eyes, only when it changes
drawing.Playback.Play(); // the clock runs natively; vr.DispatchEvents() sends later changes and raises board.DrawingCue
```

### A panel with depth: one drawing drawn per eye

```csharp
using System.Numerics;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR;
using CodeBrix.WebGpu.VR.Animation;
using CodeBrix.WebGpu.VR.Animation.Models;

// The layers' parallax is their depth: 0 on the panel's surface, 1 a little behind it, 2 further, negative in front.
DrawingLayer sky = drawing.AddLayer("sky", Color.White);      sky.Parallax = 2f;
drawing.ActiveLayer = sky;     // ... draw the far things (a new layer is not made active by AddLayer)
DrawingLayer score = drawing.AddLayer("score", Color.White);  score.Parallax = 0f;
drawing.ActiveLayer = score;   // ... draw what sits on the surface
Panel window = vr.Panels.Create(PanelPlacement.Head(distance: 1.6f, down: 0.1f, size: new Vector2(1.2f, 0.675f)));
window.Attach(drawing, new StereoDrawingOptions());   // 2 % of the drawing's width; at most 2 degrees, never beyond the eye separation
```

### A panel with depth: two pictures, or two drawings

```csharp
using System.Numerics;
using CodeBrix.WebGpu.VR;
using CodeBrix.WebGpu.VR.Animation.Animation;

// Two RGBA pictures made by the application (the right one with near things moved a little to the left):
panel.SetStereoPixels(leftRgba, rightRgba, 512, 256);
// Two drawings made to differ; one Play() runs both clocks in the same frame:
StereoPairPanel pair = vr.Panels.CreateStereoPair(PanelPlacement.Head(1.6f, 0.1f, new Vector2(1.2f, 0.675f)), leftDrawing, rightDrawing);
leftDrawing.Playback = new PlaybackController(4.0) { IsLooping = true };
pair.Play();
```

A runnable sample with all three forms beside a mono panel is in `samples/StereoPanels`.

### Walk with the thumbsticks inside a walk area

```csharp
using System.Numerics;
using CodeBrix.WebGpu.VR;

WalkArea area = new WalkArea { Bounds = WalkBounds.Square(57f), BodyRadius = 0.25f };
area.Colliders.Add(new WalkCollider(new Vector2(3f, -2f), 0.4f)); // a tree trunk
vr.Locomotion.WalkArea = area;
vr.Locomotion.Enabled = true; // left stick walks where you look, right stick snap-turns
```

### Fly: lift the play space

```csharp
using System;
using CodeBrix.WebGpu.VR;

// Each update: rise while the left controller's grip button is held, up to 40 m.
FrameInput input = vr.WaitFrame(TimeSpan.FromSeconds(1));
if (input.Hand(Hand.Left).Held(ControllerButtons.Grip))
{
    vr.PlaySpace.Altitude = MathF.Min(vr.PlaySpace.Altitude + 2f * input.Dt, 40f); // 2 m/s
}
// Only the height changes: native walking goes on, a recentre keeps it, and the
// frame reports what was drawn (input.PlaySpace.Altitude). Send the walk area that
// applies at the new height yourself (obstacles below the feet need not block).
```

### A headless session in a test

```csharp
using CodeBrix.WebGpu.VR;

using VrSession vr = VrSession.OpenHeadless(new HeadlessOptions()); // no device, no GPU
ScriptedFrame frame = new ScriptedFrame { Volume = 1 };            // a volume-up press
FrameInput input = vr.Step(frame);                                  // one simulated frame
```

### Load the Samsung HMD Odyssey profile

```csharp
using System;
using CodeBrix.WebGpu.VR.Profiles;
using CodeBrix.WebGpu.VR.SamsungOdyssey;

HeadsetProfile profile = SamsungOdysseyProfile.Load();
Console.WriteLine(profile.Name);           // Samsung HMD Odyssey
Console.WriteLine(profile.ProtocolFamily); // wmr

string documentForTheNativeLibrary = profile.Json; // handed on unchanged
```

### Load a profile from a file

```csharp
using CodeBrix.WebGpu.VR.Profiles;

HeadsetProfile profile = HeadsetProfile.FromFile("my-headset.profile.json");
```

A file that is not a JSON object, or that lacks `name`, `schemaVersion` or `protocolFamily`, throws an `InvalidDataException` that names the file and the problem.

### Write the udev rules out for the user

```csharp
using System;
using CodeBrix.WebGpu.VR.SamsungOdyssey;

string rulesPath = SamsungOdysseyUdevRules.WriteTo("odyssey-udev");
Console.WriteLine("Wrote " + rulesPath);
Console.WriteLine("To install it (needs your administrator rights): sh odyssey-udev/"
    + SamsungOdysseyUdevRules.InstallScriptFileName);
```

## Documentation

The NuGet packages include `AGENT-README.txt`, a complete API reference and usage guide written for AI coding agents - point your agent at that file when it is writing code against these libraries.

Additional sample code and usage examples are available in the test projects:
https://github.com/ellisnet/CodeBrix.WebGpu.VR/tree/main/tests/CodeBrix.WebGpu.VR.Core.Tests
https://github.com/ellisnet/CodeBrix.WebGpu.VR/tree/main/tests/CodeBrix.WebGpu.VR.Animation.Tests
https://github.com/ellisnet/CodeBrix.WebGpu.VR/tree/main/tests/CodeBrix.WebGpu.VR.SamsungOdyssey.Tests

and in two runnable sample applications: a complete game in the forest
(https://github.com/ellisnet/CodeBrix.WebGpu.VR/tree/main/samples/ForestGame) and the three forms of stereo panels
(https://github.com/ellisnet/CodeBrix.WebGpu.VR/tree/main/samples/StereoPanels).

## License

CodeBrix.WebGpu.VR is licensed under the Apache License 2.0 - see the
[LICENSE](https://github.com/ellisnet/CodeBrix.WebGpu.VR/blob/main/LICENSE) file.

For licensing and provenance information about the open source code included in
this package, see [THIRD-PARTY-NOTICES.txt](https://github.com/ellisnet/CodeBrix.WebGpu.VR/blob/main/THIRD-PARTY-NOTICES.txt).
