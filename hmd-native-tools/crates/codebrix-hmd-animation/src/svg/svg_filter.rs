//! SVG FILTER EFFECTS as plain data ([`SvgFilter`], converted from usvg's resolved filters) and
//! their lowering into the GPU filter passes (crate-internal: [`lower`] makes a
//! [`FilterJob`](crate::rendering::core::filter_runner::FilterJob) for one filtered group at one
//! raster).
//!
//! WHAT IS DRAWN: every filter primitive of SVG 1.1 / Filter Effects 1 that usvg reads -
//! feBlend (every blend mode), feColorMatrix (matrix, saturate, hueRotate, luminanceToAlpha),
//! feComponentTransfer (identity, table, discrete, linear, gamma), feComposite (over, in, out,
//! atop, xor, lighter, arithmetic), feConvolveMatrix, feDiffuseLighting and feSpecularLighting
//! (distant, point and spot lights), feDisplacementMap, feDropShadow, feFlood, feGaussianBlur,
//! feImage (an image or a referenced element, drawn into the primitive's raster), feMerge,
//! feMorphology, feOffset, feTile and feTurbulence - with the filter region, the primitive
//! subregions, named results and `in` / `in2` references, SourceGraphic and SourceAlpha, and
//! `color-interpolation-filters` per primitive (linearRGB, the default, or sRGB). BackgroundImage,
//! BackgroundAlpha, FillPaint and StrokePaint inputs are not read by usvg either (they arrive as
//! SourceGraphic, as in browsers that dropped them).
//!
//! THE RASTER: a filtered group's content is rendered into a picture ALIGNED WITH THE GROUP'S USER
//! SPACE - the filter region at the resolution it is shown at (its user-to-output transform's
//! scale along each axis; at most [`MAX_FILTER_SIDE`] pixels a side) - so a turned or skewed
//! element is filtered in its own coordinates (blur radii, offsets and light positions keep their
//! meaning) and the result is drawn back through the same transform. Every user-space length of a
//! primitive is scaled to raster pixels on its axis; light positions' z by the mean of the two
//! scales; turbulence is evaluated at each pixel's top-left corner mapped back to user units. The
//! pixel arithmetic is the C# library's (CodeBrix.Imaging.Drawing's `DrawingFilterPrimitives` and
//! its SVG filter evaluator), run on the GPU (rendering/core/filter.wgsl).

use kurbo::{Affine, Rect};

use crate::rendering::core::filter_runner::{FilterInput, FilterJob, FilterOp, FilterStep};
use crate::rendering::PictureTarget;

/// The largest side of a filter's raster, pixels: a filter region shown larger is filtered at
/// this size and scaled up.
pub const MAX_FILTER_SIDE: f64 = 2048.0;

/// A filter (`<filter>`, as usvg resolves it for the element it applies to): its region in the
/// element's user space and its primitives in order.
#[derive(Clone, Debug, PartialEq)]
pub struct SvgFilter {
    /// The element's id.
    pub id: String,
    /// The filter region (x, y, width, height with `filterUnits` applied), user space.
    pub region: Rect,
    /// The primitives, in document order.
    pub primitives: Vec<SvgFilterPrimitive>,
}

/// One filter primitive.
#[derive(Clone, Debug, PartialEq)]
pub struct SvgFilterPrimitive {
    /// The primitive subregion (with `primitiveUnits` applied), user space.
    pub subregion: Rect,
    /// `color-interpolation-filters` is linearRGB (true, the default) or sRGB (false).
    pub linear: bool,
    /// What it does and what it reads.
    pub kind: SvgFilterKind,
}

/// Where a primitive's input comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvgFilterInput {
    /// The filtered element as drawn.
    SourceGraphic,
    /// Its alpha (colour black).
    SourceAlpha,
    /// An earlier primitive's result (its index in the filter).
    Result(usize),
}

/// A blend mode of feBlend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum SvgFilterBlend {
    /// normal
    Normal = 0,
    /// multiply
    Multiply = 1,
    /// screen
    Screen = 2,
    /// overlay
    Overlay = 3,
    /// darken
    Darken = 4,
    /// lighten
    Lighten = 5,
    /// color-dodge
    ColorDodge = 6,
    /// color-burn
    ColorBurn = 7,
    /// hard-light
    HardLight = 8,
    /// soft-light
    SoftLight = 9,
    /// difference
    Difference = 10,
    /// exclusion
    Exclusion = 11,
    /// hue
    Hue = 12,
    /// saturation
    Saturation = 13,
    /// color
    Color = 14,
    /// luminosity
    Luminosity = 15,
}

/// A feComposite operator.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SvgCompositeOperator {
    /// in over in2
    Over,
    /// in inside in2
    In,
    /// in outside in2
    Out,
    /// in atop in2
    Atop,
    /// in xor in2
    Xor,
    /// the sum, clamped
    Lighter,
    /// k1 i1 i2 + k2 i1 + k3 i2 + k4, premultiplied, clamped
    Arithmetic {
        /// k1
        k1: f32,
        /// k2
        k2: f32,
        /// k3
        k3: f32,
        /// k4
        k4: f32,
    },
}

/// A feComponentTransfer function.
#[derive(Clone, Debug, PartialEq)]
pub enum SvgTransferFunction {
    /// Unchanged.
    Identity,
    /// Linear interpolation between the values.
    Table(Vec<f32>),
    /// Steps of the values.
    Discrete(Vec<f32>),
    /// slope v + intercept
    Linear {
        /// slope
        slope: f32,
        /// intercept
        intercept: f32,
    },
    /// amplitude v^exponent + offset
    Gamma {
        /// amplitude
        amplitude: f32,
        /// exponent
        exponent: f32,
        /// offset
        offset: f32,
    },
}

/// A lighting primitive's light, user space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SvgLight {
    /// feDistantLight: azimuth and elevation, degrees.
    Distant {
        /// azimuth
        azimuth: f32,
        /// elevation
        elevation: f32,
    },
    /// fePointLight.
    Point {
        /// x, y, z
        position: [f32; 3],
    },
    /// feSpotLight.
    Spot {
        /// x, y, z
        position: [f32; 3],
        /// pointsAtX, Y, Z
        points_at: [f32; 3],
        /// specularExponent
        exponent: f32,
        /// limitingConeAngle, degrees (None: no cone)
        cone: Option<f32>,
    },
}

/// What a primitive does (its inputs, and its parameters in user space).
#[derive(Clone, Debug, PartialEq)]
pub enum SvgFilterKind {
    /// feBlend: `input` over `input2` by `mode`.
    Blend {
        /// in
        input: SvgFilterInput,
        /// in2
        input2: SvgFilterInput,
        /// mode
        mode: SvgFilterBlend,
    },
    /// feColorMatrix as its 4 x 5 matrix (row by row).
    ColorMatrix {
        /// in
        input: SvgFilterInput,
        /// The matrix.
        matrix: [f32; 20],
    },
    /// feComponentTransfer: R, G, B, A.
    ComponentTransfer {
        /// in
        input: SvgFilterInput,
        /// The four functions.
        functions: Box<[SvgTransferFunction; 4]>,
    },
    /// feComposite.
    Composite {
        /// in
        input: SvgFilterInput,
        /// in2
        input2: SvgFilterInput,
        /// operator
        operator: SvgCompositeOperator,
    },
    /// feConvolveMatrix.
    ConvolveMatrix {
        /// in
        input: SvgFilterInput,
        /// orderX, orderY
        order: (u32, u32),
        /// The kernel as written, row by row.
        kernel: Vec<f32>,
        /// divisor
        divisor: f32,
        /// bias
        bias: f32,
        /// targetX, targetY
        target: (u32, u32),
        /// edgeMode: 0 duplicate, 1 wrap, 2 none
        edge_mode: u32,
        /// preserveAlpha
        preserve_alpha: bool,
    },
    /// feDiffuseLighting / feSpecularLighting.
    Lighting {
        /// in
        input: SvgFilterInput,
        /// Specular (true) or diffuse.
        specular: bool,
        /// surfaceScale
        surface_scale: f32,
        /// diffuseConstant / specularConstant
        constant: f32,
        /// specularExponent (1 for diffuse)
        exponent: f32,
        /// lighting-color, sRGB 0..1
        color: [f32; 3],
        /// The light.
        light: SvgLight,
    },
    /// feDisplacementMap.
    DisplacementMap {
        /// in
        input: SvgFilterInput,
        /// in2 (the map)
        map: SvgFilterInput,
        /// scale, user units
        scale: f32,
        /// xChannelSelector, yChannelSelector: 0 R, 1 G, 2 B, 3 A
        channels: (u32, u32),
    },
    /// feDropShadow.
    DropShadow {
        /// in
        input: SvgFilterInput,
        /// dx, dy
        offset: (f32, f32),
        /// stdDeviation x, y
        std_dev: (f32, f32),
        /// flood-color with flood-opacity, sRGB 0..1 straight
        color: [f32; 4],
    },
    /// feFlood: flood-color with flood-opacity, sRGB 0..1 straight.
    Flood {
        /// The colour.
        color: [f32; 4],
    },
    /// feGaussianBlur.
    GaussianBlur {
        /// in
        input: SvgFilterInput,
        /// stdDeviation x, y
        std_dev: (f32, f32),
    },
    /// feImage: the picture or element it shows (a group of the scene arena, usvg's resolution
    /// of the primitive), in coordinates relative to the primitive subregion's corner.
    Image {
        /// The content group's index in the scene's nodes.
        content: usize,
    },
    /// feMerge.
    Merge {
        /// The feMergeNode inputs, bottom first.
        inputs: Vec<SvgFilterInput>,
    },
    /// feMorphology.
    Morphology {
        /// in
        input: SvgFilterInput,
        /// dilate (true) or erode
        dilate: bool,
        /// radius x, y, user units
        radius: (f32, f32),
    },
    /// feOffset.
    Offset {
        /// in
        input: SvgFilterInput,
        /// dx, dy
        offset: (f32, f32),
    },
    /// feTile: the input's subregion repeated over this one.
    Tile {
        /// in
        input: SvgFilterInput,
    },
    /// feTurbulence.
    Turbulence {
        /// baseFrequency x, y
        base_frequency: (f32, f32),
        /// numOctaves
        octaves: u32,
        /// seed
        seed: i32,
        /// stitchTiles="stitch"
        stitch: bool,
        /// fractalNoise (true) or turbulence
        fractal: bool,
    },
}

impl SvgFilterKind {
    /// The name of the SVG element of the primitive.
    pub fn element_name(&self) -> &'static str {
        match self {
            SvgFilterKind::Blend { .. } => "feBlend",
            SvgFilterKind::ColorMatrix { .. } => "feColorMatrix",
            SvgFilterKind::ComponentTransfer { .. } => "feComponentTransfer",
            SvgFilterKind::Composite { .. } => "feComposite",
            SvgFilterKind::ConvolveMatrix { .. } => "feConvolveMatrix",
            SvgFilterKind::Lighting { specular: true, .. } => "feSpecularLighting",
            SvgFilterKind::Lighting { .. } => "feDiffuseLighting",
            SvgFilterKind::DisplacementMap { .. } => "feDisplacementMap",
            SvgFilterKind::DropShadow { .. } => "feDropShadow",
            SvgFilterKind::Flood { .. } => "feFlood",
            SvgFilterKind::GaussianBlur { .. } => "feGaussianBlur",
            SvgFilterKind::Image { .. } => "feImage",
            SvgFilterKind::Merge { .. } => "feMerge",
            SvgFilterKind::Morphology { .. } => "feMorphology",
            SvgFilterKind::Offset { .. } => "feOffset",
            SvgFilterKind::Tile { .. } => "feTile",
            SvgFilterKind::Turbulence { .. } => "feTurbulence",
        }
    }
}

fn rect(r: usvg::NonZeroRect) -> Rect {
    Rect::new(r.left() as f64, r.top() as f64, r.right() as f64, r.bottom() as f64)
}

fn color(c: usvg::Color, opacity: f32) -> [f32; 4] {
    [c.red as f32 / 255.0, c.green as f32 / 255.0, c.blue as f32 / 255.0, opacity.clamp(0.0, 1.0)]
}

/// The 4 x 5 matrix of a feColorMatrix (the specification's formulas).
fn color_matrix(kind: &usvg::filter::ColorMatrixKind) -> [f32; 20] {
    use usvg::filter::ColorMatrixKind as K;
    match kind {
        K::Matrix(m) => {
            let mut out = [0.0; 20];
            for (o, v) in out.iter_mut().zip(m.iter()) {
                *o = *v;
            }
            out
        }
        K::Saturate(s) => {
            let s = s.get().clamp(0.0, 1.0);
            [
                0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s, 0.0, 0.0,
                0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s, 0.0, 0.0,
                0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s, 0.0, 0.0,
                0.0, 0.0, 0.0, 1.0, 0.0,
            ]
        }
        K::HueRotate(degrees) => {
            let (sin, cos) = degrees.to_radians().sin_cos();
            [
                0.213 + cos * 0.787 - sin * 0.213, 0.715 - cos * 0.715 - sin * 0.715, 0.072 - cos * 0.072 + sin * 0.928, 0.0, 0.0,
                0.213 - cos * 0.213 + sin * 0.143, 0.715 + cos * 0.285 + sin * 0.140, 0.072 - cos * 0.072 - sin * 0.283, 0.0, 0.0,
                0.213 - cos * 0.213 - sin * 0.787, 0.715 - cos * 0.715 + sin * 0.715, 0.072 + cos * 0.928 + sin * 0.072, 0.0, 0.0,
                0.0, 0.0, 0.0, 1.0, 0.0,
            ]
        }
        K::LuminanceToAlpha => [
            0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 0.0, 0.0,
            0.2125, 0.7154, 0.0721, 0.0, 0.0,
        ],
    }
}

fn transfer(f: &usvg::filter::TransferFunction) -> SvgTransferFunction {
    use usvg::filter::TransferFunction as T;
    match f {
        T::Identity => SvgTransferFunction::Identity,
        T::Table(v) if v.is_empty() => SvgTransferFunction::Identity,
        T::Table(v) => SvgTransferFunction::Table(v.clone()),
        T::Discrete(v) if v.is_empty() => SvgTransferFunction::Identity,
        T::Discrete(v) => SvgTransferFunction::Discrete(v.clone()),
        T::Linear { slope, intercept } => SvgTransferFunction::Linear { slope: *slope, intercept: *intercept },
        T::Gamma { amplitude, exponent, offset } => SvgTransferFunction::Gamma { amplitude: *amplitude, exponent: *exponent, offset: *offset },
    }
}

fn blend(b: usvg::BlendMode) -> SvgFilterBlend {
    use usvg::BlendMode as B;
    match b {
        B::Normal | B::PlusLighter => SvgFilterBlend::Normal,
        B::Multiply => SvgFilterBlend::Multiply,
        B::Screen => SvgFilterBlend::Screen,
        B::Overlay => SvgFilterBlend::Overlay,
        B::Darken => SvgFilterBlend::Darken,
        B::Lighten => SvgFilterBlend::Lighten,
        B::ColorDodge => SvgFilterBlend::ColorDodge,
        B::ColorBurn => SvgFilterBlend::ColorBurn,
        B::HardLight => SvgFilterBlend::HardLight,
        B::SoftLight => SvgFilterBlend::SoftLight,
        B::Difference => SvgFilterBlend::Difference,
        B::Exclusion => SvgFilterBlend::Exclusion,
        B::Hue => SvgFilterBlend::Hue,
        B::Saturation => SvgFilterBlend::Saturation,
        B::Color => SvgFilterBlend::Color,
        B::Luminosity => SvgFilterBlend::Luminosity,
    }
}

fn channel(c: usvg::filter::ColorChannel) -> u32 {
    match c {
        usvg::filter::ColorChannel::R => 0,
        usvg::filter::ColorChannel::G => 1,
        usvg::filter::ColorChannel::B => 2,
        usvg::filter::ColorChannel::A => 3,
    }
}

/// Converts usvg's filter. `image` turns an feImage's content group into a scene node index (the
/// scene builder's arena).
pub(crate) fn convert(f: &usvg::filter::Filter, image: &mut dyn FnMut(&usvg::Group) -> usize) -> SvgFilter {
    let mut primitives: Vec<SvgFilterPrimitive> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for p in f.primitives() {
        let resolve = |i: &usvg::filter::Input, names: &[String]| -> SvgFilterInput {
            match i {
                usvg::filter::Input::SourceGraphic => SvgFilterInput::SourceGraphic,
                usvg::filter::Input::SourceAlpha => SvgFilterInput::SourceAlpha,
                // The latest earlier primitive of that name; an unknown name reads the previous
                // result (the first primitive: the source graphic), as the specification says.
                usvg::filter::Input::Reference(name) => match names.iter().rposition(|n| n == name) {
                    Some(k) => SvgFilterInput::Result(k),
                    None if names.is_empty() => SvgFilterInput::SourceGraphic,
                    None => SvgFilterInput::Result(names.len() - 1),
                },
            }
        };
        use usvg::filter::Kind as K;
        let kind = match p.kind() {
            K::Blend(b) => SvgFilterKind::Blend { input: resolve(b.input1(), &names), input2: resolve(b.input2(), &names), mode: blend(b.mode()) },
            K::ColorMatrix(m) => SvgFilterKind::ColorMatrix { input: resolve(m.input(), &names), matrix: color_matrix(m.kind()) },
            K::ComponentTransfer(c) => SvgFilterKind::ComponentTransfer { input: resolve(c.input(), &names), functions: Box::new([transfer(c.func_r()), transfer(c.func_g()), transfer(c.func_b()), transfer(c.func_a())]) },
            K::Composite(c) => {
                use usvg::filter::CompositeOperator as O;
                let operator = match c.operator() {
                    O::Over => SvgCompositeOperator::Over,
                    O::In => SvgCompositeOperator::In,
                    O::Out => SvgCompositeOperator::Out,
                    O::Atop => SvgCompositeOperator::Atop,
                    O::Xor => SvgCompositeOperator::Xor,
                    O::Lighter => SvgCompositeOperator::Lighter,
                    O::Arithmetic { k1, k2, k3, k4 } => SvgCompositeOperator::Arithmetic { k1, k2, k3, k4 },
                };
                SvgFilterKind::Composite { input: resolve(c.input1(), &names), input2: resolve(c.input2(), &names), operator }
            }
            K::ConvolveMatrix(c) => {
                let m = c.matrix();
                SvgFilterKind::ConvolveMatrix {
                    input: resolve(c.input(), &names),
                    order: (m.columns(), m.rows()),
                    kernel: m.data().to_vec(),
                    divisor: c.divisor().get(),
                    bias: c.bias(),
                    target: (m.target_x(), m.target_y()),
                    edge_mode: match c.edge_mode() {
                        usvg::filter::EdgeMode::Duplicate => 0,
                        usvg::filter::EdgeMode::Wrap => 1,
                        usvg::filter::EdgeMode::None => 2,
                    },
                    preserve_alpha: c.preserve_alpha(),
                }
            }
            K::DiffuseLighting(d) => SvgFilterKind::Lighting { input: resolve(d.input(), &names), specular: false, surface_scale: d.surface_scale(), constant: d.diffuse_constant(), exponent: 1.0, color: rgb(d.lighting_color()), light: light(d.light_source()) },
            K::SpecularLighting(s) => SvgFilterKind::Lighting { input: resolve(s.input(), &names), specular: true, surface_scale: s.surface_scale(), constant: s.specular_constant(), exponent: s.specular_exponent(), color: rgb(s.lighting_color()), light: light(s.light_source()) },
            K::DisplacementMap(d) => SvgFilterKind::DisplacementMap { input: resolve(d.input1(), &names), map: resolve(d.input2(), &names), scale: d.scale(), channels: (channel(d.x_channel_selector()), channel(d.y_channel_selector())) },
            K::DropShadow(d) => SvgFilterKind::DropShadow { input: resolve(d.input(), &names), offset: (d.dx(), d.dy()), std_dev: (d.std_dev_x().get(), d.std_dev_y().get()), color: color(d.color(), d.opacity().get()) },
            K::Flood(fl) => SvgFilterKind::Flood { color: color(fl.color(), fl.opacity().get()) },
            K::GaussianBlur(b) => SvgFilterKind::GaussianBlur { input: resolve(b.input(), &names), std_dev: (b.std_dev_x().get(), b.std_dev_y().get()) },
            K::Image(i) => SvgFilterKind::Image { content: image(i.root()) },
            K::Merge(m) => SvgFilterKind::Merge { inputs: m.inputs().iter().map(|i| resolve(i, &names)).collect() },
            K::Morphology(m) => SvgFilterKind::Morphology { input: resolve(m.input(), &names), dilate: m.operator() == usvg::filter::MorphologyOperator::Dilate, radius: (m.radius_x().get(), m.radius_y().get()) },
            K::Offset(o) => SvgFilterKind::Offset { input: resolve(o.input(), &names), offset: (o.dx(), o.dy()) },
            K::Tile(t) => SvgFilterKind::Tile { input: resolve(t.input(), &names) },
            K::Turbulence(t) => SvgFilterKind::Turbulence {
                base_frequency: (t.base_frequency_x().get(), t.base_frequency_y().get()),
                octaves: t.num_octaves(),
                seed: t.seed(),
                stitch: t.stitch_tiles(),
                fractal: t.kind() == usvg::filter::TurbulenceKind::FractalNoise,
            },
        };
        primitives.push(SvgFilterPrimitive { subregion: rect(p.rect()), linear: p.color_interpolation() == usvg::filter::ColorInterpolation::LinearRGB, kind });
        names.push(p.result().to_string());
    }
    SvgFilter { id: f.id().to_string(), region: rect(f.rect()), primitives }
}

fn rgb(c: usvg::Color) -> [f32; 3] {
    [c.red as f32 / 255.0, c.green as f32 / 255.0, c.blue as f32 / 255.0]
}

fn light(l: usvg::filter::LightSource) -> SvgLight {
    match l {
        usvg::filter::LightSource::DistantLight(d) => SvgLight::Distant { azimuth: d.azimuth, elevation: d.elevation },
        usvg::filter::LightSource::PointLight(p) => SvgLight::Point { position: [p.x, p.y, p.z] },
        usvg::filter::LightSource::SpotLight(s) => SvgLight::Spot { position: [s.x, s.y, s.z], points_at: [s.points_at_x, s.points_at_y, s.points_at_z], exponent: s.specular_exponent.get(), cone: s.limiting_cone_angle },
    }
}

/// The raster a filter runs at (crate-internal): its size in pixels and the map from the
/// filtered group's user space to its pixels (a scale and a move: x and y scaled on their own).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FilterRaster {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) raster_from_user: Affine,
}

impl FilterRaster {
    /// The raster of `region` shown through `user_to_output` (the group's user space to output
    /// pixels): the region at the output's resolution along each axis, whole pixels, at most
    /// MAX_FILTER_SIDE a side. None: an empty region or a degenerate transform.
    pub(crate) fn new(region: Rect, user_to_output: Affine) -> Option<FilterRaster> {
        let c = user_to_output.as_coeffs();
        let (sx, sy) = ((c[0] * c[0] + c[1] * c[1]).sqrt(), (c[2] * c[2] + c[3] * c[3]).sqrt());
        if !(region.width() > 0.0 && region.height() > 0.0 && sx > 1e-9 && sy > 1e-9) {
            return None;
        }
        let width = (region.width() * sx).ceil().clamp(1.0, MAX_FILTER_SIDE) as u32;
        let height = (region.height() * sy).ceil().clamp(1.0, MAX_FILTER_SIDE) as u32;
        let raster_from_user = Affine::scale_non_uniform(width as f64 / region.width(), height as f64 / region.height()) * Affine::translate((-region.x0, -region.y0));
        Some(FilterRaster { width, height, raster_from_user })
    }

    /// Pixels per user unit along x and y.
    pub(crate) fn scale(&self) -> (f64, f64) {
        let c = self.raster_from_user.as_coeffs();
        (c[0], c[3])
    }

    /// A user-space rectangle in whole raster pixels (edges rounded half up, as the C# library
    /// maps subregions), clipped to the raster.
    pub(crate) fn pixels(&self, r: Rect) -> [i32; 4] {
        let p = self.raster_from_user.transform_rect_bbox(r);
        let round = |v: f64| (v + 0.5).floor() as i32;
        [round(p.x0).clamp(0, self.width as i32), round(p.y0).clamp(0, self.height as i32), round(p.x1).clamp(0, self.width as i32), round(p.y1).clamp(0, self.height as i32)]
    }

    /// A user-space rectangle in whole raster pixels, NOT clipped (a tile may lie partly outside).
    fn pixels_unclipped(&self, r: Rect) -> [i32; 4] {
        let p = self.raster_from_user.transform_rect_bbox(r);
        let round = |v: f64| (v + 0.5).floor() as i32;
        [round(p.x0), round(p.y0), round(p.x1), round(p.y1)]
    }
}

/// sRGB-encoded 0..1 to linear light (the exact curve).
fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// A straight sRGB colour in a primitive's working space, premultiplied.
fn working_premul(c: [f32; 4], linear: bool) -> [f32; 4] {
    let f = |v: f32| if linear { srgb_to_linear(v) } else { v };
    [f(c[0]) * c[3], f(c[1]) * c[3], f(c[2]) * c[3], c[3]]
}

/// Lowers `filter` at `raster` into the GPU job: `source` holds the filtered content rendered at
/// the raster, `images[k]` the picture of the k-th primitive when it is an feImage (None
/// otherwise), `output` receives the result.
pub(crate) fn lower(filter: &SvgFilter, raster: &FilterRaster, source: PictureTarget, images: Vec<Option<PictureTarget>>, output: PictureTarget) -> FilterJob {
    let (kx, ky) = raster.scale();
    let (kx, ky) = (kx as f32, ky as f32);
    let full = [0, 0, raster.width as i32, raster.height as i32];
    let mut job = FilterJob { width: raster.width, height: raster.height, source, images: Vec::new(), output, steps: Vec::new(), result: FilterInput::Source, data: Vec::new(), values: 0 };
    // The value each primitive's result is (index = primitive), and each primitive's subregion in pixels.
    let mut results: Vec<FilterInput> = Vec::new();
    let mut regions: Vec<[i32; 4]> = Vec::new();
    let input = |i: SvgFilterInput, results: &[FilterInput]| -> FilterInput {
        match i {
            SvgFilterInput::SourceGraphic => FilterInput::Source,
            SvgFilterInput::SourceAlpha => FilterInput::SourceAlpha,
            SvgFilterInput::Result(k) => results.get(k).copied().unwrap_or(FilterInput::None),
        }
    };
    for (index, p) in filter.primitives.iter().enumerate() {
        let rect = raster.pixels(p.subregion);
        let srgb = !p.linear;
        let step = |op: FilterOp, inputs: [FilterInput; 2]| FilterStep::new(op, inputs, rect, srgb);
        let value = match &p.kind {
            SvgFilterKind::Blend { input: a, input2: b, mode } => {
                let mut s = step(FilterOp::Blend, [input(*a, &results), input(*b, &results)]);
                s.q[0][0] = *mode as u32;
                job.push(s)
            }
            SvgFilterKind::ColorMatrix { input: a, matrix } => {
                let mut s = step(FilterOp::ColorMatrix, [input(*a, &results), FilterInput::None]);
                for (k, v) in matrix.iter().enumerate() {
                    s.p[k / 4][k % 4] = *v;
                }
                job.push(s)
            }
            SvgFilterKind::ComponentTransfer { input: a, functions } => {
                let mut s = step(FilterOp::ComponentTransfer, [input(*a, &results), FilterInput::None]);
                for (c, f) in functions.iter().enumerate() {
                    // q0[c] the type (0 identity, 1 table, 2 discrete, 3 linear, 4 gamma); p[c]
                    // its numbers: a table's offset into the data and its length, or the
                    // linear / gamma parameters.
                    match f {
                        SvgTransferFunction::Identity => s.q[0][c] = 0,
                        SvgTransferFunction::Table(v) | SvgTransferFunction::Discrete(v) => {
                            s.q[0][c] = if matches!(f, SvgTransferFunction::Table(_)) { 1 } else { 2 };
                            s.p[c][0] = job.data.len() as f32;
                            s.p[c][1] = v.len() as f32;
                            job.data.extend_from_slice(v);
                        }
                        SvgTransferFunction::Linear { slope, intercept } => {
                            s.q[0][c] = 3;
                            s.p[c][0] = *slope;
                            s.p[c][1] = *intercept;
                        }
                        SvgTransferFunction::Gamma { amplitude, exponent, offset } => {
                            s.q[0][c] = 4;
                            s.p[c][0] = *amplitude;
                            s.p[c][1] = *exponent;
                            s.p[c][2] = *offset;
                        }
                    }
                }
                job.push(s)
            }
            SvgFilterKind::Composite { input: a, input2: b, operator } => {
                let mut s = step(FilterOp::Composite, [input(*a, &results), input(*b, &results)]);
                s.q[0][0] = match operator {
                    SvgCompositeOperator::Over => 0,
                    SvgCompositeOperator::In => 1,
                    SvgCompositeOperator::Out => 2,
                    SvgCompositeOperator::Atop => 3,
                    SvgCompositeOperator::Xor => 4,
                    SvgCompositeOperator::Lighter => 5,
                    SvgCompositeOperator::Arithmetic { k1, k2, k3, k4 } => {
                        s.p[0] = [*k1, *k2, *k3, *k4];
                        6
                    }
                };
                job.push(s)
            }
            SvgFilterKind::ConvolveMatrix { input: a, order, kernel, divisor, bias, target, edge_mode, preserve_alpha } => {
                let mut s = step(FilterOp::Convolve, [input(*a, &results), FilterInput::None]);
                s.q[0] = [order.0, order.1, target.0, target.1];
                s.q[1] = [*edge_mode, *preserve_alpha as u32, job.data.len() as u32, 0];
                // The kernel rotated by 180 degrees (a true convolution, the C# library's
                // sampling order: weights[i * orderX + j] = kernel[(orderY-1-i) * orderX + (orderX-1-j)]).
                let (ox, oy) = (order.0 as usize, order.1 as usize);
                for i in 0..oy {
                    for j in 0..ox {
                        job.data.push(kernel.get((oy - 1 - i) * ox + (ox - 1 - j)).copied().unwrap_or(0.0));
                    }
                }
                s.p[0] = [*divisor, *bias, 0.0, 0.0];
                job.push(s)
            }
            SvgFilterKind::Lighting { input: a, specular, surface_scale, constant, exponent, color, light } => {
                let mut s = step(FilterOp::Lighting, [input(*a, &results), FilterInput::None]);
                let c = working_premul([color[0], color[1], color[2], 1.0], p.linear);
                s.p[1] = [c[0], c[1], c[2], 0.0];
                s.p[0] = [*surface_scale, *constant, *exponent, 0.0];
                s.q[0][0] = *specular as u32;
                let mean = (kx + ky) / 2.0;
                let map = |q: [f32; 3]| -> [f32; 4] {
                    let pt = raster.raster_from_user * kurbo::Point::new(q[0] as f64, q[1] as f64);
                    [pt.x as f32, pt.y as f32, q[2] * mean, 0.0]
                };
                match light {
                    SvgLight::Distant { azimuth, elevation } => {
                        s.q[0][1] = 0;
                        let (a, e) = (azimuth.to_radians(), elevation.to_radians());
                        // The direction towards the light; turned with a raster whose axes are
                        // scaled unequally so the elevation is kept (the C# library's rule).
                        let (dx, dy, dz) = (a.cos() * e.cos(), a.sin() * e.cos(), e.sin());
                        let (tx, ty) = (dx * kx, dy * ky);
                        let (before, after) = ((dx * dx + dy * dy).sqrt(), (tx * tx + ty * ty).sqrt());
                        s.p[2] = if after > 0.0 && (kx - ky).abs() > 1e-6 { [tx * before / after, ty * before / after, dz, 0.0] } else { [dx, dy, dz, 0.0] };
                    }
                    SvgLight::Point { position } => {
                        s.q[0][1] = 1;
                        s.p[2] = map(*position);
                    }
                    SvgLight::Spot { position, points_at, exponent: spot, cone } => {
                        s.q[0][1] = 2;
                        s.p[2] = map(*position);
                        let mut target = map(*points_at);
                        target[3] = *spot;
                        s.p[3] = target;
                        // A cone of 90 degrees or more limits nothing (the C# library's rule).
                        if let Some(angle) = cone.filter(|a| a.is_finite() && a.abs() < 90.0) {
                            let outer = (angle.abs() as f64).to_radians().cos() as f32;
                            let softening = 0.016f32.min((1.0 - outer) * 0.5);
                            s.q[0][2] = 1;
                            s.p[4] = [outer, outer + softening, softening, 0.0];
                        }
                    }
                }
                job.push(s)
            }
            SvgFilterKind::DisplacementMap { input: a, map, scale, channels } => {
                let mut s = step(FilterOp::Displacement, [input(*a, &results), input(*map, &results)]);
                s.p[0] = [scale * kx, scale * ky, 0.0, 0.0];
                s.q[0] = [channels.0, channels.1, 0, 0];
                job.push(s)
            }
            SvgFilterKind::DropShadow { input: a, offset, std_dev, color } => {
                let src = input(*a, &results);
                let blurred = job.blur(src, (std_dev.0 * kx, std_dev.1 * ky), full, srgb);
                let mut s = step(FilterOp::DropShadow, [blurred, src]);
                s.p[0] = [offset.0 * kx, offset.1 * ky, 0.0, 0.0];
                s.p[1] = working_premul(*color, p.linear);
                job.push(s)
            }
            SvgFilterKind::Flood { color } => {
                let mut s = step(FilterOp::Flood, [FilterInput::None, FilterInput::None]);
                s.p[0] = working_premul(*color, p.linear);
                job.push(s)
            }
            SvgFilterKind::GaussianBlur { input: a, std_dev } => {
                let src = input(*a, &results);
                let blurred = job.blur(src, (std_dev.0 * kx, std_dev.1 * ky), rect, srgb);
                // Clipped to the subregion (the blur's passes run over the whole raster).
                let s = step(FilterOp::Copy, [blurred, FilterInput::None]);
                job.push(s)
            }
            SvgFilterKind::Image { .. } => match images.get(index).cloned().flatten() {
                Some(picture) => {
                    job.images.push(picture);
                    let s = step(FilterOp::Copy, [FilterInput::Image(job.images.len() as u32 - 1), FilterInput::None]);
                    job.push(s)
                }
                None => job.push(step(FilterOp::Flood, [FilterInput::None, FilterInput::None])),
            },
            SvgFilterKind::Merge { inputs } => {
                // Each input over what is below it, in the primitive's colour space.
                let mut below = FilterInput::None;
                for (k, i) in inputs.iter().enumerate() {
                    let top = input(*i, &results);
                    below = if k == 0 { job.push(step(FilterOp::Copy, [top, FilterInput::None])) } else { job.push(step(FilterOp::Composite, [top, below])) };
                }
                if inputs.is_empty() { job.push(step(FilterOp::Flood, [FilterInput::None, FilterInput::None])) } else { below }
            }
            SvgFilterKind::Morphology { input: a, dilate, radius } => {
                let src = input(*a, &results);
                // A negative radius, or both zero, disables the primitive (its input passes);
                // one zero radius leaves that axis alone (the C# library's rule). Radii are
                // rounded half up to whole pixels.
                if !(radius.0 >= 0.0 && radius.1 >= 0.0) || (radius.0 == 0.0 && radius.1 == 0.0) {
                    job.push(step(FilterOp::Copy, [src, FilterInput::None]))
                } else {
                    let (rx, ry) = ((radius.0 * kx + 0.5).floor().max(0.0) as u32, (radius.1 * ky + 0.5).floor().max(0.0) as u32);
                    let mut h = step(FilterOp::MorphologyX, [src, FilterInput::None]);
                    h.q[0] = [rx, *dilate as u32, 0, 0];
                    let across = job.push(h);
                    let mut v = step(FilterOp::MorphologyY, [across, FilterInput::None]);
                    v.q[0] = [ry, *dilate as u32, 0, 0];
                    job.push(v)
                }
            }
            SvgFilterKind::Offset { input: a, offset } => {
                let mut s = step(FilterOp::Offset, [input(*a, &results), FilterInput::None]);
                s.p[0] = [offset.0 * kx, offset.1 * ky, 0.0, 0.0];
                job.push(s)
            }
            SvgFilterKind::Tile { input: a } => {
                // The tile is the input's own subregion (the filter region for the source).
                let tile = match *a {
                    SvgFilterInput::Result(k) => regions.get(k).copied().unwrap_or(full),
                    _ => raster.pixels_unclipped(filter.region),
                };
                let mut s = step(FilterOp::Tile, [input(*a, &results), FilterInput::None]);
                s.p[0] = [tile[0] as f32, tile[1] as f32, tile[2] as f32, tile[3] as f32];
                job.push(s)
            }
            SvgFilterKind::Turbulence { base_frequency, octaves, seed, stitch, fractal } => {
                let mut s = step(FilterOp::Turbulence, [FilterInput::None, FilterInput::None]);
                s.q[0] = [(*octaves).min(32), *fractal as u32, *stitch as u32, job.data.len() as u32];
                s.p[0] = [base_frequency.0, base_frequency.1, 0.0, 0.0];
                let r = p.subregion;
                s.p[1] = [r.x0 as f32, r.y0 as f32, r.width() as f32, r.height() as f32];
                let user = raster.raster_from_user.inverse().as_coeffs();
                s.p[2] = [user[0] as f32, user[1] as f32, user[2] as f32, user[3] as f32];
                s.p[3] = [user[4] as f32, user[5] as f32, 0.0, 0.0];
                job.data.extend(turbulence_lattice(*seed));
                job.push(s)
            }
        };
        results.push(value);
        regions.push(rect);
    }
    job.result = results.last().copied().unwrap_or(FilterInput::None);
    job
}

/// The feTurbulence lattice of a seed (the reference code of SVG 1.1's feTurbulence, as the C#
/// library's TurbulenceNoise builds it): 514 lattice selectors, then the four channels' 514
/// gradients (x, y), as f32 (every selector is below 2^24, exact).
///
/// This software includes material derived from "Scalable Vector Graphics (SVG) 1.1 (Second
/// Edition)", section 15.25 "Filter primitive 'feTurbulence'"
/// (https://www.w3.org/TR/SVG11/filters.html#feTurbulenceElement). Copyright © 2011 W3C® (MIT,
/// ERCIM, Keio). Used under the W3C Document License
/// (https://www.w3.org/copyright/document-license-2023/), which permits derivative works in
/// software to implement the specification. The pseudo-random generator is the Park and Miller
/// "minimal standard" generator the reference code cites (CACM vol. 31 no. 10 p. 1195, Oct. 1988).
/// The SVG 1.1 code is followed (not the later copy that rejects gradients longer than 1), as
/// browsers and the C# library do. The per-pixel half of the algorithm is in
/// rendering/core/filter.wgsl (`turbulence`).
pub(crate) fn turbulence_lattice(seed: i32) -> Vec<f32> {
    const RAND_M: i64 = 2147483647;
    const RAND_A: i64 = 16807;
    const RAND_Q: i64 = 127773;
    const RAND_R: i64 = 2836;
    const B: usize = 0x100;
    let random = |s: i64| -> i64 {
        let r = RAND_A * (s % RAND_Q) - RAND_R * (s / RAND_Q);
        if r <= 0 { r + RAND_M } else { r }
    };
    let mut s = seed as i64;
    if s <= 0 {
        s = -(s % (RAND_M - 1)) + 1;
    }
    if s > RAND_M - 1 {
        s = RAND_M - 1;
    }
    let mut selector = [0i64; B + B + 2];
    let mut gradient = [[[0f64; 2]; B + B + 2]; 4];
    let mut i = 0;
    for k in 0..4 {
        i = 0;
        while i < B {
            selector[i] = i as i64;
            for j in 0..2 {
                s = random(s);
                gradient[k][i][j] = ((s % (B as i64 + B as i64)) - B as i64) as f64 / B as f64;
            }
            let l = (gradient[k][i][0] * gradient[k][i][0] + gradient[k][i][1] * gradient[k][i][1]).sqrt();
            gradient[k][i][0] /= l;
            gradient[k][i][1] /= l;
            i += 1;
        }
    }
    loop {
        i -= 1;
        if i == 0 {
            break;
        }
        let k = selector[i];
        s = random(s);
        let j = (s % B as i64) as usize;
        selector[i] = selector[j];
        selector[j] = k;
    }
    for i in 0..B + 2 {
        selector[B + i] = selector[i];
        for k in 0..4 {
            for j in 0..2 {
                gradient[k][B + i][j] = gradient[k][i][j];
            }
        }
    }
    let mut out = Vec::with_capacity((B + B + 2) * 9);
    out.extend(selector.iter().map(|v| *v as f32));
    for g in &gradient {
        for v in g.iter() {
            out.push(v[0] as f32);
            out.push(v[1] as f32);
        }
    }
    out
}
