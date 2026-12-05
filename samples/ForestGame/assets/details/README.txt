FOREST DETAILS — ground-level scenery for Oregon forest scenes
Copyright (c) 2026 Jeremy Ellis and contributors

40 original static props:
  12 mossy boulders
  10 fallen cedar-style logs
   6 cedar-style stumps
   6 swordfern clumps
   6 forest-floor patches containing ferns and stones

The logs and stumps represent natural fallen wood among healthy green trees.
They include irregular ends, exposed growth rings, branch stubs and small moss
fronds. Photographic CC0 rock, moss and wood maps provide surface detail.
The meshes are procedural scene props, not photogrammetric or botanical scans.
Use the existing Poly Haven collection for additional scanned foreground rocks
and vegetation. Ferns and these props are static; OregonForest trees supply wind.

LOADING
Open a .gltf from Models, keeping its .bin and shared Textures directory.
Units are metres, +Y is up; origins are near the ground. The intended placement
may need a small vertical adjustment on uneven terrain. inventory.csv and
manifest.json record relative paths, bounds, triangle counts and categories.
Meshes contain 4,368–20,780 triangles. Materials use core glTF metallic/roughness
with JPEG base color, OpenGL normal and packed AO/roughness/metallic maps.
No Draco, meshopt, KTX2, required extensions or special shaders are used.

PREVIEWS
Previews/forest_details_01.png through 04.png show all 40 models at normalized
display sizes for comparison. fallen_cedar_log_03.png is a separate log view.
All previews import the delivered glTF files; ground and lighting are separate.

REPRODUCTION AND VALIDATION
Source/generate_details.py and meshkit.py use Python, numpy and scipy.
The material downloader is ../../Domes/ForestVillage/Source/download_materials.py
relative to this collection. It retrieves the three shared CC0 texture sets and
copies verified bark maps from the sibling ../PolyHaven/fir_tree_01 download.
Source/render_details.py uses Blender bpy plus the shared OregonForest preview
helper; --page 0 through 3 renders contact sheets, --id renders one model.
Source/Validator uses CodeBrix.Graphics3D.Gltf2 1.0.261.293 in Strict mode and
checks runtime scenes and mesh attributes. Results are in Validation.

PROVENANCE.txt and Validation/material-sources.json record all reused maps,
authors, filenames, URLs and checksums. Cedar-style geometry uses generic fir
bark where exposed; the texture is not claimed to be a western redcedar scan.
Original code and geometry use the copyright above. Poly Haven maps are
unchanged CC0 resources, not relabeled as original work.
