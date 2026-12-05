//! `LottieStroke`: a stroke of the draw list with everything kurbo's `Stroke` takes, dashes
//! included.

use crate::lottie::lottie_paint::LottiePaint;

/// How a stroke's ends look (Lottie `lc`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LottieLineCap {
    /// Lottie 1.
    #[default]
    Butt,
    /// Lottie 2.
    Round,
    /// Lottie 3.
    Square,
}

/// How a stroke's corners look (Lottie `lj`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LottieLineJoin {
    /// Lottie 1.
    #[default]
    Miter,
    /// Lottie 2.
    Round,
    /// Lottie 3.
    Bevel,
}

/// A stroke: paint, opacity, width, caps, joins, miter limit and dashes. The dashes are the
/// Lottie stroke's dash items (`d`) evaluated at the frame drawn: velato reads none of them; the
/// crate reads them from the document and evaluates them itself at the frame velato draws.
#[derive(Clone, Debug, PartialEq)]
pub struct LottieStroke {
    /// The paint.
    pub paint: LottiePaint,
    /// The opacity, 0..1 (1 for gradients: their opacity is in the stops).
    pub opacity: f32,
    /// The width, in the path's own units.
    pub width: f64,
    /// The caps.
    pub cap: LottieLineCap,
    /// The joins.
    pub join: LottieLineJoin,
    /// The miter limit.
    pub miter_limit: f64,
    /// The dash pattern, in the path's own units: dash and gap lengths alternating, always an
    /// even count (a Lottie pattern of an odd count is repeated once, as SVG does), every length
    /// 0 or more and their sum greater than 0. None: a solid stroke (no dash items, or a pattern
    /// that cannot dash - a negative length or all lengths 0 - which Lottie players draw solid).
    pub dash_array: Option<Vec<f64>>,
    /// How far into the dash pattern the stroke starts, in the path's own units (Lottie's dash
    /// item of type `o`; 0 without one). Only used with a pattern.
    pub dash_offset: f64,
}

impl LottieStroke {
    /// The stroke as kurbo's `Stroke` (what the renderer's `stroke` takes), with its dashes.
    pub fn to_kurbo(&self) -> kurbo::Stroke {
        let stroke = kurbo::Stroke::new(self.width)
            .with_caps(match self.cap {
                LottieLineCap::Butt => kurbo::Cap::Butt,
                LottieLineCap::Round => kurbo::Cap::Round,
                LottieLineCap::Square => kurbo::Cap::Square,
            })
            .with_join(match self.join {
                LottieLineJoin::Miter => kurbo::Join::Miter,
                LottieLineJoin::Round => kurbo::Join::Round,
                LottieLineJoin::Bevel => kurbo::Join::Bevel,
            })
            .with_miter_limit(self.miter_limit);
        match &self.dash_array {
            Some(pattern) => stroke.with_dashes(self.dash_offset, pattern.iter().copied()),
            None => stroke,
        }
    }

    /// How far the stroke can reach beyond its path, in the path's own units (half the width,
    /// times the miter limit for mitred joins and the square-cap diagonal otherwise).
    pub(crate) fn reach(&self) -> f64 {
        let factor = match self.join {
            LottieLineJoin::Miter => self.miter_limit.max(std::f64::consts::SQRT_2),
            _ => std::f64::consts::SQRT_2,
        };
        self.width * 0.5 * factor
    }
}
