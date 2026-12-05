OREGON FOREST — animated, lightweight exterior trees
Copyright (c) 2026 Jeremy Ellis and contributors

200 original structural variations, each delivered at two detail levels:
  Western redcedar (Thuja plicata)                         40
  Coast Douglas-fir (Pseudotsuga menziesii var. menziesii)   40
  Western hemlock (Tsuga heterophylla)                     40
  Paper birch (Betula papyrifera)                          16
  Red alder (Alnus rubra)                                  16
  Bigleaf maple (Acer macrophyllum)                        16
  Sitka spruce (Picea sitchensis)                          16
  Ponderosa pine (Pinus ponderosa)                         16

These are original procedurally modeled trees with healthy summer foliage,
intended for middle-distance forest scenes and aerial video. Variations change
branch structure, proportions, crown shape, lean, height and wind phase.
Older trees retain full green crowns. They are visual interpretations of these
species, not botanical scans. Individual foliage cards become visible up close.

GETTING STARTED
Load a species/name_NN.gltf file, keeping its .bin beside it and the shared
Textures directory one level above. A .gltf file alone is not self-contained.
Each file contains one tree. Scale is metres, +Y is up, origin at trunk base.
inventory.csv and manifest.json list dimensions, triangles and relative paths.

name_NN.gltf: main level, 3,752–15,422 triangles, 13 wind joints.
name_NN_distant.gltf: distant level, 1,028–4,500 triangles, 5 wind joints.
The two files are alternative representations of the same variation; select
one per placement. They are not additional unique trees. No automatic LOD
extension is used. Pick switching distances by apparent size in your camera;
the reduced canopy is intended for distant shots and can visibly change at a
hard switch. Crossfade only if your renderer supports it.

ANIMATION
All 400 tree files have two looping skeletal animations:
  Breeze: 16 seconds, subtle trunk/canopy motion.
  GentleGust: 24 seconds, somewhat stronger motion, still rooted.
Play one clip per instance, or leave animation off for a static tree. Randomize
start time within the clip duration for each instance, especially when reusing
the same model. Root position stays fixed; crown branches have extra movement
on the main detail level. Mesh deformation uses standard glTF skinning.

CodeBrix.Graphics3D.Gltf2 runtime: call
  instance.Armature.SetAnimationFrame(animationIndex, timeSeconds, true)
and enumerate the SceneInstance again before drawing. Enumeration refreshes
drawable transforms; reusing previously cached transform objects can leave
geometry frozen despite advancing the animation clock. The stock
PolyHavenBrowser display path is static and needs animation playback added
before these wind clips will move in that sample.

MATERIALS AND PERFORMANCE
Core glTF 2.0 metallic/roughness materials, JPEG bark, PNG alpha foliage,
double-sided leaf cards, alpha MASK cutoff 0.40. Honor vertex colors, texture
alpha, double-sided materials and skinning. No Draco, meshopt, KTX2, or required
extensions. No custom wind shader is required. Shared textures total only a
few images; cache these by resolved path across trees. Reusing mesh/texture
data is useful for a 300-tree scene. Independently animated trees may require
separate animation state even when sharing geometry. Alpha overdraw and shadows
still affect frame time; no real-time M2 benchmark has been performed.

SCENE CHOICE
For the lush western Oregon village, use mostly Douglas-fir, western redcedar,
and western hemlock, with red alder and bigleaf maple at openings and streams.
Sitka spruce suits a coastal setting. Ponderosa pine provides a drier inland
option. Paper birch is a supplemental northeastern Oregon / planted-village
option, not a dominant western Oregon rainforest tree. Sources are in
PROVENANCE.txt. These scene suggestions are artistic choices, not an inventory
of a particular national forest.

PREVIEWS
Previews are rendered by importing the delivered glTF files into Blender.
first_three_species.png shows cedar, Douglas-fir and hemlock, left to right.
all_eight_species.png normalizes displayed tree heights for shape comparison.
The eight species_variations.png sheets show all 200 variants, also normalized
in display height; labels report the actual metre heights of the model files.
forest_300_trees.png shows 300 placements from the original 60 primary variants.
The expansion preserves those original meshes unchanged and adds 110 variants.
forest_300_placements.json records those placements in glTF coordinates.
western_redcedar_breeze.mp4 shows one complete 16-second Breeze loop.
The ground, lighting and cameras belong to the previews, not the tree files.

REPRODUCTION AND VALIDATION
Source/generate_trees.py uses Python and numpy. Run with --species followed by
species folder names; default builds the three primary species. The geometry
is deterministic per species/variation seed. Textures must already exist.
Source/render_previews.py uses Blender Python (bpy); build environment used
Python 3.13, bpy 5.2.2 and numpy 2.5.4 (a temporary environment).
Source/Validator validates using the installed CodeBrix.Graphics3D.Gltf2
1.0.261.293 package DLL. Validation/gltf2-validation.json records strict loads,
mesh/skin checks, sampled deformation, loop closure and fixed roots for both
clips in every file. These are sampled numerical motion checks plus visual
review, not exhaustive real-time testing on every renderer.
Validation/sha256.json records checksums for model resources and source files.
Validation/collection-summary.json records delivery size and triangle ranges.

Original generator code and geometry use the copyright statement above.
The three foliage atlases are original work made for the collection.
Two bark images are reused unchanged under CC0 from Poly Haven. Their source
authors, original filenames, URLs and license are preserved in PROVENANCE.txt.
This collection does not relabel the third-party bark images as original work.
