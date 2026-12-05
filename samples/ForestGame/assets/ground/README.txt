POLY HAVEN — forest community material library

32 CC0 texture sets, 128 downloaded maps, 398.4 MB of source images.
Downloaded through Poly Haven's public API, without an API key. Every image
matches the API's MD5 and byte length; SHA256 checksums are also recorded.
Source authors and download URLs are in Validation/download-manifest.json and
PROVENANCE.txt. Poly Haven asset license: https://polyhaven.com/license

CONTENTS
5 wood sets for walkways, decks and community furniture.
6 gravel/path surfaces.
5 yard and grassy path-edge surfaces.
5 woodland soil and leaf-litter surfaces.
3 garden soil/mulch surfaces.
8 stone, paving and moss-covered surfaces.
See MATERIAL_GUIDE.txt for names and suggested combinations.

Each set has these original maps in Textures:
  *_diff_2k.jpg    Base color / diffuse; interpret as sRGB.
  *_nor_gl_2k.jpg  OpenGL normal map; interpret as linear data.
  *_arm_2k.jpg     R = ambient occlusion, G = roughness, B = metallic;
                  interpret as linear data.
  *_disp_1k.png    Height / displacement; linear data, optional extra resource.
Filename spellings follow Poly Haven; the manifest is the authoritative list.
These are reusable surface images, not standalone trees or grass clumps.

READY-TO-LOAD MATERIAL TILES
MaterialTiles contains one .gltf/.bin pair per set, already connected to its
base color, normal and ARM maps. Each tile is 4,608 triangles with a small amount
of height relief baked into the mesh from the height map. No displacement shader
or extension is needed. All 32 tiles load with CodeBrix.Graphics3D.Gltf2.

Keep the .bin and sibling Textures folder when moving a tile. Units are metres,
+Y is up, and the surface lies in XZ. The tile dimensions derive from source
coverage metadata (millimetres converted to metres, limited to 0.5–12 m).
The height amplitude is an artistic choice for modest visible relief, not a
surveyed measurement. manifest.json records actual tile sizes and relief.
Opposite edge heights match. For a large area, copy the material onto your own
terrain/path mesh and set its UV tiling to the surface scale; repeated sample
tiles are not a substitute for a landscape mesh. No Draco/meshopt is used.

GREEN YARDS AND MEADOWS
Use leafy_grass as a starting ground surface, then add actual grass clumps,
ferns and occasional flowers. The texture alone has no blade silhouettes.
Several other included grass/path maps have exposed soil or leaf litter and
work best at edges. They are not uniform manicured lawn textures.
MATERIAL_GUIDE.txt points to useful models already in ../PolyHaven; there is no
need to download those models again. Those scans are static. Animated trees
are in ../OregonForest.

PREVIEWS AND REPRODUCTION
Previews/material_sets_01.png and 02.png display the actual delivered tiles.
Source/download_textures.py downloads/rechecks the curated list using Python's
standard library. Source/build_material_tiles.py uses numpy and Pillow to read
height data and create glTF geometry. Source/render_materials.py uses Blender
bpy and the shared helper in ../OregonForest/Source. --page 0 or 1 renders a sheet.
Source/Validator is the Strict .Gltf2 loader/mesh check used for these tiles.
Validation/gltf2-validation.json records all 32 successful runtime loads.

Original tile geometry, generation code and documentation:
Copyright (c) 2026 Jeremy Ellis and contributors
All downloaded surface images retain their CC0 provenance and source credits.
