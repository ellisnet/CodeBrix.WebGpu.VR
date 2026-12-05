TEST ASSETS

This folder holds the files the repository's tests read. These are TEST ASSETS ONLY: nothing in this folder may be
packed into a NuGet package or any other published package; a test that needs a file from here reads it from this
folder at run time and hands it to the library as bytes, as an application would.

fonts/ - three font families, each copied unchanged with its licence file beside it:
  Doto/      the variable font, its static weights, OFL.txt and README.txt as the Doto project publishes them
             (Copyright 2024 The Doto Project Authors; SIL Open Font License 1.1).
  Roboto/    Roboto.ttf (variable) and Roboto-Regular.ttf with OFL.txt, from the CodeBrix.Platform.Fonts.Roboto
             repository, byte for byte (Copyright 2011 The Roboto Project Authors; SIL Open Font License 1.1).
  OpenSans/  OpenSans-Regular.ttf with OFL.txt, from the CodeBrix.Platform.Fonts.OpenSans repository, byte for byte
             (Copyright 2020 The Open Sans Project Authors; SIL Open Font License 1.1).

documents/ - the documents the CBDS fixture drawings place (tests/CodeBrix.WebGpu.VR.Animation.Tests/Cbds/):
lottie-features.json and lottie-image-layer.json are the WebPlatform animation sample's own Lottie trial files
(written for that sample, no third-party content); parts-and-clock.svg was written for these fixtures (its embedded
picture is a 16 x 16 checkerboard made in code).

svg-renderer/ - SVG documents of the 2D renderer's comparison fixtures: primitives.svg, patterns.svg,
masks-nested-images.svg and the documents of external-documents/ (a page and the separate documents its <image>
elements name, read from their files; its embedded picture is a 4 x 4 checkerboard made in code) were written for
this repository; the other documents in filters/ are copied unchanged from
the test documents of CodeBrix.Imaging.Drawing (tests/SvgAssets/Filters and filters-blur.svg), the same author's
work under the same licence.

cbds/ - the committed CBDS fixtures and their text dumps (rewritten by the test project with
CODEBRIX_CBDS_WRITE_FIXTURES=1).

Everything here other than the three fonts is this project's own work, under the repository's licence.
