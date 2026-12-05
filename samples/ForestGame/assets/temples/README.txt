GODDESS TEMPLES — FOREST COMMUNITY
Copyright (c) 2026 Jeremy Ellis and contributors

Twenty original architectural models for a Goddess-centered Oregon forest
community. Each is intended as a colorful community landmark, larger than
the surrounding dome homes. This is imaginative architecture, not a set of
construction drawings or an archaeological reconstruction.

START HERE
Open Gallery.html in a browser. It works offline and does not need a server.
Filter by name or theme, select a view, and use the arrow buttons or arrow
keys to compare angles. Full-resolution images also open individually.

PreviewGallery/01_Isometric_Contact.jpg — compare all twenty exteriors.
PreviewGallery/02_Top_Down_Contact.jpg — compare the plans and roof outlines.
PreviewGallery/03_Interior_Contact.jpg — compare furnished sanctuaries.
PreviewGallery/04_Forest_Community_Context.png — T20 beside existing dome
homes and Oregon trees, all at their delivered scale (2560 x 1800).
PreviewGallery/05_Sacred_Flame_WebGPU.gif — a four-second close-up of T08’s
modeled flame animation rendered by CodeBrix.WebGpu.Graphics (640 x 640).

Use identifiers T01–T20, or the full names, when requesting changes.
Inventory.csv records dimensions and triangle counts. manifest.json is the
machine-readable inventory and contains suggested interior camera positions.

T05 SANCTUARY AND WATER GARDEN (2026-11-01)
T05 Violet Lotus of the Rain was rebuilt inside and around:
- The yoni-inspired basin and its crystal are gone. A dais now carries a
  golden Goddess, Her arms raised in a V, with an eight-petal halo. A
  horseshoe of rainbow quartz crystals, arranged like organ pipes, embraces
  Her, rising towards the back: hexagonal, pointed, softly tinted and
  translucent, each leaning a little, with small crystals at their feet.
  Flower bouquets ring Her feet and the dais.
- Five concentric rows of benches face Her, with front, back and side aisles,
  and stand clear of the inner petal pillars.
- Glazed planters of blooming flowers fill the outer ring by the bases of the
  tall petal pillars, and the entrance planters flower too.
- Outside, a blue water channel loops through the ground around the temple,
  with an ornamental fountain beneath each of the eight petal tips. The
  entrance stays open; its fountain stands just beyond the steps.
T05's footprint now reaches 22.2 m to the sides and 26.6 m at the front.
Its seven Blender presentation renders in Previews/ predate this change; its
webgpu_compatibility.png render is current. The other temples are unchanged.

EACH TEMPLE FOLDER
  T##_Name.gltf and T##_Name.bin: the delivered glTF 2.0 scene.
  ABOUT.txt: inspiration, distinctive features and practical notes.
  model-info.json: dimensions, axes, triangle count and animation names.
  Previews/: seven 4096 x 4096 presentation renders, plus an actual
             1200 x 1200 CodeBrix WebGPU compatibility render.

The seven presentation views are front-right, front-left, rear-right,
rear-left, vertical top-down, sanctuary interior and altar detail. They are
renders of the delivered geometry, using Blender 5.2.2 Cycles/Eevee.
Presentation lights and the green ground plane are not exported in the model.
The CodeBrix screenshot uses the renderer's own PBR lighting and tone mapping;
it is provided so the presentation render is not mistaken for an exact
prediction of application lighting, shadows or transparency.

MATERIALS AND SYMBOLS
Natural timber texture, cedar ribs, carved collars and warm wooden floors
are combined with purple/violet/magenta/orange crystal facets and transparent
glazing. Crystal uses core metallic/roughness PBR and alpha blending. It has
no physical transmission, refraction or view-dependent optical iridescence.

The designs are based on the Octaquetra: an eight-petalled rosette, a symbol
that is ancient and sacred. Pointed leaf outlines, eightfold floor inlays,
portal emblems, spirals and radial wings interpret it. “Octaquetra” is the
author's name for the symbol. Sacred yoni-inspired basins have
recessed centers and projecting channels. Their symbolism appears at both
altar and architectural scales, especially in T09's pointed-oval sanctuary.

T03, T04, T14 and T18 emphasize Mesopotamian/Eanna-inspired architectural
ideas. T05 and T06 are eight-petalled lotus buildings. T07 develops paired
shell roofs. T08 and T16 emphasize architectural flames. T02 and T19 have
separate glazed petal rooms; T10 uses open solar terraces. T13 uses branching
timber and crossing leaf arches. T20 combines a tall zome and eight petals.
Source references and texture credits are in PROVENANCE.txt.

INTERIORS, SCALE AND ANIMATION
Units: metres. Up: +Y. Front/primary entrance: +Z. Main floor: Y=0.65 m.
Each model includes an accessible geometric entrance, a furnished sanctuary,
seating, library/offerings cabinets, planters and an altar. Side chambers have
openings where present. Upper roof crowns are decorative exterior volumes;
they are not additional furnished floors with stair access.

SacredFlame is a seamless four-second core glTF node rotation/scale loop.
It animates modeled flame tongues in braziers. Play and update it explicitly
in the consuming application. Emissive surfaces do not illuminate neighboring
objects in the current CodeBrix renderer. The solar panels are modeled visual
surfaces, not an electrical or mechanical simulation.

No collision shapes, navmesh, physics, terrain adaptation or automatic LOD
are supplied. First-person movement, collision and terrain placement belong
to the application. These are detailed landmark assets: use visibility
culling and avoid loading all twenty as a single village by default.

CODEBRIX INTEGRATION
The collection uses core glTF 2.0, external binary buffers and JPEG textures.
No required extensions, Draco, meshopt, KTX2 or material animation are needed.
Glazing is grouped into spatial sectors to help the renderer sort transparent
surfaces. The tested models use 69–87 draw calls each in the validation view.
Keep _Shared/Textures next to the temple subfolders; their glTF image URIs
are relative. Copy that shared directory when moving a model elsewhere.

Validation uses CodeBrix.Graphics3D.Gltf2.MitLicenseForever 1.0.290.996 and
CodeBrix.WebGpu.Graphics.MitLicenseForever 1.0.287.390. The validator explicitly
references the updated glTF package, overriding Graphics' older dependency.
The Graphics repository was only inspected; no edits or builds were made
there. Validation was built in a separate temporary project.

See Validation/webgpu-validation.json for the exact adapter, package
assemblies, warnings, animation checks and per-model results. The checks
include strict glTF loading, finite vertices, normalized normals, noncollapsed
triangles, declared triangle counts, flame motion and loop closure, actual
CodeBrix loading, rendering, pixel variation and device error collection.
These verify this collection on the recorded desktop backend; they are not
a frame-rate benchmark or a test of every platform/device supported by CodeBrix.

Minimal use after creating your GraphicsContext and render pass:

  using var textures = new ModelTextureCache();
  using var model = gpu.LoadModel(path, new ModelLoadOptions
  {
      Validation = ModelValidation.Strict,
      TextureCache = textures
  });
  var instance = model.CreateInstance();
  instance.Animation.Play("SacredFlame");

  // Each frame:
  instance.Animation.Update(deltaSeconds);
  renderer.Begin(pass, camera, lighting);
  renderer.Draw(instance);
  renderer.End();

Use a depth attachment. For HDR lighting, render into RGBA16Float and apply
ToneMapper to the final target. Source/Validator/Program.cs contains the
complete exercised example. Keep the model and texture cache alive while
rendering. For repeated copies, use ModelInstance objects from one loaded
model so the renderer can batch compatible draws.

REBUILDING AND TWEAKING
Source/concepts.json contains the names, sizes, palettes and themes.
Source/build_temples.py constructs the architecture, furnishings and flames.
Source/meshkit.py is the original geometry/material helper carried forward
from the dome collection. Source/render_temples.py imports the delivered glTF
and renders it. Source/create_catalog.py builds the contact sheets and gallery.
Source/Validator contains the independently buildable .NET validation app.

Typical commands from this Temples directory:
  python3 Source/build_temples.py --ids 5
  python3 Source/render_temples.py --ids 5 --size 4096 --samples 16 \
      --engine BLENDER_EEVEE --overwrite
  python3 Source/create_catalog.py --strict

Building geometry needs NumPy. Rendering needs the bpy Python package
(5.2.2 used here); the catalog needs Pillow. Install rendering dependencies
in an isolated environment. Eevee needs graphics-device access; Cycles can
render on the CPU. The temporary tool environment used for this delivery is
not required to keep or use the models.

Build the validator in a separate copied directory if you want to avoid
bin/obj files in the asset tree, then run:
  dotnet ValidateTemples.dll /absolute/path/to/Temples
Add --schema-only for a strict geometry and animation check without a GPU.
Add --flame-frames /path/to/output to export the T08 close-up as 40 PNG frames
at 10 frames/second. The delivery GIF was encoded from those frames with FFmpeg.
