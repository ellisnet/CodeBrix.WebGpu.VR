# StereoPanels - a sample of CodeBrix.WebGpu.VR

A small program that shows STEREO PANELS: flat panels in the world that give the left eye and the right eye a
DIFFERENT picture, so that what a panel shows seems to lie behind (or in front of) its surface, as on a 3D television
or as a scene seen through a window.

Four panels hang side by side 2 m ahead of where you stand at the start, all showing the same layered little scene
(a starry sky, hills, a ball travelling to and fro, a frame, a diamond):

| Where | What | How it is made |
|---|---|---|
| upper left | MONO | one drawing, one picture for both eyes: flat on the panel (for comparison) |
| upper right | FORM 1, two pictures | `Panel.SetStereoPixels(left, right, ...)`: RGBA pictures the program makes, the far dots and the disc moved apart per eye, the bar in front |
| lower left | FORM 2, a pair of drawings | `Panel.AttachStereo(left, right)`: two drawings, each layer moved by hand per eye; a small white mark names each eye's own drawing (left eye: top left, right eye: top right); their clocks run together |
| lower right | FORM 3, one drawing with depth | `Panel.Attach(drawing, new StereoDrawingOptions { EyeSeparation = ... })`: the library draws the drawing once per eye; each layer's parallax becomes its depth - the stars (parallax 2) and hills (1.2) behind, the ball (0.6) just behind, the frame (0) on the surface, the diamond (-0.5) in front |

## Run it

The headset plugged in, its udev rules installed (see the repository's README.md), from this folder:

```
dotnet run --project src/StereoPanels -c Release
```

The program uses the controllers for their INPUTS only (`ControllerUse.InputsOnly`): switch one on and use its
thumbstick at once - no alignment is asked for and nothing of the controller is drawn. Push the thumbstick up or down
to change the separation of all three stereo panels (in steps of a quarter of the default, from -3 to 3 times it; 0 is
flat, negative turns the depth round); click it for the default again. Without controllers the separation stays as
given by `--separation`. Ctrl+C ends it.

Once a second the program prints the frame count, the late frames (frames that reached the display at least one
refresh late, each counted once) and the GPU time of the 2D redraws, and for
each stereo panel the separation in use and the largest disparity behind and in front of the surface, in degrees - for
form 3 as the library APPLIED it (`panel.StereoDrawingState`: requested, applied, which limit applied). The animation
moves at 45 frames a second (every other display frame), so the panels' redraws stay well inside the frame.

Options: `--seconds N`, `--separation X` (a multiple of the library's default, which is 2 % of the drawing's width),
`--pixels W` (the drawings' textures, 640 wide unless given), `--only mono|1|2|3` (one panel), `--multiview
auto|on|off`, `--headless [--capture FOLDER]` (no headset: a few simulated frames on the GPU, both eyes saved as one
PNG).

## What to look for

- The upper-left panel is flat; the three stereo panels have the same depth order: things behind the frame, the
  diamond or bar in front of it.
- The three stereo panels show the SAME depths at the same stick position: forms 1 and 2 are drawn with the separation
  the library applied to form 3. The library's limits for form 3: at most 2 degrees of disparity at the panel's
  distance (a setting, `StereoDrawingOptions.MaximumDisparityDegrees`), and never more than the eye separation behind
  the surface (beyond that the eyes would have to turn outwards). Past about 1.5 times the default the stars are at
  that bound, so the stick changes nothing more.
- Depth behind the surface is the comfortable direction; in front of it, keep it small.
- On integrated graphics (the development laptop's Intel UHD 770) four animated panels cost a lot of GPU time: each
  changed frame redraws every animated drawing (a stereo pair or a drawing with depth twice), about 0.9 ms per
  1024 x 576 redraw. Standing close, so that the panels fill the view, drops frames regularly there; that is the GPU's
  limit, not a fault. Use `--pixels 512` or `--only 3` to lighten it.

## Packages

The sample references the VR library's three projects (`src/CodeBrix.WebGpu.VR.Core`, `.LinuxX64`,
`.SamsungOdyssey`) directly, because their packages are not published yet; once they are, the three
`ProjectReference` lines in `src/StereoPanels/StereoPanels.csproj` become package references to
`CodeBrix.WebGpu.VR.Core.ApacheLicenseForever`, `CodeBrix.WebGpu.VR.LinuxX64.ApacheLicenseForever` and
`CodeBrix.WebGpu.VR.SamsungOdyssey.ApacheLicenseForever`. `nuget.config` adds a temporary local package folder
beside nuget.org for the CodeBrix packages the library is pinned to that are newer than their newest published
versions; restoring on another machine needs that folder until they are published (the repository's
`MAINTAINER-README.txt`, LOCAL FEED, has the steps that remove it).
