Model-data blobs (the CBMD format, ".cbmd") for the reader tests of codebrix-hmd-graphics.
They are written by the managed ModelDataWriter (the C# side of the model path) and are NEVER edited by hand.
  triangle.cbmd                   one model "triangle": one triangle, one material "red", no texture.
  every-section.cbmd              one model "every-section" that fills every section: a 2 x 2 texture and a sampler,
                                  two meshes, a node hierarchy with a fixed matrix, a skin, a morph target, animations
                                  with every interpolation, warnings, approximated material features, 32-bit indices.
  two-models-shared-texture.cbmd  two models, "first" and "second", that name the same texture "shared", stored once.
src/cbmd/tests.rs states every value the tests rely on.
